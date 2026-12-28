use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Known, Step, TEMPORARY_SUFFIX, same_name, save, save_own, save_with};
use crate::external::is_changed_on_disk;

/// A new, empty folder for one test. It is created here, never reused: a
/// folder that exists already is an error, so a test never deletes what
/// it did not make.
fn folder(name: &str) -> io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "pleat-save-{}-{nanos}-{number}-{name}",
        std::process::id()
    ));
    fs::create_dir(&folder)?;
    Ok(folder)
}

/// The temporary files left in `folder`.
fn temporaries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.to_string_lossy().ends_with(TEMPORARY_SUFFIX) {
            found.push(path);
        }
    }
    Ok(found)
}

#[test]
fn a_save_replaces_the_file_and_leaves_no_temporary_file() -> io::Result<()> {
    let folder = folder("replace")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    save(&file, b"new")?;
    assert_eq!(fs::read(&file)?, b"new");
    save(&folder.join("b.txt"), b"created")?;
    assert_eq!(fs::read(folder.join("b.txt"))?, b"created");
    assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
    fs::remove_dir_all(folder)
}

#[test]
fn a_save_stopped_before_the_rename_keeps_the_old_file() -> io::Result<()> {
    let folder = folder("stopped")?;
    let file = folder.join("a.txt");
    for stop in [Step::Written, Step::Flushed] {
        fs::write(&file, b"old")?;
        let result = save_with(&file, b"new", &mut |step| {
            if step == stop {
                Err(io::Error::other("stopped"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&file)?, b"old", "stopped after {stop:?}");
        assert_eq!(
            temporaries(&folder)?,
            Vec::<PathBuf>::new(),
            "stopped after {stop:?}"
        );
    }
    fs::remove_dir_all(folder)
}

#[test]
fn a_save_reports_each_step_in_order() -> io::Result<()> {
    let folder = folder("steps")?;
    let mut steps = Vec::new();
    save_with(&folder.join("a.txt"), b"x", &mut |step| {
        steps.push(step);
        Ok(())
    })?;
    assert_eq!(steps, [Step::Written, Step::Flushed, Step::Renamed]);
    fs::remove_dir_all(folder)
}

#[test]
fn a_read_only_file_is_not_replaced() -> io::Result<()> {
    let folder = folder("read-only")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let mut permissions = fs::metadata(&file)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone())?;
    let error = save(&file, b"new").err().map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
    assert_eq!(fs::read(&file)?, b"old");
    assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
    // Save As to a writable path then succeeds.
    save(&folder.join("b.txt"), b"new")?;
    assert_eq!(fs::read(folder.join("b.txt"))?, b"new");
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions)?;
    fs::remove_dir_all(folder)
}

#[test]
fn a_missing_folder_fails_with_the_reason() -> io::Result<()> {
    let folder = folder("missing")?;
    let error = save(&folder.join("no-such-folder").join("a.txt"), b"x")
        .err()
        .map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::NotFound));
    fs::remove_dir_all(folder)
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_mode_and_the_symbolic_link() -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let folder = folder("mode")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
    let link = folder.join("link.txt");
    symlink(&file, &link)?;
    save(&link, b"new")?;
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read(&file)?, b"new");
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
    fs::remove_dir_all(folder)
}

/// A folder the process cannot write to. Root writes anyway, so the test
/// says so and checks nothing there; CI runs it as a normal user.
#[cfg(unix)]
#[test]
fn a_folder_without_write_permission_fails_with_the_reason() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("no-write")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555))?;
    let probe = fs::write(folder.join("probe"), b"");
    let result = save(&file, b"new");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
    if probe.is_ok() {
        eprintln!("not checked: this process writes to read-only folders (root)");
    } else {
        let error = result.err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read(&file)?, b"old");
    }
    fs::remove_dir_all(folder)
}

/// A full disk: `PLEAT_FULL_DISK_DIR` names a small, otherwise empty
/// file system (CI mounts a 1 MiB tmpfs). Without it the test says so.
#[test]
fn a_full_disk_fails_and_keeps_the_old_file() -> io::Result<()> {
    let Some(folder) = std::env::var_os("PLEAT_FULL_DISK_DIR").map(PathBuf::from) else {
        eprintln!("not checked: set PLEAT_FULL_DISK_DIR to a small file system");
        return Ok(());
    };
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let result = save(&file, &vec![b'x'; 4 << 20]);
    let error = result.err().map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::StorageFull));
    assert_eq!(fs::read(&file)?, b"old");
    assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
    fs::remove_file(file)
}

/// Runs this test binary again with one test and the environment `env`:
/// the child does the save, so it can crash or be killed for real, and
/// starts with no temporary file numbered yet.
fn child(test: &str, env: &[(&str, &Path)]) -> io::Result<std::process::Child> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    for (name, value) in env {
        command.env(name, value);
    }
    command.spawn()
}

/// The child of [`a_crash_at_each_step_leaves_one_complete_file`]: saves
/// `new` and aborts the process after the step `PLEAT_CRASH_AT` names.
#[test]
fn crash_child() {
    let (Some(file), Some(at)) = (
        std::env::var_os("PLEAT_CRASH_FILE"),
        std::env::var("PLEAT_CRASH_AT").ok(),
    ) else {
        return;
    };
    let _ = save_with(Path::new(&file), b"new", &mut |step| {
        if format!("{step:?}") == at {
            std::process::abort();
        }
        Ok(())
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_crash_at_each_step_leaves_one_complete_file() -> io::Result<()> {
    let folder = folder("crash")?;
    let file = folder.join("a.txt");
    for (at, expected) in [
        ("Written", &b"old"[..]),
        ("Flushed", b"old"),
        ("Renamed", b"new"),
    ] {
        fs::write(&file, b"old")?;
        let status = child(
            "save::tests::crash_child",
            &[
                ("PLEAT_CRASH_FILE", &file),
                ("PLEAT_CRASH_AT", Path::new(at)),
            ],
        )?
        .wait()?;
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(status.signal(), Some(6), "the child did not abort at {at}");
        }
        assert_eq!(fs::read(&file)?, expected, "crash at {at}");
        // A leftover temporary file is never the document, and the next
        // save still works.
        for temporary in temporaries(&folder)? {
            assert_ne!(temporary, file);
        }
        save(&file, b"after")?;
        assert_eq!(fs::read(&file)?, b"after");
    }
    fs::remove_dir_all(folder)
}

/// The two texts the kill loop saves in turn, large enough that a kill
/// often lands inside a write.
fn loop_text(which: u8) -> Vec<u8> {
    vec![b'a' + which; 1 << 20]
}

/// The child of [`a_kill_at_any_time_leaves_one_complete_file`]: saves
/// the two texts in turn until it is killed.
#[test]
fn save_loop_child() {
    let Some(file) = std::env::var_os("PLEAT_LOOP_FILE") else {
        return;
    };
    let texts = [loop_text(0), loop_text(1)];
    for round in 0.. {
        if save(Path::new(&file), &texts[(round + 1) % 2]).is_err() {
            return;
        }
        if round == 0 {
            // The parent kills only after this line: a save completed.
            // Standard output is the pipe the parent reads.
            #[allow(clippy::print_stdout)]
            {
                println!("pleat-saved");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_kill_at_any_time_leaves_one_complete_file() -> io::Result<()> {
    use std::io::BufRead;
    use std::os::unix::process::ExitStatusExt;
    let folder = folder("kill")?;
    let file = folder.join("a.txt");
    fs::write(&file, loop_text(0))?;
    let texts = [loop_text(0), loop_text(1)];
    let mut seen = [false, false];
    // A fixed sequence of delays from 0 to 39 ms, so a failure repeats.
    let mut state: u64 = 0x5eed;
    for round in 0..40 {
        let mut saver = child(
            "save::tests::save_loop_child",
            &[("PLEAT_LOOP_FILE", &file)],
        )?;
        let output = saver
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        // libtest prints the test's name on the same line first.
        let completed = io::BufReader::new(output)
            .lines()
            .any(|line| line.is_ok_and(|line| line.ends_with("pleat-saved")));
        assert!(completed, "round {round}: the child never completed a save");
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let delay = (state >> 33) % 40;
        std::thread::sleep(std::time::Duration::from_millis(delay));
        saver.kill()?;
        let status = saver.wait()?;
        assert_eq!(
            status.signal(),
            Some(9),
            "round {round}: the child was not killed"
        );
        let text = fs::read(&file)?;
        let which = texts.iter().position(|candidate| *candidate == text);
        let Some(which) = which else {
            panic!(
                "round {round}: the file is neither text ({} bytes)",
                text.len()
            );
        };
        seen[which] = true;
    }
    // Both texts were on disk at some kill: the child kept saving.
    assert_eq!(seen, [true, true]);
    fs::remove_dir_all(folder)
}

#[cfg(unix)]
#[test]
fn a_temporary_file_is_private_until_it_takes_the_mode() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("private")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    let mut modes = Vec::new();
    save_with(&file, b"new", &mut |step| {
        if step == Step::Written {
            for temporary in temporaries(&folder)? {
                modes.push(fs::metadata(temporary)?.permissions().mode() & 0o777);
            }
        }
        Ok(())
    })?;
    assert_eq!(modes, [0o600]);
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o644);
    fs::remove_dir_all(folder)
}

#[cfg(unix)]
#[test]
fn a_link_to_a_missing_file_is_not_replaced() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let folder = folder("dangling")?;
    let link = folder.join("link.txt");
    symlink(folder.join("missing.txt"), &link)?;
    let error = save(&link, b"new").err().map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::NotFound));
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    fs::remove_dir_all(folder)
}

/// A file whose owner may not write it, though its group may, so it is
/// not read-only by its bits, in a folder the owner may write. Root
/// writes anyway, so the test says so and checks nothing there.
#[cfg(unix)]
#[test]
fn a_file_this_user_may_not_write_is_not_replaced() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("not-writable")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o464))?;
    if fs::OpenOptions::new().write(true).open(&file).is_ok() {
        eprintln!("not checked: this process writes files it has no write bit for (root)");
    } else {
        let error = save(&file, b"new").err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read(&file)?, b"old");
    }
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    fs::remove_dir_all(folder)
}

/// A folder that may be written and entered but not read: the save
/// fails before the rename. Root reads anyway; the test says so.
#[cfg(unix)]
#[test]
fn a_folder_without_read_permission_fails_before_the_rename() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("no-read")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o300))?;
    let readable = fs::File::open(&folder).is_ok();
    let result = save(&file, b"new");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
    if readable {
        eprintln!("not checked: this process reads folders it has no read bit for (root)");
    } else {
        assert!(result.is_err());
        assert_eq!(fs::read(&file)?, b"old");
        assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
    }
    fs::remove_dir_all(folder)
}

#[test]
fn a_name_at_the_length_limit_still_saves() -> io::Result<()> {
    let folder = folder("long-name")?;
    // 255 bytes, the limit of ext4 and NTFS for one name.
    let file = folder.join(format!("{}.txt", "n".repeat(251)));
    save(&file, b"new")?;
    save(&file, b"newer")?;
    assert_eq!(fs::read(&file)?, b"newer");
    fs::remove_dir_all(folder)
}

/// The temporary file of a save over an existing file has a protected,
/// owner-only access list, whatever the folder grants. `icacls` lists
/// it; the names are those of an English Windows, as on CI.
#[cfg(windows)]
#[test]
fn a_temporary_file_is_private_until_it_replaces_the_file() -> io::Result<()> {
    let folder = folder("private")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let mut listings = Vec::new();
    save_with(&file, b"new", &mut |step| {
        if step == Step::Written {
            for temporary in temporaries(&folder)? {
                let output = std::process::Command::new("icacls")
                    .arg(&temporary)
                    .output()?;
                listings.push(String::from_utf8_lossy(&output.stdout).into_owned());
            }
        }
        Ok(())
    })?;
    assert_eq!(listings.len(), 1);
    // icacls prints the path first; only the entries matter.
    let listing = listings[0].replace(&folder.display().to_string(), "");
    let listing = &listing;
    assert!(listing.contains("OWNER RIGHTS:(F)"), "{listing}");
    for broad in ["Users", "Everyone", "Authenticated Users"] {
        assert!(!listing.contains(broad), "{listing}");
    }
    assert_eq!(fs::read(&file)?, b"new");
    fs::remove_dir_all(folder)
}

#[test]
fn names_that_differ_only_in_case_are_the_same() {
    let temporary = Path::new(".pleat-7-0.pleat-save");
    assert!(same_name(temporary, Path::new("/x/.PLEAT-7-0.PLEAT-SAVE")));
    // U+017F, the long s, is an upper-case S on NTFS too.
    assert!(same_name(
        temporary,
        Path::new(".pleat-7-0.pleat-\u{17f}ave")
    ));
    assert!(!same_name(temporary, Path::new(".pleat-7-1.pleat-save")));
}

/// The child of [`a_document_named_like_a_temporary_file_is_saved_atomically`]:
/// a fresh process, so the first temporary number is 0. Saves to the
/// exact name of number 0, then to number 2 in upper case, and panics if
/// the document exists before its rename (it was written in place).
#[test]
fn temporary_name_child() {
    let Some(folder) = std::env::var_os("PLEAT_NAME_FOLDER").map(PathBuf::from) else {
        return;
    };
    let id = std::process::id();
    for name in [
        format!(".pleat-{id}-0{TEMPORARY_SUFFIX}"),
        format!(".pleat-{id}-2{TEMPORARY_SUFFIX}").to_uppercase(),
    ] {
        let file = folder.join(name);
        let mut existed = Vec::new();
        let saved = save_with(&file, b"new", &mut |step| {
            if step == Step::Written {
                existed.push(file.exists());
            }
            Ok(())
        });
        assert!(saved.is_ok(), "{saved:?}");
        assert_eq!(existed, [false], "{} was written in place", file.display());
    }
}

#[test]
fn a_document_named_like_a_temporary_file_is_saved_atomically() -> io::Result<()> {
    let folder = folder("temporary-name")?;
    let status = child(
        "save::tests::temporary_name_child",
        &[("PLEAT_NAME_FOLDER", &folder)],
    )?
    .wait()?;
    assert!(status.success(), "the child failed: {status}");
    fs::remove_dir_all(folder)
}

/// A named-user entry of a POSIX access list survives a save. Needs
/// `setfacl` and a file system with access lists; else it says so.
#[cfg(target_os = "linux")]
#[test]
fn a_save_keeps_the_access_list() -> io::Result<()> {
    use std::process::Command;
    let folder = folder("acl")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let set = Command::new("setfacl")
        .args(["-m", "u:nobody:r,g::-"])
        .arg(&file)
        .status();
    if !set.is_ok_and(|status| status.success()) {
        eprintln!("not checked: setfacl is missing or the file system has no access lists");
        return fs::remove_dir_all(folder);
    }
    let list = |path: &Path| -> io::Result<String> {
        let output = Command::new("getfacl")
            .args(["--omit-header", "--absolute-names"])
            .arg(path)
            .output()?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let before = list(&file)?;
    save(&file, b"new")?;
    assert_eq!(list(&file)?, before);
    assert!(before.contains("user:nobody:r--"), "{before}");
    fs::remove_dir_all(folder)
}

/// A file of a group other than the user's primary one keeps its group.
/// Needs a user in a second group (CI's runner is); else it says so.
#[cfg(unix)]
#[test]
fn a_save_keeps_the_group() -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let folder = folder("group")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let primary = fs::metadata(&file)?.gid();
    let output = std::process::Command::new("id").arg("-G").output()?;
    let other = String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter_map(|group| group.parse::<u32>().ok())
        .find(|&group| group != primary);
    let Some(other) = other else {
        eprintln!("not checked: this user is in one group only");
        return fs::remove_dir_all(folder);
    };
    std::os::unix::fs::chown(&file, None, Some(other))?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
    save(&file, b"new")?;
    assert_eq!(fs::metadata(&file)?.gid(), other);
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
    fs::remove_dir_all(folder)
}

/// A file without an access list stays without one, though the folder
/// has a default list that a new file would inherit.
#[cfg(target_os = "linux")]
#[test]
fn a_save_does_not_inherit_the_folders_access_list() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let folder = folder("default-acl")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
    let set = Command::new("setfacl")
        .args(["-d", "-m", "u:nobody:r"])
        .arg(&folder)
        .status();
    if !set.is_ok_and(|status| status.success()) {
        eprintln!("not checked: setfacl is missing or the file system has no access lists");
        return fs::remove_dir_all(folder);
    }
    save(&file, b"new")?;
    let output = Command::new("getfacl")
        .args(["--omit-header", "--absolute-names"])
        .arg(&file)
        .output()?;
    let list = String::from_utf8_lossy(&output.stdout);
    assert!(!list.contains("nobody"), "{list}");
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
    fs::remove_dir_all(folder)
}

/// Another user's file keeps its owner when root saves it. A normal
/// user cannot give a file away, so there the save fails instead; that
/// case needs a second user and is not checked here.
#[cfg(unix)]
#[test]
fn a_save_keeps_the_owner() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let folder = folder("owner")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    if std::os::unix::fs::chown(&file, Some(65_534), None).is_err() {
        eprintln!("not checked: only root can give a file to another user");
        return fs::remove_dir_all(folder);
    }
    save(&file, b"new")?;
    assert_eq!(fs::metadata(&file)?.uid(), 65_534);
    assert_eq!(fs::read(&file)?, b"new");
    fs::remove_dir_all(folder)
}

#[cfg(unix)]
#[test]
fn a_fifo_is_refused_without_blocking() -> io::Result<()> {
    let folder = folder("fifo")?;
    let fifo = folder.join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status()?;
    assert!(made.success());
    let error = save(&fifo, b"new").err().map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::InvalidInput));
    fs::remove_dir_all(folder)
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_set_id_and_sticky_bits() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("set-id")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o2640))?;
    save(&file, b"new")?;
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o7777, 0o2640);
    fs::remove_dir_all(folder)
}

/// Another process puts its own file at the temporary path before the
/// rename: the save fails and the document stays the old one.
#[cfg(unix)]
#[test]
fn a_swapped_temporary_file_is_not_installed() -> io::Result<()> {
    let folder = folder("swapped")?;
    let file = folder.join("a.txt");
    fs::write(&file, b"old")?;
    let decoy = folder.join("decoy");
    let result = save_with(&file, b"new", &mut |step| {
        if step == Step::Flushed {
            fs::write(&decoy, b"theirs")?;
            for temporary in temporaries(&folder)? {
                fs::rename(&decoy, temporary)?;
            }
        }
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&file)?, b"old");
    fs::remove_dir_all(folder)
}

/// What Pleat alone makes is written over only as Pleat knows it.
#[test]
fn an_own_file_is_replaced_only_as_it_is_known() -> io::Result<()> {
    let folder = folder("own")?;
    let file = folder.join("a.json");
    let is_changed = |saved: io::Result<_>| saved.is_err_and(|error| is_changed_on_disk(&error));
    let known = Known::Present(save_own(&file, b"1", Known::Absent)?);
    assert!(is_changed(save_own(&file, b"2", Known::Absent)));
    let known = Known::Present(save_own(&file, b"22", known)?);
    fs::write(&file, b"{broken")?;
    assert!(is_changed(save_own(&file, b"3", known)));
    assert_eq!(fs::read(&file)?, b"{broken");
    fs::remove_file(&file)?;
    save_own(&file, b"4", known)?;
    assert_eq!(fs::read(&file)?, b"4");
    assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
    fs::remove_dir_all(folder)
}

/// Also not one that is put there while the save goes on, even if its file looks
/// as the known one did.
#[cfg(unix)]
#[test]
fn an_own_file_is_never_saved_through_a_link() -> io::Result<()> {
    use super::save_own_with;
    use std::os::unix::fs::symlink;
    let folder = folder("own-link")?;
    let (file, other) = (folder.join("a.json"), folder.join("other.json"));
    symlink(&other, &file)?;
    assert!(save_own(&file, b"new", Known::Absent).is_err());
    assert!(!other.exists());
    for is_there in [false, true] {
        fs::remove_file(&file)?;
        let known = if is_there {
            fs::write(&file, b"old")?;
            Known::at(&file)?
        } else {
            Known::Absent
        };
        let saved = save_own_with(&file, b"new", known, &mut |step| {
            if step == Step::Flushed {
                if is_there {
                    fs::rename(&file, &other)?;
                }
                symlink(&other, &file)?;
            }
            Ok(())
        });
        assert!(saved.is_err_and(|error| is_changed_on_disk(&error)));
        assert!(fs::symlink_metadata(&file)?.is_symlink());
        assert_eq!(fs::read(&other).ok(), is_there.then(|| b"old".to_vec()));
    }
    fs::remove_dir_all(folder)
}

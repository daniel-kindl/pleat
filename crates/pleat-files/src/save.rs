//! Atomic save (spec R-009, plan increment 8b): the bytes go to a new
//! temporary file in the target's folder, which is flushed to disk and then
//! renamed over the target in one step. A crash at any point leaves either
//! the old file or the new one complete, never a mix.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The steps of a save, for the test hook that stops a save between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The temporary file exists and holds the bytes, not yet flushed.
    Written,
    /// The temporary file is flushed to disk; the target is unchanged.
    Flushed,
    /// The temporary file replaced the target.
    Renamed,
}

/// The temporary files of one process, numbered so that two saves never
/// pick the same name.
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// The suffix of every temporary file a save creates. A leftover one, after
/// a crash, is never the document: its name differs from the target's.
const TEMPORARY_SUFFIX: &str = ".pleat-save";

/// Saves `bytes` to `path` atomically, keeping the file's permissions. A
/// symbolic link stays a link: the file it points to is replaced.
///
/// # Errors
///
/// Fails without changing the file when the file is read-only, the folder
/// is not writable, the disk is full or another write error occurs. The
/// error names the reason; the temporary file is removed.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    save_with(path, bytes, &mut |_| Ok(()))
}

/// [`save`], calling `hook` after each step. An error from the hook stops
/// the save there, as a crash would, but removes the temporary file.
pub(crate) fn save_with(
    path: &Path,
    bytes: &[u8],
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<()> {
    let target = resolve(path)?;
    let existing = match fs::metadata(&target) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(metadata) = &existing {
        // A rename would replace a read-only file as if it were writable.
        if metadata.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the file is read-only",
            ));
        }
    }
    let (temporary, file) = create_temporary(&target)?;
    let result = write_and_replace(file, &temporary, &target, bytes, existing.as_ref(), hook);
    if result.is_err() {
        // Best effort: the error that stopped the save matters more.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The file to replace: the target of a symbolic link, else `path`.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(error) => Err(error),
    }
}

/// Creates a new temporary file in the target's folder, so the rename stays
/// on one file system.
fn create_temporary(target: &Path) -> io::Result<(PathBuf, File)> {
    let folder = match target.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let name = target
        .file_name()
        .map_or_else(|| "untitled".into(), |name| name.to_string_lossy());
    loop {
        let number = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = folder.join(format!(
            ".{name}.{}.{number}{TEMPORARY_SUFFIX}",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            // A leftover of an earlier crash of a process with the same id.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

fn write_and_replace(
    mut file: File,
    temporary: &Path,
    target: &Path,
    bytes: &[u8],
    existing: Option<&fs::Metadata>,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<()> {
    file.write_all(bytes)?;
    hook(Step::Written)?;
    if let Some(metadata) = existing {
        // On Unix this keeps the mode; on Windows ReplaceFileW keeps the
        // attributes.
        #[cfg(unix)]
        file.set_permissions(metadata.permissions())?;
        #[cfg(not(unix))]
        let _ = metadata;
    }
    file.sync_all()?;
    drop(file);
    hook(Step::Flushed)?;
    replace(temporary, target, existing.is_some())?;
    hook(Step::Renamed)
}

/// Renames `temporary` over `target` and flushes the rename to disk.
#[cfg(unix)]
fn replace(temporary: &Path, target: &Path, _existing: bool) -> io::Result<()> {
    fs::rename(temporary, target)?;
    // The rename is durable once the folder's entry is on disk.
    let folder = match target.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    File::open(folder)?.sync_all()
}

/// Replaces an existing target with `ReplaceFileW`, which keeps its
/// attributes; moves to a new one with `MoveFileExW`, flushed to disk.
#[cfg(windows)]
fn replace(temporary: &Path, target: &Path, existing: bool) -> io::Result<()> {
    if existing {
        pleat_os::replace_file(target, temporary)
    } else {
        pleat_os::move_new_file(temporary, target)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::{Step, TEMPORARY_SUFFIX, save, save_with};

    /// A fresh, empty folder for one test.
    fn folder(name: &str) -> io::Result<PathBuf> {
        let folder = std::env::temp_dir().join(format!("pleat-save-{}-{name}", std::process::id()));
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        fs::create_dir_all(&folder)?;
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
    /// the child does the save, so it can crash or be killed for real.
    #[cfg(target_os = "linux")]
    fn child(test: &str, env: &[(&str, &Path)]) -> io::Result<std::process::Child> {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .stdout(std::process::Stdio::null())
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
            assert!(!status.success(), "the child did not crash at {at}");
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
            if save(Path::new(&file), &texts[round % 2]).is_err() {
                return;
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_kill_at_any_time_leaves_one_complete_file() -> io::Result<()> {
        let folder = folder("kill")?;
        let file = folder.join("a.txt");
        fs::write(&file, loop_text(0))?;
        let texts = [loop_text(0), loop_text(1)];
        // A fixed sequence of delays from 0 to 39 ms, so a failure repeats.
        let mut seed: u64 = 0x5eed;
        for round in 0..40 {
            let mut saver = child(
                "save::tests::save_loop_child",
                &[("PLEAT_LOOP_FILE", &file)],
            )?;
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let delay = (seed >> 33) % 40;
            std::thread::sleep(std::time::Duration::from_millis(delay));
            saver.kill()?;
            saver.wait()?;
            let text = fs::read(&file)?;
            assert!(
                texts.contains(&text),
                "round {round}: the file is neither text ({} bytes)",
                text.len()
            );
        }
        fs::remove_dir_all(folder)
    }
}

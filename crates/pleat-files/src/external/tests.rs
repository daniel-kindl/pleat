use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use super::{
    Change, FileWatch, Known, Stamp, canonical, change, folded_units, holds, opens, read_at_most,
};

/// A new, empty folder for one test, never reused.
fn folder(name: &str) -> io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "pleat-external-{}-{nanos}-{number}-{name}",
        std::process::id()
    ));
    fs::create_dir(&folder)?;
    Ok(folder)
}

fn stamp(seconds: u64, len: u64) -> Stamp {
    Stamp {
        modified: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
        len,
    }
}

#[test]
fn a_file_changed_when_its_time_or_size_differ() {
    let known = Known::Present(stamp(10, 5));
    assert_eq!(change(known, Some(stamp(10, 5))), Change::None);
    assert_eq!(change(known, Some(stamp(11, 5))), Change::Changed);
    assert_eq!(change(known, Some(stamp(10, 6))), Change::Changed);
    assert_eq!(change(known, None), Change::Deleted);
}

#[test]
fn a_file_that_was_not_there_changed_when_it_appears() {
    assert_eq!(change(Known::Absent, None), Change::None);
    assert_eq!(change(Known::Absent, Some(stamp(1, 1))), Change::Changed);
}

#[test]
fn with_nothing_known_any_file_counts_as_changed() {
    // Recovered edits: a file there may have changed since they were made.
    assert_eq!(change(Known::Unknown, Some(stamp(1, 1))), Change::Changed);
    assert_eq!(change(Known::Unknown, None), Change::None);
}

#[test]
fn a_stamp_reads_the_file_and_none_without_one() -> io::Result<()> {
    let root = folder("stamp")?;
    let file = root.join("a.txt");
    assert_eq!(Stamp::at(&file)?, None);
    assert_eq!(Known::at(&file)?, Known::Absent);
    fs::write(&file, "four")?;
    let first = Stamp::at(&file)?.ok_or_else(|| io::Error::other("no stamp"))?;
    assert_eq!(first.len, 4);
    assert_eq!(Stamp::of_file(&fs::File::open(&file)?)?, first);
    // A write of the same size at another time is a change: the time is
    // set, as two writes in a row may share a time stamp.
    let later = first.modified + Duration::from_secs(2);
    fs::write(&file, "FOUR")?;
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(later)?;
    assert_eq!(
        change(Known::Present(first), Stamp::at(&file)?),
        Change::Changed
    );
    fs::remove_dir_all(root)
}

#[test]
fn the_watch_hints_at_a_write_a_replace_and_a_delete() -> io::Result<()> {
    let root = folder("watch")?;
    let file = root.join("a.txt");
    fs::write(&file, "one")?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&file, move || {
        sender.send(()).ok();
    })?;
    // Each step drains the hints before it acts, then needs one more.
    let hinted = |what: &str, act: &dyn Fn() -> io::Result<()>| -> io::Result<()> {
        // Settle, then drop hints of earlier steps.
        std::thread::sleep(Duration::from_millis(100));
        while hints.try_recv().is_ok() {}
        act()?;
        hints
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| io::Error::other(format!("no hint after {what}")))
    };
    hinted("a write", &|| fs::write(&file, "two"))?;
    let replacement = root.join("b.tmp");
    hinted("a replace", &|| {
        fs::write(&replacement, "three")?;
        fs::rename(&replacement, &file)
    })?;
    hinted("a delete", &|| fs::remove_file(&file))?;
    drop(watch);
    fs::remove_dir_all(root)
}

#[test]
fn one_watch_follows_several_files() -> io::Result<()> {
    let root = folder("watch-several")?;
    let elsewhere = folder("watch-elsewhere")?;
    // The last one is not there yet, as a signature may be.
    let files = [
        root.join("a.wasm"),
        elsewhere.join("b.wasm"),
        root.join("a.wasm.minisig"),
    ];
    for file in &files[..2] {
        fs::write(file, "one")?;
    }
    let (sender, hints) = mpsc::channel();
    let (watch, failed) = FileWatch::of_all(&files, move || {
        sender.send(()).ok();
    })?;
    assert!(failed.is_empty(), "{failed:?}");
    for file in &files {
        std::thread::sleep(Duration::from_millis(100));
        while hints.try_recv().is_ok() {}
        fs::write(file, "two")?;
        hints
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| io::Error::other(format!("no hint for {}", file.display())))?;
    }
    drop(watch);
    fs::remove_dir_all(root)?;
    fs::remove_dir_all(elsewhere)
}

#[test]
fn another_file_in_the_folder_gives_no_hint() -> io::Result<()> {
    let root = folder("watch-other")?;
    let file = root.join("a.txt");
    fs::write(&file, "one")?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&file, move || {
        sender.send(()).ok();
    })?;
    fs::write(root.join("other.txt"), "not it")?;
    assert!(hints.recv_timeout(Duration::from_millis(500)).is_err());
    drop(watch);
    fs::remove_dir_all(root)
}

#[test]
fn a_file_holds_only_the_same_bytes() -> io::Result<()> {
    let root = folder("holds")?;
    let file = root.join("a.txt");
    assert!(!holds(&file, b"") && !opens(&file));
    fs::write(&file, "one")?;
    assert!(holds(&file, b"one") && opens(&file));
    for other in ["on", "ona", "one1", ""] {
        assert!(!holds(&file, other.as_bytes()), "{other}");
    }
    assert!(!holds(&root, b"") && !opens(&root));
    fs::remove_dir_all(root)
}

/// One folder that cannot be watched says so, and the others are.
#[test]
fn a_missing_folder_does_not_end_the_watch_of_the_others() -> io::Result<()> {
    let root = folder("watch-missing")?;
    let file = root.join("a.txt");
    fs::write(&file, "one")?;
    let paths = [root.join("none").join("b.txt"), file.clone()];
    let (sender, hints) = mpsc::channel();
    let (watch, failed) = FileWatch::of_all(&paths, move || {
        sender.send(()).ok();
    })?;
    let failed: Vec<_> = failed.into_iter().map(|(folder, _)| folder).collect();
    assert_eq!(failed, [root.join("none")]);
    fs::write(&file, "two")?;
    assert!(hints.recv_timeout(Duration::from_secs(5)).is_ok());
    assert!(FileWatch::new(&paths[0], || ()).is_err());
    drop(watch);
    fs::remove_dir_all(root)
}

/// Who reads the file at each hint would never stop.
#[test]
fn a_read_gives_no_hint() -> io::Result<()> {
    let root = folder("watch-read")?;
    let file = root.join("a.txt");
    fs::write(&file, "one")?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&file, move || {
        sender.send(()).ok();
    })?;
    super::read(&file)?;
    assert!(hints.recv_timeout(Duration::from_millis(500)).is_err());
    fs::write(&file, "two")?;
    assert!(hints.recv_timeout(Duration::from_secs(5)).is_ok());
    drop(watch);
    fs::remove_dir_all(root)
}

#[test]
fn a_save_returns_the_stamp_the_file_then_has() -> io::Result<()> {
    let root = folder("save-stamp")?;
    let file = root.join("a.txt");
    for text in ["first", "second, longer", "third"] {
        let saved = crate::save(&file, text.as_bytes())?;
        // Two saves in a row: the second one's stamp is what is there.
        assert_eq!(
            change(Known::Present(saved), Stamp::at(&file)?),
            Change::None
        );
    }
    fs::remove_dir_all(root)
}

#[test]
fn a_file_with_more_bytes_than_allowed_is_not_read() -> io::Result<()> {
    let root = folder("at-most")?;
    let file = root.join("a.toml");
    fs::write(&file, "12345")?;
    assert_eq!(read_at_most(&file, 5)?.0, b"12345");
    let error = read_at_most(&file, 4).err().map(|error| error.to_string());
    assert_eq!(error.as_deref(), Some("it has more than 4 bytes"));
    fs::remove_dir_all(root)
}

#[test]
fn a_read_knows_the_stamp_of_what_it_read() -> io::Result<()> {
    let root = folder("read")?;
    let file = root.join("a.txt");
    fs::write(&file, "text")?;
    let (bytes, known) = super::read(&file)?;
    assert_eq!(bytes, b"text");
    assert_eq!(change(known, Stamp::at(&file)?), Change::None);
    assert_eq!(
        super::read(&root.join("missing.txt"))
            .map_err(|error| error.kind())
            .err(),
        Some(io::ErrorKind::NotFound)
    );
    fs::remove_dir_all(root)
}

#[test]
fn a_write_by_someone_else_during_a_checked_save_is_kept() -> io::Result<()> {
    let root = folder("checked-save")?;
    let file = root.join("a.txt");
    fs::write(&file, "old")?;
    let known = Known::at(&file)?;
    // Someone else writes the file while the save's bytes are flushed.
    let error = crate::save::save_checked_with(&file, b"mine", known, &mut |step| {
        if step == crate::save::Step::Flushed {
            fs::write(&file, "theirs, longer")?;
        }
        Ok(())
    })
    .err()
    .ok_or_else(|| io::Error::other("the save went through"))?;
    assert!(super::is_changed_on_disk(&error));
    assert_eq!(fs::read(&file)?, b"theirs, longer");
    // No temporary file is left.
    assert_eq!(fs::read_dir(&root)?.count(), 1);
    // A file as known is saved.
    let known = Known::at(&file)?;
    crate::save_checked(&file, b"mine", known)?;
    assert_eq!(fs::read(&file)?, b"mine");
    fs::remove_dir_all(root)
}

#[test]
fn an_unattended_save_does_not_write_a_deleted_file_again() -> io::Result<()> {
    let root = folder("unattended-deleted")?;
    let file = root.join("a.txt");
    fs::write(&file, "old")?;
    let known = Known::at(&file)?;
    // Gone before the save starts.
    fs::remove_file(&file)?;
    let error = crate::save_unattended(&file, b"mine", known)
        .err()
        .ok_or_else(|| io::Error::other("the save went through"))?;
    assert!(super::is_changed_on_disk(&error), "{error}");
    assert_eq!(fs::read_dir(&root)?.count(), 0);
    // Gone while the save's bytes are flushed.
    fs::write(&file, "old")?;
    let known = Known::at(&file)?;
    let error = crate::save::save_unattended_with(&file, b"mine", known, &mut |step| {
        if step == crate::save::Step::Flushed {
            fs::remove_file(&file)?;
        }
        Ok(())
    })
    .err()
    .ok_or_else(|| io::Error::other("the save went through"))?;
    assert!(super::is_changed_on_disk(&error), "{error}");
    // Neither the file nor a temporary file is left.
    assert_eq!(fs::read_dir(&root)?.count(), 0);
    fs::remove_dir_all(root)
}

#[test]
fn an_unattended_save_writes_only_over_the_file_as_known() -> io::Result<()> {
    let root = folder("unattended")?;
    let file = root.join("a.txt");
    // A new document's first save creates its file.
    let stamp = crate::save_unattended(&file, b"one", Known::Absent)?;
    assert_eq!(fs::read(&file)?, b"one");
    let stamp = crate::save_unattended(&file, b"two", Known::Present(stamp))?;
    assert_eq!(fs::read(&file)?, b"two");
    // Written by someone else, or not known at all: kept.
    fs::write(&file, "theirs, longer")?;
    for known in [Known::Present(stamp), Known::Absent, Known::Unknown] {
        let error = crate::save_unattended(&file, b"mine", known)
            .err()
            .ok_or_else(|| io::Error::other("the save went through"))?;
        assert!(super::is_changed_on_disk(&error), "{known:?}: {error}");
    }
    assert_eq!(fs::read(&file)?, b"theirs, longer");
    assert_eq!(fs::read_dir(&root)?.count(), 1);
    fs::remove_dir_all(root)
}

#[test]
fn names_are_compared_as_the_file_system_does() {
    use std::ffi::OsStr;
    assert!(super::same_name(
        OsStr::new("notes.txt"),
        OsStr::new("notes.txt")
    ));
    assert_eq!(
        super::same_name(OsStr::new("NOTES.txt"), OsStr::new("notes.txt")),
        cfg!(windows)
    );
    assert!(!super::same_name(
        OsStr::new("other.txt"),
        OsStr::new("notes.txt")
    ));
}

#[cfg(windows)]
#[test]
fn a_file_opened_by_another_spelling_is_watched() -> io::Result<()> {
    let root = folder("watch-case")?;
    fs::write(root.join("notes.txt"), "one")?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&root.join("NOTES.TXT"), move || {
        sender.send(()).ok();
    })?;
    std::thread::sleep(Duration::from_millis(100));
    while hints.try_recv().is_ok() {}
    fs::write(root.join("notes.txt"), "two")?;
    hints
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| io::Error::other("no hint after a write"))?;
    drop(watch);
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_linked_file_is_watched_where_it_is() -> io::Result<()> {
    let root = folder("watch-link")?;
    let elsewhere = folder("watch-link-target")?;
    let target = elsewhere.join("real.txt");
    fs::write(&target, "one")?;
    let link = root.join("link.txt");
    std::os::unix::fs::symlink(&target, &link)?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&link, move || {
        sender.send(()).ok();
    })?;
    std::thread::sleep(Duration::from_millis(100));
    while hints.try_recv().is_ok() {}
    fs::write(&target, "two, longer")?;
    hints
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| io::Error::other("no hint after a write to the link's file"))?;
    drop(watch);
    fs::remove_dir_all(root)?;
    fs::remove_dir_all(elsewhere)
}

#[cfg(unix)]
#[test]
fn a_link_that_goes_gives_a_hint() -> io::Result<()> {
    let root = folder("watch-link-goes")?;
    let elsewhere = folder("watch-link-goes-target")?;
    let target = elsewhere.join("real.txt");
    fs::write(&target, "one")?;
    let link = root.join("link.txt");
    std::os::unix::fs::symlink(&target, &link)?;
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&link, move || {
        sender.send(()).ok();
    })?;
    std::thread::sleep(Duration::from_millis(100));
    while hints.try_recv().is_ok() {}
    fs::remove_file(&link)?;
    hints
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| io::Error::other("no hint after the link was deleted"))?;
    drop(watch);
    fs::remove_dir_all(root)?;
    fs::remove_dir_all(elsewhere)
}

#[cfg(unix)]
#[test]
fn a_link_whose_file_is_missing_is_watched_where_the_file_was() -> io::Result<()> {
    let root = folder("watch-dangling")?;
    let elsewhere = folder("watch-dangling-target")?;
    let target = elsewhere.join("real.txt");
    let link = root.join("link.txt");
    std::os::unix::fs::symlink(&target, &link)?;
    assert_eq!(
        super::watched_file(&link),
        Some(fs::canonicalize(&elsewhere)?.join("real.txt"))
    );
    let (sender, hints) = mpsc::channel();
    let watch = FileWatch::new(&link, move || {
        sender.send(()).ok();
    })?;
    std::thread::sleep(Duration::from_millis(100));
    while hints.try_recv().is_ok() {}
    fs::write(&target, "back")?;
    hints
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| io::Error::other("no hint when the link's file came back"))?;
    drop(watch);
    fs::remove_dir_all(root)?;
    fs::remove_dir_all(elsewhere)
}

#[cfg(unix)]
#[test]
fn a_save_through_a_link_pointed_elsewhere_meanwhile_is_refused() -> io::Result<()> {
    let root = folder("save-retarget")?;
    let first = root.join("first.txt");
    let second = root.join("second.txt");
    fs::write(&first, "first")?;
    fs::write(&second, "second")?;
    let link = root.join("link.txt");
    std::os::unix::fs::symlink(&first, &link)?;
    let known = Known::at(&link)?;
    let error = crate::save::save_checked_with(&link, b"mine", known, &mut |step| {
        if step == crate::save::Step::Flushed {
            fs::remove_file(&link)?;
            std::os::unix::fs::symlink(&second, &link)?;
        }
        Ok(())
    })
    .err()
    .ok_or_else(|| io::Error::other("the save went through"))?;
    assert!(super::is_changed_on_disk(&error));
    assert_eq!(fs::read(&first)?, b"first");
    assert_eq!(fs::read(&second)?, b"second");
    // No temporary file is left.
    assert_eq!(fs::read_dir(&root)?.count(), 3);
    fs::remove_dir_all(root)
}

#[cfg(target_os = "linux")]
#[test]
fn a_fifo_in_place_of_the_file_is_not_read() -> io::Result<()> {
    let root = folder("read-fifo")?;
    let fifo = root.join("fifo");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status()?;
    assert!(made.success(), "mkfifo: {made}");
    // Without a writer, a blocking open would wait for ever.
    let error = super::read(&fifo)
        .err()
        .ok_or_else(|| io::Error::other("a FIFO was read"))?;
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    fs::remove_dir_all(root)
}

#[test]
fn every_spelling_of_a_file_has_one_canonical_path() -> io::Result<()> {
    let root = folder("canonical")?;
    fs::create_dir(root.join("sub"))?;
    // Also while the file does not exist, as for a new document.
    for name in ["there.txt", "missing.txt", "gone/deeper/a.txt"] {
        let file = root.join(name);
        if name == "there.txt" {
            fs::write(&file, "text")?;
        }
        let path = canonical(&file);
        assert!(path.is_absolute(), "{}", path.display());
        assert_eq!(canonical(&root.join("sub").join("..").join(name)), path);
        assert_ne!(canonical(&root.join("other.txt")), path);
        #[cfg(windows)]
        assert_eq!(canonical(&root.join(name.to_uppercase())), path);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&root, root.join("link"))?;
        for name in ["there.txt", "missing.txt", "gone/deeper/a.txt"] {
            assert_eq!(
                canonical(&root.join("link").join(name)),
                canonical(&root.join(name))
            );
        }
        std::os::unix::fs::symlink(root.join("there.txt"), root.join("linked.txt"))?;
        assert_eq!(
            canonical(&root.join("linked.txt")),
            canonical(&root.join("there.txt"))
        );
    }
    fs::remove_dir_all(&root)
}

#[test]
fn windows_names_compare_unit_by_unit_in_one_case() {
    let folded = |name: &str| folded_units(name.encode_utf16());
    // A text's lower case would make the last letter of the first another.
    assert_eq!(folded("\u{391}\u{3a3}.txt"), folded("\u{3b1}\u{3c3}.TXT"));
    assert_eq!(folded("\u{3a3}"), folded("\u{3c2}"));
    assert_eq!(folded("\u{17d}"), folded("\u{17e}"));
    // Letters whose upper case is two letters in a text.
    assert_eq!(folded("\u{1f88}"), folded("\u{1f80}"));
    assert_eq!(folded("\u{1fbc}"), folded("\u{1fb3}"));
    // No longer results, and no change to what is not valid Unicode.
    assert_ne!(folded("stra\u{df}e"), folded("STRASSE"));
    assert_eq!(
        folded("\u{1f40e}"),
        "\u{1f40e}".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(folded_units([0xd800, 0x41].into_iter()), [0xd800, 0x61]);
}

/// Names that the file system takes for one must also have one canonical
/// path while no such file exists. The file system says which: it refuses
/// to create the second.
#[cfg(windows)]
#[test]
fn missing_names_that_windows_takes_for_one_have_one_path() -> io::Result<()> {
    let (missing, root) = (folder("case-missing")?, folder("case")?);
    let key = |name: &std::ffi::OsStr| canonical(&missing.join(name));
    let mut same = 0;
    let mut missed = Vec::new();
    for unit in 0x20..=0xffff_u32 {
        // Han, Hangul and private use: tens of thousands without case.
        if matches!(unit, 0x3400..=0x9fff | 0xac00..=0xd7a3 | 0xe000..=0xf8ff) {
            continue;
        }
        let Some(letter) = char::from_u32(unit) else {
            continue;
        };
        if "\"*/:<>?\\|".contains(letter) {
            continue;
        }
        let name = std::ffi::OsString::from(format!("x{letter}.txt"));
        let file = root.join(&name);
        match fs::File::create_new(&file) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                same += 1;
                let first = fs::canonicalize(&file)?;
                let first = first.file_name().unwrap_or_default();
                if key(first) != key(&name) {
                    missed.push((first.to_owned(), name));
                }
            }
            Err(error) => return Err(error),
        }
    }
    assert_eq!(missed, []);
    assert!(same > 500, "{same}");
    assert_eq!(key("Q.txt".as_ref()), key("q.txt".as_ref()));
    fs::remove_dir(&missing)?;
    fs::remove_dir_all(&root)
}

#[test]
fn a_path_of_very_many_missing_folders_has_a_canonical_path() -> io::Result<()> {
    // As long as a second launch may send. On a small stack, so that work
    // that grows with the depth of the path cannot hide.
    let deep = folder("deep")?;
    let path = deep.join("a/".repeat(30_000)).join("b.txt");
    let found = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || canonical(&path))?
        .join()
        .map_err(|_| io::Error::other("the thread panicked"))?;
    assert!(found.starts_with(canonical(&deep)));
    assert_eq!(
        found.components().count(),
        canonical(&deep).components().count() + 30_001
    );
    fs::remove_dir(&deep)
}

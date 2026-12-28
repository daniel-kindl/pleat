use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pleat_fixtures::Damage;

use super::{
    Checkpoint, DocumentId, Entry, LONGEST_DELAY, Outcome, QUIET_DELAY, Schedule, State, Store,
    decode, encode,
};
use crate::{FileFormat, TextEncoding};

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
        "pleat-recovery-{}-{nanos}-{number}-{name}",
        std::process::id()
    ));
    fs::create_dir(&folder)?;
    Ok(folder)
}

/// A checkpoint of `text`. The path is made absolute as the store makes it,
/// so `/a.txt` gets a drive on Windows.
fn text(path: &str, text: &str) -> Checkpoint {
    Checkpoint {
        path: Some(std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path))),
        format: FileFormat::default(),
        text: text.to_owned(),
    }
}

/// A store as a crash leaves it: the process ends without closing its
/// session, which frees the session's lock. Other tests of this binary fork
/// child processes, and a child shares the lock until it starts its own
/// program, so this waits until the lock is free.
fn crash(store: Store) {
    let lock = super::lock_file(&store.session);
    drop(store);
    for _ in 0..200 {
        let free = fs::File::options()
            .read(true)
            .write(true)
            .open(&lock)
            .is_ok_and(|file| file.try_lock().is_ok());
        if free {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the lock of a dropped store stays taken");
}

/// What a launch would offer to recover, once there is something. A probe
/// holds a session's lock for a moment, and a child process that another
/// test forks then shares it until it starts its program: the session looks
/// running for that moment, so this tries again for up to 2 s. Tests that
/// expect no offer call [`Store::orphans`] directly.
fn orphans(store: &Store) -> io::Result<Vec<super::Orphan>> {
    for _ in 0..200 {
        let found = store.orphans()?;
        if !found.is_empty() {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(Vec::new())
}

/// The texts a launch would offer to recover, newest first.
fn offered(store: &Store) -> io::Result<Vec<String>> {
    orphans(store)?
        .iter()
        .map(|orphan| orphan.read().map(|checkpoint| checkpoint.text))
        .collect()
}

fn written(outcome: io::Result<Outcome>) -> io::Result<()> {
    assert_eq!(outcome?, Outcome::Written);
    Ok(())
}

#[test]
fn a_checkpoint_is_due_2_s_after_the_last_edit() {
    let start = Instant::now();
    let mut schedule = Schedule::default();
    assert_eq!(schedule.deadline(), None);
    assert!(!schedule.is_pending());
    schedule.edited(start);
    assert!(schedule.is_pending());
    // The spec's numbers, not the constants: a changed delay fails here.
    assert!(!schedule.is_due(start + Duration::from_millis(1999)));
    assert!(schedule.is_due(start + Duration::from_secs(2)));
    assert_eq!(QUIET_DELAY, Duration::from_secs(2));
    schedule.clear();
    assert!(!schedule.is_pending());
    assert!(!schedule.is_due(start + QUIET_DELAY));
}

#[test]
fn while_typing_goes_on_a_checkpoint_is_due_5_s_after_the_first_edit() {
    let start = Instant::now();
    let mut schedule = Schedule::default();
    // An edit every second: never 2 s of quiet.
    for second in 0..8 {
        schedule.edited(start + Duration::from_secs(second));
    }
    assert_eq!(schedule.deadline(), Some(start + Duration::from_secs(5)));
    assert_eq!(LONGEST_DELAY, Duration::from_secs(5));
    schedule.clear();
    schedule.edited(start + Duration::from_secs(8));
    assert_eq!(schedule.deadline(), Some(start + Duration::from_secs(10)));
}

#[test]
fn a_checkpoint_keeps_the_text_the_path_and_the_format() -> io::Result<()> {
    // Absolute on every system: on Windows that needs a drive, and a
    // relative stored path decodes as untitled.
    let checkpoint = Checkpoint {
        format: FileFormat {
            encoding: TextEncoding::Utf16Be,
            bom: true,
        },
        ..text("/some where/ü.txt", "line 1\r\nline 2\n\0 after a NUL")
    };
    assert_eq!(decode(encode(checkpoint.clone()))?, checkpoint);
    let untitled = Checkpoint {
        path: None,
        format: FileFormat::default(),
        text: String::new(),
    };
    assert_eq!(decode(encode(untitled.clone()))?, untitled);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_survives_a_checkpoint() -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff\xfe.txt"));
    let checkpoint = Checkpoint {
        path: Some(path),
        format: FileFormat::default(),
        text: "x".to_owned(),
    };
    assert_eq!(decode(encode(checkpoint.clone()))?, checkpoint);
    Ok(())
}

#[test]
fn a_damaged_checkpoint_is_an_error() {
    for bytes in [
        Vec::new(),
        b"short".to_vec(),
        b"text and no header at all".to_vec(),
    ] {
        assert_eq!(
            decode(bytes).map_err(|error| error.kind()),
            Err(io::ErrorKind::InvalidData)
        );
    }
    let mut bytes = encode(text("/a", "x"));
    let at = bytes.len() - 12;
    bytes[at] = b'?';
    assert!(decode(bytes).is_err());
}

/// AC-044: a checkpoint with several damages is refused or reads back.
#[test]
fn a_checkpoint_with_seeded_damage_is_refused_or_reads_back() -> io::Result<()> {
    let whole = encode(text("/a/é.txt", "one\ntwo é\n"));
    let parts = ["\0", "\n", "path -", "bom 1", "00", "é"];
    let mut taken = 0;
    for seed in 0..20_000 {
        let Ok(checkpoint) = decode(Damage::new(seed, &parts).bytes(&whole)) else {
            continue;
        };
        taken += 1;
        let path = checkpoint.path.as_deref();
        assert!(path.is_none_or(Path::is_absolute), "seed {seed}");
        let again = decode(encode(checkpoint.clone()))?;
        assert_eq!(again, checkpoint, "seed {seed}");
    }
    assert!(taken > 200, "{taken} taken");
    Ok(())
}

#[test]
fn after_a_crash_the_next_launch_offers_the_latest_text() -> io::Result<()> {
    let root = folder("crash")?;
    let mut first = Store::open(&root, super::DEFAULT_CAP)?;
    let document = DocumentId(1);
    written(first.checkpoint(document, 1, text("/a.txt", "one")))?;
    written(first.checkpoint(document, 2, text("/a.txt", "one two")))?;
    crash(first);

    let next = Store::open(&root, super::DEFAULT_CAP)?;
    let orphans = orphans(&next)?;
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].read()?, text("/a.txt", "one two"));
    assert_eq!(orphans[0].path()?, text("/a.txt", "").path);
    next.discard(&orphans[0])?;
    assert_eq!(next.orphans()?, Vec::new());
    next.close()?;
    // Nothing is left but the store's own lock file.
    let left: Vec<_> = fs::read_dir(&root)?
        .map(|item| item.map(|item| item.file_name()))
        .collect::<io::Result<_>>()?;
    assert_eq!(left, [std::ffi::OsString::from("store.lock")]);
    fs::remove_dir_all(root)
}

#[test]
fn a_running_session_and_a_closed_one_are_not_offered() -> io::Result<()> {
    let root = folder("live")?;
    let mut running = Store::open(&root, super::DEFAULT_CAP)?;
    let document = DocumentId(2);
    written(running.checkpoint(document, 1, text("/live.txt", "live")))?;
    let mut closing = Store::open(&root, super::DEFAULT_CAP)?;
    let other = DocumentId(3);
    written(closing.checkpoint(other, 1, text("/closed.txt", "closed")))?;
    closing.close()?;

    let next = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(next.orphans()?, Vec::new());
    // Once the running process is gone, its text is offered.
    crash(running);
    assert_eq!(offered(&next)?, vec!["live".to_owned()]);
    fs::remove_dir_all(root)
}

#[test]
fn a_saved_document_is_not_offered_and_older_checkpoints_are_stale() -> io::Result<()> {
    let root = folder("saved")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    let document = DocumentId(4);
    written(store.checkpoint(document, 3, text("/a.txt", "three")))?;
    store.forget(document, 4)?;
    // A checkpoint of revision 4 that was under way when the save happened.
    assert_eq!(
        store.checkpoint(document, 4, text("/a.txt", "four"))?,
        Outcome::Stale
    );
    written(store.checkpoint(document, 5, text("/a.txt", "five")))?;
    assert_eq!(
        store.checkpoint(document, 5, text("/a.txt", "five again"))?,
        Outcome::Stale
    );
    crash(store);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(offered(&next)?, vec!["five".to_owned()]);
    fs::remove_dir_all(root)
}

#[test]
fn forgetting_the_earlier_documents_keeps_the_later_ones() -> io::Result<()> {
    let root = folder("forget-before")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    for (document, content) in [(1, "one"), (2, "two"), (3, "three"), (4, "four")] {
        written(store.checkpoint(DocumentId(document), 7, text("/a.txt", content)))?;
    }
    store.forget_before(DocumentId(3))?;
    assert_eq!(stored(&root)?, ["four", "three"]);
    drop(store);
    fs::remove_dir_all(root)
}

/// Every checkpoint text in the store, sorted.
fn stored(root: &Path) -> io::Result<Vec<String>> {
    let mut texts = Vec::new();
    for session in fs::read_dir(root)? {
        let session = session?.path();
        if !session.is_dir() {
            continue;
        }
        for (_, _, file) in super::checkpoints_in(&session)? {
            texts.push(decode(fs::read(file)?)?.text);
        }
    }
    texts.sort();
    Ok(texts)
}

/// A text of `size` bytes in total once written, header included.
fn sized(name: &str, size: usize) -> Checkpoint {
    let overhead = encode(text("/f", name)).len() - name.len();
    let mut checkpoint = text("/f", name);
    checkpoint
        .text
        .push_str(&".".repeat(size - overhead - name.len()));
    checkpoint
}

fn names(texts: Vec<String>) -> Vec<String> {
    texts
        .into_iter()
        .map(|text| text.trim_end_matches('.').to_owned())
        .collect()
}

#[test]
fn over_the_cap_closed_sessions_go_first_then_older_revisions() -> io::Result<()> {
    let root = folder("evict")?;
    // Room for four checkpoints of 100 bytes.
    let cap = 400;
    let mut closed = Store::open(&root, cap)?;
    let closed_document = DocumentId(5);
    written(closed.checkpoint(closed_document, 1, sized("closed", 100)))?;
    closed.close()?;
    let mut crashed = Store::open(&root, cap)?;
    let crashed_document = DocumentId(6);
    written(crashed.checkpoint(crashed_document, 1, sized("crashed-old", 100)))?;
    std::thread::sleep(Duration::from_millis(20));
    written(crashed.checkpoint(crashed_document, 2, sized("crashed-new", 100)))?;
    crash(crashed);

    let mut store = Store::open(&root, cap)?;
    let document = DocumentId(7);
    written(store.checkpoint(document, 1, sized("mine-1", 100)))?;
    assert_eq!(
        names(stored(&root)?),
        ["closed", "crashed-new", "crashed-old", "mine-1"]
    );
    // Full: the closed session's checkpoint goes first.
    written(store.checkpoint(document, 2, sized("mine-2", 100)))?;
    assert_eq!(
        names(stored(&root)?),
        ["crashed-new", "crashed-old", "mine-1", "mine-2"]
    );
    // Then the oldest older revision of a dirty document.
    written(store.checkpoint(document, 3, sized("mine-3", 100)))?;
    assert_eq!(
        names(stored(&root)?),
        ["crashed-new", "mine-1", "mine-2", "mine-3"]
    );
    written(store.checkpoint(document, 4, sized("mine-4", 100)))?;
    assert_eq!(
        names(stored(&root)?),
        ["crashed-new", "mine-2", "mine-3", "mine-4"]
    );
    // The crashed session's latest checkpoint is still offered.
    assert_eq!(names(offered(&store)?), ["crashed-new"]);
    fs::remove_dir_all(root)
}

/// The file system's clock is coarse, so checkpoints written close together
/// can share a time; the folder lists them in any order.
#[test]
fn revisions_with_the_same_time_go_oldest_first() {
    let session = Path::new("/store/1-1");
    for state in [State::Closed, State::Crashed] {
        let entries = [3, 2, 1].map(|revision| Entry {
            session: session.to_path_buf(),
            state,
            document: 1,
            revision,
            file: session.join(super::file_name(1, revision)),
            size: 100,
            modified: std::time::SystemTime::UNIX_EPOCH,
        });
        let (before, after) =
            super::evictions(&entries, Path::new("/store/2-2"), 1, 100, 300).unwrap_or_default();
        let gone: Vec<u64> = before.iter().map(|entry| entry.revision).collect();
        assert_eq!((gone, after.len()), (vec![1], 0), "{state:?}");
    }
}

#[test]
fn when_no_eviction_makes_room_the_checkpoint_is_skipped_until_space_is_free() -> io::Result<()> {
    let root = folder("skip")?;
    let cap = 300;
    let mut crashed = Store::open(&root, cap)?;
    let crashed_document = DocumentId(8);
    written(crashed.checkpoint(crashed_document, 1, sized("crashed", 200)))?;
    crash(crashed);

    let mut store = Store::open(&root, cap)?;
    let small = DocumentId(9);
    written(store.checkpoint(small, 1, sized("small", 100)))?;
    let large = DocumentId(10);
    // Only latest checkpoints of dirty documents: none may go.
    assert_eq!(
        store.checkpoint(large, 1, sized("large", 150))?,
        Outcome::Skipped(vec![large])
    );
    assert_eq!(store.unprotected(), vec![large]);
    assert_eq!(names(stored(&root)?), ["crashed", "small"]);
    // Another edit of the small document: its own older checkpoint makes
    // room, so it is protected; the large one still is not.
    written(store.checkpoint(small, 2, sized("small-2", 100)))?;
    assert_eq!(store.unprotected(), vec![large]);
    assert_eq!(
        store.checkpoint(large, 2, sized("large", 150))?,
        Outcome::Skipped(vec![large])
    );
    // The crashed document is recovered or discarded: space is free again.
    let orphans = orphans(&store)?;
    store.discard(&orphans[0])?;
    written(store.checkpoint(large, 3, sized("large", 150)))?;
    assert_eq!(store.unprotected(), Vec::<DocumentId>::new());
    assert_eq!(names(stored(&root)?), ["large", "small-2"]);
    fs::remove_dir_all(root)
}

#[test]
fn a_document_larger_than_the_cap_is_skipped_and_others_are_kept() -> io::Result<()> {
    let root = folder("too-large")?;
    let mut store = Store::open(&root, 150)?;
    let document = DocumentId(11);
    written(store.checkpoint(document, 1, sized("kept", 100)))?;
    let large = DocumentId(12);
    assert_eq!(
        store.checkpoint(large, 1, sized("large", 200))?,
        Outcome::Skipped(vec![large])
    );
    assert_eq!(names(stored(&root)?), ["kept"]);
    fs::remove_dir_all(root)
}

#[test]
fn a_checkpoint_replaces_its_own_latest_when_only_that_makes_room() -> io::Result<()> {
    let root = folder("replace")?;
    let mut store = Store::open(&root, 150)?;
    let document = DocumentId(13);
    written(store.checkpoint(document, 1, sized("first", 100)))?;
    written(store.checkpoint(document, 2, sized("second", 100)))?;
    assert_eq!(names(stored(&root)?), ["second"]);
    fs::remove_dir_all(root)
}

#[test]
fn a_store_that_cannot_be_created_is_an_error() -> io::Result<()> {
    let root = folder("not-a-folder")?;
    let file = root.join("file");
    fs::write(&file, "")?;
    assert!(Store::open(&file.join("recovery"), super::DEFAULT_CAP).is_err());
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn checkpoints_are_private_to_the_user() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = folder("private")?.join("recovery");
    let store = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(fs::metadata(&root)?.permissions().mode() & 0o777, 0o700);
    assert_eq!(
        fs::metadata(&store.session)?.permissions().mode() & 0o777,
        0o700
    );
    fs::remove_dir_all(root.parent().unwrap_or(&root))
}

#[test]
fn a_save_keeps_the_checkpoint_of_a_later_edit() -> io::Result<()> {
    let root = folder("save-order")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    let document = DocumentId(1);
    written(store.checkpoint(document, 3, text("/a.txt", "three")))?;
    // Saved at revision 4, edited to 5 and checkpointed before the save's
    // own clean-up ran.
    written(store.checkpoint(document, 5, text("/a.txt", "five")))?;
    store.forget(document, 4)?;
    crash(store);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(offered(&next)?, vec!["five".to_owned()]);
    fs::remove_dir_all(root)
}

#[test]
fn a_relative_path_is_stored_absolute() -> io::Result<()> {
    let root = folder("relative")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    written(store.checkpoint(DocumentId(1), 1, text("notes.txt", "x")))?;
    crash(store);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    let path = orphans(&next)?[0].path()?;
    assert_eq!(path, Some(std::env::current_dir()?.join("notes.txt")));
    fs::remove_dir_all(root)
}

#[test]
fn what_the_store_did_not_write_is_never_removed() -> io::Result<()> {
    let root = folder("foreign")?;
    // A folder of someone else's, one named like a session but without a
    // lock file, and a crashed session with a file the store did not write.
    fs::create_dir_all(root.join("photos"))?;
    fs::write(root.join("photos").join("a.jpg"), "a")?;
    fs::create_dir_all(root.join("12-34"))?;
    fs::write(root.join("12-34").join("1-1.checkpoint"), "not ours")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    let session = crashed.session.clone();
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "x")))?;
    fs::write(session.join("notes"), "mine")?;
    crash(crashed);

    let next = Store::open(&root, super::DEFAULT_CAP)?;
    // The look-alike session is not offered.
    let orphans = orphans(&next)?;
    assert_eq!(orphans.len(), 1);
    next.discard(&orphans[0])?;
    next.close()?;
    assert_eq!(fs::read(root.join("photos").join("a.jpg"))?, b"a");
    assert_eq!(
        fs::read(root.join("12-34").join("1-1.checkpoint"))?,
        b"not ours"
    );
    assert_eq!(fs::read(session.join("notes"))?, b"mine");
    fs::remove_dir_all(root)
}

#[test]
fn a_recovered_checkpoint_moves_without_a_second_copy() -> io::Result<()> {
    let root = folder("adopt")?;
    // Room for one copy only.
    let cap = 200;
    let mut crashed = Store::open(&root, cap)?;
    written(crashed.checkpoint(DocumentId(1), 7, sized("large", 150)))?;
    crash(crashed);

    let mut store = Store::open(&root, cap)?;
    let orphans = orphans(&store)?;
    let document = DocumentId(1);
    store.adopt(&orphans[0], document, 1)?;
    assert_eq!(store.orphans()?, Vec::new());
    assert_eq!(names(stored(&root)?), ["large"]);
    // A later edit replaces it within the cap.
    written(store.checkpoint(document, 2, sized("edited", 150)))?;
    assert_eq!(names(stored(&root)?), ["edited"]);
    // The orphan is gone, so a second launch cannot recover it again.
    assert!(store.adopt(&orphans[0], DocumentId(2), 1).is_err());
    crash(store);
    let next = Store::open(&root, cap)?;
    assert_eq!(names(offered(&next)?), ["edited"]);
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_checkpoint_file_is_private_to_the_user() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = folder("private-file")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    written(store.checkpoint(DocumentId(1), 1, text("/a.txt", "secret")))?;
    let (_, _, file) = super::checkpoints_in(&store.session)?.remove(0);
    assert_eq!(fs::metadata(file)?.permissions().mode() & 0o777, 0o600);
    fs::remove_dir_all(root)
}

/// A checkpoint has a protected, owner-only access list, whatever the
/// folder grants. `icacls` lists it; the names are those of an English
/// Windows, as on CI.
#[cfg(windows)]
#[test]
fn a_checkpoint_file_is_private_to_the_user() -> io::Result<()> {
    let root = folder("private-file")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    written(store.checkpoint(DocumentId(1), 1, text("/a.txt", "secret")))?;
    let (_, _, file) = super::checkpoints_in(&store.session)?.remove(0);
    let output = std::process::Command::new("icacls").arg(&file).output()?;
    let listing = String::from_utf8_lossy(&output.stdout).replace(&root.display().to_string(), "");
    assert!(listing.contains("OWNER RIGHTS:(F)"), "{listing}");
    for broad in ["Users", "Everyone", "Authenticated Users"] {
        assert!(!listing.contains(broad), "{listing}");
    }
    fs::remove_dir_all(root)
}

/// Names the store never writes, though they look like its own.
const FOREIGN: [&str; 8] = [
    "notes.checkpoint",
    "1-18446744073709551616.checkpoint",
    ".pleat-1-18446744073709551616.pleat-save",
    "01-1.checkpoint",
    "+1-2.checkpoint",
    ".pleat-x.pleat-save",
    ".pleat-01-02.pleat-save",
    ".pleat-1-+2.pleat-save",
];

#[test]
fn only_the_names_the_store_writes_are_removed() -> io::Result<()> {
    let root = folder("names")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    let session = crashed.session.clone();
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "x")))?;
    for name in FOREIGN {
        fs::write(session.join(name), "not ours")?;
    }
    crash(crashed);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    let found = orphans(&next)?;
    assert_eq!(found.len(), 1);
    next.discard(&found[0])?;
    for name in FOREIGN {
        assert_eq!(fs::read(session.join(name))?, b"not ours", "{name}");
    }
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_pipe_named_like_a_checkpoint_does_not_hang_the_launch() -> io::Result<()> {
    let root = folder("fifo")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    let session = crashed.session.clone();
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "x")))?;
    let status = std::process::Command::new("mkfifo")
        .arg(session.join("1-2.checkpoint"))
        .status()?;
    assert!(status.success());
    crash(crashed);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    // The pipe is not a checkpoint: the real one is offered and read.
    assert_eq!(offered(&next)?, vec!["x".to_owned()]);
    fs::remove_dir_all(root)
}

#[test]
fn a_private_save_refuses_a_file_that_exists() -> io::Result<()> {
    let root = folder("private-exists")?;
    let file = root.join("1-1.checkpoint");
    fs::write(&file, "someone else's")?;
    let error = crate::save_private(&file, b"secret");
    assert_eq!(
        error.map_err(|error| error.kind()),
        Err(io::ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(&file)?, b"someone else's");
    fs::remove_dir_all(root)
}

#[test]
fn older_revisions_of_a_running_session_make_room_its_latest_stays() -> io::Result<()> {
    let root = folder("live-evict")?;
    let cap = 300;
    let mut running = Store::open(&root, cap)?;
    written(running.checkpoint(DocumentId(1), 1, sized("live-old", 100)))?;
    std::thread::sleep(Duration::from_millis(20));
    written(running.checkpoint(DocumentId(1), 2, sized("live-new", 100)))?;
    let mut store = Store::open(&root, cap)?;
    written(store.checkpoint(DocumentId(1), 1, sized("mine", 100)))?;
    written(store.checkpoint(DocumentId(2), 1, sized("other", 100)))?;
    assert_eq!(names(stored(&root)?), ["live-new", "mine", "other"]);
    // Only latest checkpoints are left: the next one is skipped.
    assert_eq!(
        store.checkpoint(DocumentId(3), 1, sized("more", 100))?,
        Outcome::Skipped(vec![DocumentId(3)])
    );
    drop(running);
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_closed_marker_is_not_followed() -> io::Result<()> {
    let root = folder("closed-link")?;
    let document = root.join("document.txt");
    fs::write(&document, "precious")?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    written(store.checkpoint(DocumentId(1), 1, text("/a.txt", "x")))?;
    std::os::unix::fs::symlink(&document, store.session.join("closed"))?;
    assert!(store.close().is_err());
    assert_eq!(fs::read(&document)?, b"precious");
    fs::remove_dir_all(root)
}

#[test]
fn a_relative_path_in_a_checkpoint_is_recovered_as_untitled() -> io::Result<()> {
    let checkpoint = Checkpoint {
        path: Some(PathBuf::from("notes.txt")),
        format: FileFormat::default(),
        text: "x".to_owned(),
    };
    let decoded = decode(encode(checkpoint))?;
    assert_eq!(decoded.path, None);
    assert_eq!(decoded.text, "x");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_closed_marker_does_not_hide_a_crash() -> io::Result<()> {
    let root = folder("closed-link-crash")?;
    let document = root.join("document.txt");
    fs::write(&document, "anything")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    let session = crashed.session.clone();
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "edits")))?;
    std::os::unix::fs::symlink(&document, session.join("closed"))?;
    crash(crashed);
    let next = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(offered(&next)?, vec!["edits".to_owned()]);
    fs::remove_dir_all(root)
}

#[test]
fn each_number_in_a_name_fits_its_writers_type() {
    assert!(super::is_session_name(Path::new("4294967295-1")));
    assert!(!super::is_session_name(Path::new("4294967296-1")));
    assert!(!super::is_session_name(Path::new("01-1")));
    let suffix = crate::save::TEMPORARY_SUFFIX;
    assert!(super::temporary_name(&format!(
        ".pleat-1-18446744073709551615{suffix}"
    )));
    assert!(!super::temporary_name(&format!(
        ".pleat-1-18446744073709551616{suffix}"
    )));
    assert!(!super::temporary_name(&format!(
        ".pleat-4294967296-1{suffix}"
    )));
}

#[cfg(unix)]
#[test]
fn a_lock_file_that_is_a_link_makes_no_session() -> io::Result<()> {
    let root = folder("lock-link")?;
    let target = root.join("target-file");
    fs::write(&target, "anything")?;
    let session = root.join("12-34");
    fs::create_dir(&session)?;
    std::os::unix::fs::symlink(&target, root.join("12-34.lock"))?;
    let leftover = session.join(".pleat-1-2.pleat-save");
    fs::write(&leftover, "not ours")?;
    let store = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(store.orphans()?.len(), 0);
    assert_eq!(fs::read(&leftover)?, b"not ours");
    drop(store);
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_session_swapped_for_a_link_is_not_emptied() -> io::Result<()> {
    let root = folder("session-swap")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    let session = crashed.session.clone();
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "edits")))?;
    crash(crashed);
    let store = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(offered(&store)?, vec!["edits".to_owned()]);
    let orphan = store.orphans()?.remove(0);
    let elsewhere = folder("session-swap-elsewhere")?;
    let victim = elsewhere.join(super::file_name(1, 1));
    fs::write(&victim, "someone else's")?;
    fs::rename(&session, root.join("moved"))?;
    std::os::unix::fs::symlink(&elsewhere, &session)?;
    assert!(store.discard(&orphan).is_err());
    assert_eq!(fs::read(&victim)?, b"someone else's");
    drop(store);
    fs::remove_dir_all(elsewhere)?;
    fs::remove_dir_all(root)
}

#[cfg(unix)]
#[test]
fn a_store_behind_a_link_is_refused() -> io::Result<()> {
    let place = folder("store-link")?;
    let real = place.join("real");
    fs::create_dir(&real)?;
    let data = place.join("data");
    std::os::unix::fs::symlink(&real, &data)?;
    assert!(Store::open(&data.join("recovery"), super::DEFAULT_CAP).is_err());
    assert!(Store::open(&data, super::DEFAULT_CAP).is_err());
    fs::remove_dir_all(place)
}

#[cfg(unix)]
#[test]
fn nothing_is_created_through_a_linked_parent() -> io::Result<()> {
    let place = folder("parent-link")?;
    let outside = folder("parent-link-outside")?;
    let data = place.join("data");
    std::os::unix::fs::symlink(&outside, &data)?;
    assert!(Store::open(&data.join("recovery"), super::DEFAULT_CAP).is_err());
    assert_eq!(fs::read_dir(&outside)?.count(), 0);
    fs::remove_dir_all(place)?;
    fs::remove_dir_all(outside)
}

#[cfg(unix)]
#[test]
fn a_linked_store_lock_creates_nothing_elsewhere() -> io::Result<()> {
    let root = folder("store-lock-link")?;
    let outside = folder("store-lock-outside")?;
    let target = outside.join("created");
    std::os::unix::fs::symlink(&target, root.join(super::STORE_LOCK))?;
    let mut store = Store::open(&root, super::DEFAULT_CAP)?;
    assert!(
        store
            .checkpoint(DocumentId(1), 1, text("/a.txt", "edits"))
            .is_err()
    );
    assert!(!target.exists());
    drop(store);
    fs::remove_dir_all(root)?;
    fs::remove_dir_all(outside)
}

#[test]
fn a_session_another_launch_discarded_is_discarded() -> io::Result<()> {
    let root = folder("discard-twice")?;
    let mut crashed = Store::open(&root, super::DEFAULT_CAP)?;
    written(crashed.checkpoint(DocumentId(1), 1, text("/a.txt", "edits")))?;
    crash(crashed);
    let first = Store::open(&root, super::DEFAULT_CAP)?;
    let second = Store::open(&root, super::DEFAULT_CAP)?;
    assert_eq!(offered(&first)?, vec!["edits".to_owned()]);
    let orphan = first.orphans()?.remove(0);
    let same = second.orphans()?.remove(0);
    first.discard(&orphan)?;
    second.discard(&same)?;
    assert_eq!(
        same.read().map_err(|error| error.kind()).err(),
        Some(io::ErrorKind::NotFound)
    );
    drop((first, second));
    fs::remove_dir_all(root)
}

#[test]
fn a_session_that_cannot_start_leaves_no_lock_file() -> io::Result<()> {
    let root = folder("start-fails")?;
    // A file where the session's folder goes: creating the folder fails.
    fs::write(root.join("7-8"), "in the way")?;
    assert!(super::start_session(&root, "7-8").is_err());
    assert!(!root.join("7-8.lock").exists());
    assert_eq!(fs::read(root.join("7-8"))?, b"in the way");
    fs::remove_dir_all(root)
}

#[test]
fn a_folder_that_was_there_survives_a_failed_start() -> io::Result<()> {
    let root = folder("start-folder-there")?;
    fs::create_dir(root.join("7-9"))?;
    assert!(super::start_session(&root, "7-9").is_err());
    assert!(!root.join("7-9.lock").exists());
    assert!(root.join("7-9").is_dir());
    fs::remove_dir_all(root)
}

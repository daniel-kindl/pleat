use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::{Crash, Entry, Field, Level, Limits, Log, WATCHED};

const DAY: Duration = Duration::from_hours(24);
const LIMITS: Limits = Limits {
    age: DAY,
    size: 1_000,
};

/// A file has room for several entries, and none is too old, whatever the
/// clock says.
const WIDE: Limits = Limits {
    age: Duration::from_hours(24 * 36_500),
    size: 10_000,
};

/// A folder that does not exist yet, and is gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("pleat-logs-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(name).join("logs"))
    }

    fn log(&self, limits: Limits) -> Log {
        Log::new(self.0.clone(), 7, limits)
    }

    /// The names of the files, in order.
    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap_or_else(|error| panic!("{error}"));
        let mut names: Vec<_> = entries
            .map(|entry| entry.map(|entry| entry.file_name().display().to_string()))
            .collect::<Result<_, _>>()
            .unwrap_or_else(|error| panic!("{error}"));
        names.sort();
        names
    }

    /// The entries of all files.
    fn entries(&self) -> Vec<Value> {
        let mut entries = Vec::new();
        for name in self.names() {
            let text = std::fs::read_to_string(self.0.join(name));
            let text = text.unwrap_or_else(|error| panic!("{error}"));
            assert!(text.ends_with('\n'));
            entries.extend(text.lines().map(|line| {
                serde_json::from_str::<Value>(line).unwrap_or_else(|error| panic!("{error}"))
            }));
        }
        entries
    }

    /// Makes a file of 100 bytes that was written this long before `now`.
    fn add(&self, name: &str, now: SystemTime, age: Duration) {
        let made = std::fs::create_dir_all(&self.0)
            .and_then(|()| std::fs::write(self.0.join(name), [b'x'; 100]))
            .and_then(|()| {
                let file = std::fs::File::options()
                    .write(true)
                    .open(self.0.join(name))?;
                file.set_modified(now - age)
            });
        made.unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(folder) = self.0.parent() {
            // It can be missing.
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn write(log: &Log, now: SystemTime, fields: &[(&'static str, Field<'_>)]) {
    log.write(&Entry::new(now, Level::Warning, "it failed", fields))
        .unwrap_or_else(|error| panic!("{error}"));
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_335_723 + seconds)
}

#[test]
fn an_entry_is_one_line_of_json() {
    let folder = Folder::new("entry");
    let log = folder.log(LIMITS);
    assert!(!folder.0.exists());
    let own = io::Error::other("the text of a document");
    let system = io::Error::from_raw_os_error(2);
    write(
        &log,
        at(0),
        &[
            ("file", Field::Path(Path::new("a \"b\"\n.txt"))),
            ("line", Field::Number(-3)),
            ("plugin", Field::Name("example.upper")),
            ("error", Field::Io(&own)),
            ("other", Field::Io(&system)),
        ],
    );
    assert_eq!(folder.names(), ["pleat-20261227T014203Z-7-1.jsonl"]);
    let expected = json!({
        "time": "2026-12-27T01:42:03.000Z",
        "process": 7,
        "level": "warning",
        "message": "it failed",
        "file": "a \"b\"\n.txt",
        "line": -3,
        "plugin": "example.upper",
        "error": "other error",
        "other": "entity not found (system error 2)",
    });
    assert_eq!(folder.entries(), [expected]);
}

#[test]
fn the_same_entry_is_written_once_a_minute() {
    let folder = Folder::new("repeat");
    let log = folder.log(WIDE);
    for second in [0, 1, 59, 60, 61, 120] {
        write(&log, at(second), &[("line", Field::Number(1))]);
    }
    write(&log, at(121), &[("line", Field::Number(2))]);
    let left_out: Vec<_> = folder
        .entries()
        .iter()
        .map(|entry| entry["left_out"].as_u64())
        .collect();
    assert_eq!(left_out, [None, Some(2), Some(1), None]);
}

#[test]
fn a_clock_that_was_set_back_holds_no_entry_up() {
    let folder = Folder::new("clock");
    let log = folder.log(LIMITS);
    write(&log, at(3_600), &[]);
    write(&log, at(0), &[]);
    assert_eq!(folder.entries().len(), 2);
}

#[test]
fn many_different_entries_are_all_written_and_not_all_remembered() {
    let folder = Folder::new("many");
    let log = folder.log(Limits {
        size: 1_000_000_000,
        ..LIMITS
    });
    let entry = |line: i64| {
        let time = at(0) + Duration::from_millis(line.unsigned_abs());
        write(&log, time, &[("line", Field::Number(line))]);
    };
    (0..300).for_each(entry);
    assert_eq!(folder.entries().len(), 300);
    assert_eq!(log.state().seen.len(), WATCHED);
    // The newest ones are.
    entry(299);
    entry(299 - 255);
    assert_eq!(folder.entries().len(), 300);
    entry(0);
    assert_eq!(folder.entries().len(), 301);
}

#[test]
fn a_file_is_full_at_a_tenth_and_all_files_stay_under_the_limit() {
    let folder = Folder::new("full");
    let limits = Limits {
        size: 5_000,
        ..LIMITS
    };
    let log = folder.log(limits);
    for line in 0..100 {
        write(&log, at(0), &[("line", Field::Number(line))]);
        let sizes = folder.names().into_iter().map(|name| {
            let metadata = std::fs::metadata(folder.0.join(name));
            metadata.map_or(0, |metadata| metadata.len())
        });
        let sizes: Vec<_> = sizes.collect();
        assert!(sizes.iter().all(|size| *size <= 500), "{sizes:?}");
        assert!(sizes.iter().sum::<u64>() <= 5_000, "{sizes:?}");
    }
    assert!(folder.names().len() > 5);
    // The newest entry is there.
    let lines = folder.entries();
    assert!(lines.iter().any(|entry| entry["line"] == 99));
    assert!(lines.iter().all(|entry| entry["line"] != 0));
}

#[test]
fn a_new_day_has_a_new_file() {
    let folder = Folder::new("day");
    let log = folder.log(WIDE);
    write(&log, at(0), &[]);
    write(&log, at(60), &[]);
    assert_eq!(folder.names().len(), 1);
    write(&log, at(86_400), &[]);
    assert_eq!(folder.names().len(), 2);
}

#[test]
fn old_files_go_and_other_files_stay() {
    let folder = Folder::new("old");
    let now = SystemTime::now();
    let (old, new) = (DAY * 2, DAY / 2);
    folder.add("pleat-20200101T000000Z-1-1.jsonl", now, old);
    folder.add("pleat-20200101T000000Z-2-1.jsonl", now, new);
    let others = [
        "notes.txt",
        "pleat-20200101T000000Z-1-1.jsonl.txt",
        "pleat-20200101T000000Z-1.jsonl",
        "pleat-20200101T000000Z-a-1.jsonl",
        "pleat-2020-1-1.jsonl",
        "pleat-99999999T999999Z-1-1.jsonl",
        "pleat-20200101T000000Z-1-0.jsonl",
    ];
    for name in others {
        folder.add(name, now, old);
    }
    let folder_like_a_log = folder.0.join("pleat-20200101T000000Z-3-1.jsonl");
    std::fs::create_dir(folder_like_a_log).unwrap_or_else(|error| panic!("{error}"));
    let log = folder.log(LIMITS);
    log.prune(now).unwrap_or_else(|error| panic!("{error}"));
    let mut expected = others.to_vec();
    expected.push("pleat-20200101T000000Z-2-1.jsonl");
    expected.push("pleat-20200101T000000Z-3-1.jsonl");
    expected.sort_unstable();
    assert_eq!(folder.names(), expected);
}

#[test]
fn of_too_many_files_the_oldest_go() {
    let folder = Folder::new("total");
    let now = SystemTime::now();
    // The names are in the opposite order.
    for hours in 1_u32..=12 {
        let name = format!("pleat-20200101T0000{hours:02}Z-1-1.jsonl");
        folder.add(&name, now, Duration::from_hours(hours.into()));
    }
    let log = folder.log(LIMITS);
    log.prune(now).unwrap_or_else(|error| panic!("{error}"));
    let expected: Vec<_> = (1..=10)
        .map(|hours| format!("pleat-20200101T0000{hours:02}Z-1-1.jsonl"))
        .collect();
    assert_eq!(folder.names(), expected);

    log.set_limits(Limits {
        size: 300,
        ..LIMITS
    });
    log.prune(now).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(folder.names(), expected[..3]);
}

#[test]
fn a_file_in_use_that_another_process_deleted_comes_back() {
    let folder = Folder::new("in-use");
    let log = folder.log(WIDE);
    write(&log, at(0), &[]);
    let names = folder.names();
    // Another process finds it too old.
    std::fs::remove_file(folder.0.join(&names[0])).unwrap_or_else(|error| panic!("{error}"));
    write(&log, at(60), &[]);
    assert_eq!(folder.names(), names);
}

#[test]
fn without_a_folder_there_is_nothing_to_delete() {
    let folder = Folder::new("none");
    let log = folder.log(LIMITS);
    log.prune(at(0)).unwrap_or_else(|error| panic!("{error}"));
    assert!(!folder.0.exists());
}

#[test]
fn a_crash_leaves_a_report_and_an_entry() {
    let folder = Folder::new("crash");
    let log = folder.log(WIDE);
    let now = SystemTime::now();
    let crash = Crash::constant("1.2.3");
    let path = log
        .crash(now, &crash, "a call")
        .unwrap_or_else(|error| panic!("{error}"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
    assert!(text.ends_with("\n\na call\n"), "{text}");
    let names = folder.names();
    assert_eq!(names.len(), 2);
    assert_eq!(path, folder.0.join(&names[0]));
    let entry = std::fs::read_to_string(folder.0.join(&names[1]));
    let entry = entry.unwrap_or_else(|error| panic!("{error}"));
    assert!(entry.contains(&format!(
        "\"level\":\"error\",\"message\":\"Pleat crashed\",\"report\":\"{}\"",
        names[0]
    )));

    // The thread that crashed had the log.
    let held = log.state();
    let next = now + Duration::from_secs(1);
    let path = log.crash(next, &crash, "a call");
    drop(held);
    assert!(path.is_ok_and(|path| path.exists()));
    assert_eq!(folder.names().len(), 3);
}

#[test]
fn an_old_report_goes_as_a_log_does() {
    let folder = Folder::new("old-crash");
    let now = SystemTime::now();
    let (old, new) = (
        "crash-20200101T000000Z-1-1.txt",
        "crash-20200102T000000Z-1-1.txt",
    );
    folder.add(old, now, DAY * 2);
    folder.add(new, now, DAY / 2);
    folder.add("crash-notes.txt", now, DAY * 2);
    let pruned = folder.log(LIMITS).prune(now);
    assert!(pruned.is_ok());
    assert_eq!(folder.names(), [new, "crash-notes.txt"]);
}

/// Two threads can panic in the same second, and a link leads elsewhere.
#[test]
fn a_report_takes_the_place_of_no_other_file() {
    let folder = Folder::new("two-crashes");
    let log = folder.log(WIDE);
    let now = SystemTime::now();
    let report = |calls| {
        let path = log.crash(now, &Crash::constant("1.2.3"), calls);
        path.unwrap_or_else(|error| panic!("{error}"))
    };
    let (first, second) = (report("first"), report("second"));
    assert_ne!(first, second);
    for (path, calls) in [(first, "first\n"), (second, "second\n")] {
        let text = std::fs::read_to_string(path);
        assert!(text.is_ok_and(|text| text.ends_with(calls)));
    }
}

/// The report is there, whatever happens to the log.
#[test]
fn a_report_needs_no_entry() {
    let folder = Folder::new("crash-without-log");
    let log = folder.log(WIDE);
    let now = SystemTime::now();
    let name = format!("pleat-{}-7-1.jsonl", super::time::stamp(now));
    // A folder has the name of the log.
    let made = std::fs::create_dir_all(folder.0.join(name));
    assert!(made.is_ok());
    let path = log.crash(now, &Crash::constant("1.2.3"), "a call");
    assert!(path.is_ok_and(|path| path.is_file()));
}

/// The limits hold for the file in use too.
#[test]
fn a_file_in_use_that_is_too_old_or_too_large_goes() {
    let folder = Folder::new("own");
    let log = folder.log(LIMITS);
    let prune = |now| log.prune(now).unwrap_or_else(|error| panic!("{error}"));
    let now = SystemTime::now();
    write(&log, now, &[]);
    prune(now);
    assert_eq!(folder.names().len(), 1);
    prune(now + DAY * 2);
    assert_eq!(folder.names(), [""; 0]);

    write(&log, now, &[("line", Field::Number(1))]);
    let names = folder.names();
    assert_eq!(names.len(), 1);
    log.set_limits(Limits { size: 20, ..LIMITS });
    prune(now);
    assert_eq!(folder.names(), [""; 0]);
    log.set_limits(LIMITS);
    write(&log, now, &[("line", Field::Number(2))]);
    assert_ne!(folder.names(), names);
    assert_eq!(folder.entries().len(), 1);
}

#[test]
fn several_processes_stay_under_the_limit_together() {
    let folder = Folder::new("processes");
    let limits = Limits {
        size: 2_000,
        ..WIDE
    };
    let logs = [7, 8, 9].map(|process| Log::new(folder.0.clone(), process, limits));
    for line in 0..60 {
        for log in &logs {
            write(log, at(0), &[("line", Field::Number(line))]);
            let sizes = folder.names().into_iter().map(|name| {
                let metadata = std::fs::metadata(folder.0.join(name));
                metadata.map_or(0, |metadata| metadata.len())
            });
            assert!(sizes.sum::<u64>() <= 2_000);
        }
    }
    assert!(folder.names().len() > 5);
}

/// An entry that did not get into the file holds no other one up.
#[test]
fn a_folder_that_can_be_written_again_gets_the_entries() {
    let folder = Folder::new("obstacle");
    let above = folder.0.parent().unwrap_or(&folder.0).to_path_buf();
    std::fs::write(&above, "a file").unwrap_or_else(|error| panic!("{error}"));
    let log = folder.log(WIDE);
    let entry = Entry::new(at(0), Level::Error, "it failed", &[]);
    assert!(log.write(&entry).is_err());
    std::fs::remove_file(&above).unwrap_or_else(|error| panic!("{error}"));
    write(&log, at(1), &[]);
    let entry = Entry::new(at(1), Level::Error, "it failed", &[]);
    assert!(log.write(&entry).is_ok());
    let levels: Vec<_> = folder
        .entries()
        .iter()
        .map(|entry| entry["level"].clone())
        .collect();
    assert_eq!(levels, ["warning", "error"]);
}

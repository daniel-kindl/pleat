use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::{
    COUNT_ENV, DURATION_ENV, EVENTS_ENV, EventWriter, FIXTURE_ENV, HEADER, MODE_ENV, Mode, Request,
    format_event,
};

fn temp_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pleat-instrument-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{error}"));
    dir.join(name)
}

fn lines(path: &PathBuf) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{error}"))
        .lines()
        .map(str::to_owned)
        .collect()
}

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn writer_starts_with_the_header_and_flushes_every_event() {
    let path = temp_file("flush.events");
    let origin = Instant::now();
    let mut writer = ok(EventWriter::create(&path, origin));
    assert_eq!(lines(&path), [HEADER]);
    ok(writer.frame(origin + Duration::from_nanos(6_944_444)));
    // Read while the writer is still open: the line is already on disk.
    assert_eq!(lines(&path), [HEADER, "frame present_ns=6944444"]);
    ok(writer.done());
    assert_eq!(lines(&path)[2], "done");
}

#[test]
fn writer_measures_on_the_monotonic_clock() {
    let path = temp_file("clock.events");
    let origin = Instant::now();
    let mut writer = ok(EventWriter::create(&path, origin));
    let input = origin + Duration::from_millis(10);
    ok(writer.keystroke(input, input + Duration::from_micros(2_500)));
    let start = origin + Duration::from_secs(1);
    ok(writer.open(
        start,
        start + Duration::from_millis(150),
        start + Duration::from_millis(400),
    ));
    assert_eq!(
        lines(&path)[1..],
        [
            "keystroke latency_ns=2500000",
            "open viewport_ns=150000000 full_ns=400000000",
        ]
    );
}

#[test]
fn ready_carries_the_wall_clock() {
    let path = temp_file("ready.events");
    let before = crate::wall_ns();
    let mut writer = ok(EventWriter::create(&path, Instant::now()));
    ok(writer.ready());
    let after = crate::wall_ns();
    let line = &lines(&path)[1];
    let wall: u64 = ok(line
        .strip_prefix("ready wall_ns=")
        .unwrap_or_else(|| panic!("{line}"))
        .parse());
    assert!(before <= wall && wall <= after, "{before} {wall} {after}");
}

#[test]
fn times_out_of_order_are_rejected_and_not_written() {
    let path = temp_file("order.events");
    let origin = Instant::now();
    let mut writer = ok(EventWriter::create(&path, origin + Duration::from_secs(1)));
    assert!(
        writer
            .keystroke(origin + Duration::from_secs(2), origin)
            .is_err()
    );
    assert!(writer.frame(origin).is_err());
    assert!(
        writer
            .open(
                origin + Duration::from_secs(1),
                origin,
                origin + Duration::from_secs(2)
            )
            .is_err()
    );
    assert!(
        writer
            .open(
                origin + Duration::from_secs(1),
                origin + Duration::from_secs(2),
                origin
            )
            .is_err()
    );
    assert_eq!(lines(&path), [HEADER]);
}

#[test]
fn format_writes_kind_and_fields() {
    assert_eq!(format_event("done", &[]), "done\n");
    assert_eq!(
        format_event("open", &[("viewport_ns", 1), ("full_ns", 2)]),
        "open viewport_ns=1 full_ns=2\n"
    );
}

#[test]
fn modes_round_trip() {
    for mode in [Mode::Idle, Mode::Keystrokes, Mode::Scroll, Mode::Open] {
        assert_eq!(Mode::parse(mode.as_str()), Some(mode));
    }
    assert_eq!(Mode::parse("Idle"), None);
}

fn request(pairs: &[(&str, &str)]) -> Result<Option<Request>, String> {
    let env: BTreeMap<&str, &str> = pairs.iter().copied().collect();
    Request::from_vars(|name| env.get(name).map(|value| (*value).to_owned()))
}

#[test]
fn request_is_absent_without_an_event_file() {
    assert_eq!(request(&[(MODE_ENV, "idle")]), Ok(None));
}

#[test]
fn request_reads_the_launcher_variables() {
    let full = ok(request(&[
        (EVENTS_ENV, "/tmp/e"),
        (MODE_ENV, "scroll"),
        (FIXTURE_ENV, "/tmp/f.txt"),
        (COUNT_ENV, "1000"),
        (DURATION_ENV, "30000"),
    ]))
    .unwrap_or_else(|| panic!("no request"));
    assert_eq!(full.events, PathBuf::from("/tmp/e"));
    assert_eq!(full.mode, Mode::Scroll);
    assert_eq!(full.fixture, Some(PathBuf::from("/tmp/f.txt")));
    assert_eq!(full.count, Some(1000));
    assert_eq!(full.duration, Some(Duration::from_secs(30)));
    let idle = ok(request(&[(EVENTS_ENV, "/tmp/e")])).unwrap_or_else(|| panic!("no request"));
    assert_eq!(idle.mode, Mode::Idle);
    assert_eq!(
        (idle.fixture, idle.count, idle.duration),
        (None, None, None)
    );
}

#[test]
fn request_rejects_bad_values() {
    assert!(request(&[(EVENTS_ENV, "/tmp/e"), (MODE_ENV, "typing")]).is_err());
    assert!(request(&[(EVENTS_ENV, "/tmp/e"), (COUNT_ENV, "-1")]).is_err());
    assert!(request(&[(EVENTS_ENV, "/tmp/e"), (DURATION_ENV, "1.5")]).is_err());
    assert!(request(&[(EVENTS_ENV, "")]).is_err());
}

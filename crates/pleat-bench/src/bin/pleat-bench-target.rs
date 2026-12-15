//! Test program for the benchmark harness. It writes deterministic
//! `pleat-bench-events v1` events for the requested mode and stays alive
//! until killed or until `PLEAT_BENCH_TARGET_ALIVE_MS` (default 600,000)
//! has passed.
//!
//! `PLEAT_BENCH_TARGET_FAULT` injects a failure: `no-ready` (never ready),
//! `exit-early` (exits soon after ready), `hang` (never done), `short` (one
//! event fewer than requested), `truncated` (scrolls for a tenth of the time),
//! `exit-after-done` (exits right after done), `bad-clock` (a ready time before
//! the launch) or `spawn-child` (starts an idle copy of itself and appends its
//! PID to the file named by `PLEAT_BENCH_TARGET_CHILD_PIDS`). Several faults
//! are comma-separated, such as `exit-early,spawn-child`.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pleat_bench::events::{
    COUNT_ENV, DURATION_ENV, EVENTS_ENV, FIXTURE_ENV, HEADER, MODE_ENV, Mode, format_event,
};

/// Keystroke latency: 2.0 ms plus 0.1 ms times (index mod 10).
const BASE_LATENCY_NS: u64 = 2_000_000;
/// Frame interval of a 144 Hz display.
const FRAME_NS: u64 = 6_944_444;
const OPEN_VIEWPORT_NS: u64 = 150_000_000;
const OPEN_FULL_NS: u64 = 400_000_000;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn env_number(name: &str, default: u64) -> Result<u64, String> {
    env(name).map_or(Ok(default), |value| {
        value
            .parse()
            .map_err(|_| format!("{name}={value:?} is not a number"))
    })
}

struct Events(File);

impl Events {
    fn write(&mut self, kind: &str, fields: &[(&str, u64)]) -> io::Result<()> {
        self.0.write_all(format_event(kind, fields).as_bytes())?;
        self.0.flush()
    }
}

fn wall_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
}

fn run() -> Result<(), String> {
    let start = Instant::now();
    let path = env(EVENTS_ENV).ok_or(format!("{EVENTS_ENV} is not set"))?;
    let mode_name = env(MODE_ENV).unwrap_or_else(|| "idle".to_owned());
    let mode = Mode::parse(&mode_name).ok_or(format!("unknown mode {mode_name:?}"))?;
    let faults = env("PLEAT_BENCH_TARGET_FAULT").unwrap_or_default();
    // Several faults are comma-separated; the first one picks the behavior.
    let fault = faults.split(',').next().unwrap_or_default().to_owned();
    let alive = Duration::from_millis(env_number("PLEAT_BENCH_TARGET_ALIVE_MS", 600_000)?);
    if mode != Mode::Idle {
        let fixture = env(FIXTURE_ENV).ok_or(format!("{FIXTURE_ENV} is not set"))?;
        if !Path::new(&fixture).is_file() {
            return Err(format!("fixture {fixture} does not exist"));
        }
    }

    if faults.split(',').any(|name| name == "spawn-child") {
        spawn_child(&path)?;
    }
    let io_error = |error: io::Error| format!("{path}: {error}");
    let mut events = Events(File::create(&path).map_err(io_error)?);
    events
        .0
        .write_all(format!("{HEADER}\n").as_bytes())
        .map_err(io_error)?;
    if fault != "no-ready" {
        let ready = if fault == "bad-clock" { 1 } else { wall_ns() };
        events
            .write("ready", &[("wall_ns", ready)])
            .map_err(io_error)?;
    }
    if fault == "exit-early" {
        thread::sleep(Duration::from_millis(200));
        return Ok(());
    }

    let short = u64::from(fault == "short");
    match mode {
        _ if fault == "hang" || fault == "no-ready" => {}
        Mode::Idle => {}
        Mode::Keystrokes => {
            let count = env_number(COUNT_ENV, 1000)?.saturating_sub(short);
            for index in 0..count {
                let latency = BASE_LATENCY_NS + (index % 10) * 100_000;
                events
                    .write("keystroke", &[("latency_ns", latency)])
                    .map_err(io_error)?;
            }
            events.write("done", &[]).map_err(io_error)?;
        }
        Mode::Scroll => {
            let duration_ms = env_number(DURATION_ENV, 30_000)?;
            let mut frames = (duration_ms * 1_000_000 / FRAME_NS)
                .max(2)
                .saturating_sub(short);
            if fault == "truncated" {
                frames = (frames / 10).max(2);
            }
            for index in 0..frames {
                events
                    .write("frame", &[("present_ns", index * FRAME_NS)])
                    .map_err(io_error)?;
            }
            thread::sleep(Duration::from_millis(duration_ms));
            events.write("done", &[]).map_err(io_error)?;
        }
        Mode::Open => {
            if short == 0 {
                events
                    .write(
                        "open",
                        &[("viewport_ns", OPEN_VIEWPORT_NS), ("full_ns", OPEN_FULL_NS)],
                    )
                    .map_err(io_error)?;
            }
            events.write("done", &[]).map_err(io_error)?;
        }
    }
    if fault == "exit-after-done" {
        return Ok(());
    }
    while start.elapsed() < alive {
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Starts an idle copy of this program with its own event file and records
/// its PID, so a test can check that the launcher kills the whole tree.
fn spawn_child(events: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let child = std::process::Command::new(exe)
        .env(EVENTS_ENV, format!("{events}.child"))
        .env(MODE_ENV, "idle")
        .env_remove("PLEAT_BENCH_TARGET_FAULT")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("spawn child: {error}"))?;
    if let Some(list) = env("PLEAT_BENCH_TARGET_CHILD_PIDS") {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&list)
            .map_err(|error| format!("{list}: {error}"))?;
        writeln!(file, "{}", child.id()).map_err(|error| format!("{list}: {error}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing useful remains to do if stderr is closed.
            let _ = writeln!(io::stderr(), "pleat-bench-target: {message}");
            ExitCode::from(2)
        }
    }
}

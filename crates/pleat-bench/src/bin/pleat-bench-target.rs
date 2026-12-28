//! Test program for the benchmark harness. It writes deterministic
//! `pleat-bench-events v1` events for the requested mode and stays alive
//! until killed or until `PLEAT_BENCH_TARGET_ALIVE_MS` (default 600,000)
//! has passed.
//!
//! `PLEAT_BENCH_TARGET_FAULT` injects a failure: `no-ready` (never ready),
//! `exit-early` (exits soon after ready), `hang` (never done), `short` (one
//! event fewer than requested), `truncated` (scrolls for a tenth of the time),
//! `exit-after-done` (exits right after done), `bad-clock` (a ready time before
//! the launch), `log-problem` (logs a warning), `own-settings` (exits at once if
//! a variable names other settings or plugins) or `spawn-child` (starts an idle
//! copy of itself and appends its PID to the file named by
//! `PLEAT_BENCH_TARGET_CHILD_PIDS`). Several faults are comma-separated, such as `exit-early,spawn-child`.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use pleat_bench::events::{EVENTS_ENV, FIXTURE_ENV, MODE_ENV, Mode};
use pleat_instrument::{EventWriter, Request};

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

fn run() -> Result<(), String> {
    let start = Instant::now();
    let request = Request::from_env()?.ok_or(format!("{EVENTS_ENV} is not set"))?;
    let path = request.events.display().to_string();
    let mode = request.mode;
    let faults = env("PLEAT_BENCH_TARGET_FAULT").unwrap_or_default();
    let fault = |name: &str| faults.split(',').any(|item| item == name);
    let alive = Duration::from_millis(env_number("PLEAT_BENCH_TARGET_ALIVE_MS", 600_000)?);
    if mode != Mode::Idle {
        let fixture = request
            .fixture
            .as_ref()
            .ok_or(format!("{FIXTURE_ENV} is not set"))?;
        if !fixture.is_file() {
            return Err(format!("fixture {} does not exist", fixture.display()));
        }
    }

    let is_set = |name: &&str| std::env::var_os(name).is_some();
    let own = ["PLEAT_CONFIG_FILE", "PLEAT_PLUGIN_FOLDER"];
    if fault("own-settings") && own.iter().any(is_set) {
        return Ok(());
    }
    if fault("spawn-child") {
        spawn_child(&path)?;
    }
    let io_error = |error: io::Error| format!("{path}: {error}");
    if fault("log-problem") {
        let logs = PathBuf::from(env("PLEAT_LOG_DIR").ok_or("PLEAT_LOG_DIR is not set")?);
        std::fs::create_dir_all(&logs).map_err(io_error)?;
        std::fs::write(logs.join("a.jsonl"), "{\"level\":\"warning\"}\n").map_err(io_error)?;
    }
    let mut events = EventWriter::create(&request.events, start).map_err(io_error)?;
    if !fault("no-ready") {
        if fault("bad-clock") {
            events
                .write_event("ready", &[("wall_ns", 1)])
                .map_err(io_error)?;
        } else {
            events.ready().map_err(io_error)?;
        }
    }
    if fault("exit-early") {
        thread::sleep(Duration::from_millis(200));
        return Ok(());
    }

    let short = u64::from(fault("short"));
    match mode {
        _ if fault("hang") || fault("no-ready") => {}
        Mode::Idle => {}
        Mode::Keystrokes | Mode::Render => {
            let count = request.count()?.unwrap_or(1000).saturating_sub(short);
            for index in 0..count {
                let latency = BASE_LATENCY_NS + (index % 10) * 100_000;
                events
                    .write_event("keystroke", &[("latency_ns", latency)])
                    .map_err(io_error)?;
            }
            events.done().map_err(io_error)?;
        }
        Mode::Scroll => {
            let duration_ms = request.duration()?.map_or(30_000, |duration| {
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
            });
            let mut frames = (duration_ms * 1_000_000 / FRAME_NS)
                .max(2)
                .saturating_sub(short);
            if fault("truncated") {
                frames = (frames / 10).max(2);
            }
            for index in 0..frames {
                events
                    .write_event("frame", &[("present_ns", index * FRAME_NS)])
                    .map_err(io_error)?;
            }
            thread::sleep(Duration::from_millis(duration_ms));
            events.done().map_err(io_error)?;
        }
        Mode::Open => {
            if short == 0 {
                events
                    .write_event(
                        "open",
                        &[("viewport_ns", OPEN_VIEWPORT_NS), ("full_ns", OPEN_FULL_NS)],
                    )
                    .map_err(io_error)?;
            }
            events.done().map_err(io_error)?;
        }
    }
    if fault("exit-after-done") {
        return Ok(());
    }
    // One sleep, no polling. Windows charges process time in ticks of about
    // 15.6 ms; with a wakeup every 100 ms, the quick protocol's short idle
    // window sometimes caught one tick (about 0.62 %, over the 0.5 % limit).
    if let Some(rest) = alive.checked_sub(start.elapsed()) {
        thread::sleep(rest);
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

//! Benchmark instrumentation of Pleat: writes the event file that the
//! benchmark harness `pleat-bench` reads (plan increment 4d, spec §5).
//!
//! # Event file, format `pleat-bench-events v1`
//!
//! The measured program appends one event per line to the file named by
//! [`EVENTS_ENV`] and flushes after each line. The first line is the header
//! [`HEADER`]. Each event line is a kind, then `key=value` fields separated by
//! single spaces; every value is an unsigned decimal integer. A line without
//! its final LF is incomplete and not read yet.
//!
//! Kinds and fields (all times in nanoseconds):
//!
//! - `ready wall_ns=<t>`: the first presented frame that accepts input.
//!   `t` is the wall clock (`SystemTime` since the Unix epoch), the only clock
//!   that the launcher and the program share.
//! - `keystroke latency_ns=<d>`: input-event timestamp to presentation of the
//!   frame showing the character, measured in the program, when the program
//!   types the keys itself ([`Input::Program`]).
//! - `keystroke present_mono_ns=<t>`: presentation of the frame showing a
//!   character that the launcher typed through the OS ([`Input::Os`]); `t` is
//!   on the shared monotonic clock ([`mono_now_ns`]), and the launcher takes
//!   the input time on the same clock right before it injects the key.
//! - `armed`: with [`Input::Os`], the window has the keyboard focus and
//!   waits for the first key; the launcher types only after it.
//! - `frame present_ns=<t>`: presentation time of one frame, on the program's
//!   monotonic clock.
//! - `open viewport_ns=<d> full_ns=<d>`: open command to the first presented,
//!   editable viewport, and to the end of the full load.
//! - `done`: the requested benchmark mode is complete.
//!
//! The launcher selects the mode with [`MODE_ENV`] and passes the fixture,
//! count and duration with [`FIXTURE_ENV`], [`COUNT_ENV`] and
//! [`DURATION_ENV`], and who types the keystrokes with [`INPUT_ENV`];
//! [`Request`] reads them.
//!
//! # Clock
//!
//! [`EventWriter`] takes every program time as an [`Instant`], the monotonic
//! high-resolution clock of the standard library: `QueryPerformanceCounter` on
//! Windows, `CLOCK_MONOTONIC` on Linux. A time from another clock, such as a
//! presentation timestamp from the compositor or DXGI, must be converted to an
//! `Instant` where it is read. Times that the launcher and the program
//! compare use [`mono_now_ns`], the same clock read directly, which both
//! processes share.

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Environment variable with the path of the event file.
pub const EVENTS_ENV: &str = "PLEAT_BENCH_EVENTS";
/// Environment variable with the benchmark mode, see [`Mode`].
pub const MODE_ENV: &str = "PLEAT_BENCH_MODE";
/// Environment variable with the fixture path for `keystrokes`, `scroll` and `open`.
pub const FIXTURE_ENV: &str = "PLEAT_BENCH_FIXTURE";
/// Environment variable with the keystroke count for `keystrokes`.
pub const COUNT_ENV: &str = "PLEAT_BENCH_COUNT";
/// Environment variable with the duration in milliseconds for `scroll`.
pub const DURATION_ENV: &str = "PLEAT_BENCH_DURATION_MS";
/// Environment variable with who types the keystrokes, see [`Input`].
pub const INPUT_ENV: &str = "PLEAT_BENCH_INPUT";
/// First line of every event file.
pub const HEADER: &str = "pleat-bench-events v1";

/// What the measured program does after `ready`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Stay idle until killed.
    Idle,
    /// Type `COUNT` characters into the fixture, one `keystroke` event each.
    Keystrokes,
    /// The same, while a renderer that takes 500 ms begins again with each
    /// character (AC-036).
    Render,
    /// Scroll through the fixture for `DURATION_MS`, one `frame` event each.
    Scroll,
    /// Open the fixture and report one `open` event.
    Open,
}

impl Mode {
    /// Value of [`MODE_ENV`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Keystrokes => "keystrokes",
            Self::Render => "render",
            Self::Scroll => "scroll",
            Self::Open => "open",
        }
    }

    /// Parses a value of [`MODE_ENV`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let modes = [Self::Idle, Self::Keystrokes, Self::Render];
        modes
            .into_iter()
            .chain([Self::Scroll, Self::Open])
            .find(|mode| mode.as_str() == text)
    }
}

/// Who types the keystrokes of `keystrokes` mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Input {
    /// The program dispatches each key to its own window. Misses the OS and
    /// compositor input path, so it is never gate evidence.
    #[default]
    Program,
    /// The launcher injects each key through the OS (uinput on Linux,
    /// `SendInput` on Windows) after the previous one is presented.
    Os,
}

impl Input {
    /// Value of [`INPUT_ENV`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Os => "os",
        }
    }

    /// Parses a value of [`INPUT_ENV`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Program, Self::Os]
            .into_iter()
            .find(|input| input.as_str() == text)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Formats one event line, LF included.
#[must_use]
pub fn format_event(kind: &str, fields: &[(&str, u64)]) -> String {
    let mut line = String::from(kind);
    for (name, value) in fields {
        line.push(' ');
        line.push_str(name);
        line.push('=');
        line.push_str(&value.to_string());
    }
    line.push('\n');
    line
}

/// The monotonic clock that the launcher and the program share, in
/// nanoseconds from an unspecified start: `CLOCK_MONOTONIC` on Linux, which
/// [`Instant`] also reads, and `QueryPerformanceCounter` on Windows. `None`
/// where the clock cannot be read.
#[must_use]
pub fn mono_now_ns() -> Option<u64> {
    pleat_os::mono_now_ns()
}

/// `at` on the clock of [`mono_now_ns`]: taken back from now by the time
/// since `at`.
#[must_use]
pub fn mono_ns(at: Instant) -> Option<u64> {
    let now = Instant::now();
    let mono = mono_now_ns()?;
    Some(mono.saturating_sub(nanos(now.saturating_duration_since(at))))
}

/// The wall clock in nanoseconds since the Unix epoch; 0 before the epoch.
#[must_use]
pub fn wall_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, nanos)
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

/// What the launcher asks the program to do, from its environment variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The event file.
    pub events: PathBuf,
    /// The mode; [`Mode::Idle`] when unset.
    pub mode: Mode,
    /// Who types the keystrokes; [`Input::Program`] when unset.
    pub input: Input,
    /// The fixture, if given.
    pub fixture: Option<PathBuf>,
    /// [`COUNT_ENV`] as given; [`count`](Self::count) parses it.
    count: Option<String>,
    /// [`DURATION_ENV`] as given; [`duration`](Self::duration) parses it.
    duration: Option<String>,
}

impl Request {
    /// Reads the request from the process environment. `None` when
    /// [`EVENTS_ENV`] is unset: the program is not being measured.
    ///
    /// # Errors
    ///
    /// A message naming the variable when a value is empty or invalid.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_vars(|name| std::env::var(name).ok())
    }

    /// Reads the request through `var`, which returns a variable's value.
    ///
    /// # Errors
    ///
    /// As [`from_env`](Self::from_env).
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let Some(events) = var(EVENTS_ENV) else {
            return Ok(None);
        };
        if events.is_empty() {
            return Err(format!("{EVENTS_ENV} is empty"));
        }
        let mode = match var(MODE_ENV) {
            None => Mode::Idle,
            Some(value) => {
                Mode::parse(&value).ok_or(format!("{MODE_ENV}={value:?} is not a mode"))?
            }
        };
        let input = match var(INPUT_ENV) {
            None => Input::Program,
            Some(value) => {
                Input::parse(&value).ok_or(format!("{INPUT_ENV}={value:?} is not an input"))?
            }
        };
        Ok(Some(Self {
            events: PathBuf::from(events),
            mode,
            input,
            fixture: var(FIXTURE_ENV).map(PathBuf::from),
            count: var(COUNT_ENV),
            duration: var(DURATION_ENV),
        }))
    }

    /// The keystroke count, if given. Parsed here, not when reading the
    /// request, so a mode that does not use it ignores a bad value.
    ///
    /// # Errors
    ///
    /// A message naming [`COUNT_ENV`] when the value is not a number.
    pub fn count(&self) -> Result<Option<u64>, String> {
        number(COUNT_ENV, self.count.as_deref())
    }

    /// The scroll duration, if given. Parsed here, as [`count`](Self::count).
    ///
    /// # Errors
    ///
    /// A message naming [`DURATION_ENV`] when the value is not a number of
    /// milliseconds.
    pub fn duration(&self) -> Result<Option<Duration>, String> {
        Ok(number(DURATION_ENV, self.duration.as_deref())?.map(Duration::from_millis))
    }
}

fn number(name: &str, value: Option<&str>) -> Result<Option<u64>, String> {
    value
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| format!("{name}={value:?} is not a number"))
        })
        .transpose()
}

/// Writes the event file. Each method writes one line and flushes it, so the
/// launcher sees every event at once.
#[derive(Debug)]
pub struct EventWriter {
    file: File,
    origin: Instant,
}

impl EventWriter {
    /// Creates the event file at `path`, replacing it, and writes the header.
    /// `frame` times count from `origin`.
    ///
    /// # Errors
    ///
    /// An I/O error from creating or writing the file.
    pub fn create(path: &Path, origin: Instant) -> io::Result<Self> {
        let mut file = File::create(path)?;
        file.write_all(format!("{HEADER}\n").as_bytes())?;
        file.flush()?;
        Ok(Self { file, origin })
    }

    /// Writes one event with any field values. The typed methods below are
    /// the normal way; tests use this one for chosen values.
    ///
    /// # Errors
    ///
    /// An I/O error from writing or flushing.
    pub fn write_event(&mut self, kind: &str, fields: &[(&str, u64)]) -> io::Result<()> {
        self.file.write_all(format_event(kind, fields).as_bytes())?;
        self.file.flush()
    }

    /// `ready`: call when the first frame that accepts input is presented.
    ///
    /// # Errors
    ///
    /// An I/O error from writing or flushing.
    pub fn ready(&mut self) -> io::Result<()> {
        self.write_event("ready", &[("wall_ns", wall_ns())])
    }

    /// `ready` for a frame presented at `presented`, which may be a while
    /// ago: the platform reports presentation after the fact, so the wall
    /// time is taken back by the time since then.
    ///
    /// # Errors
    ///
    /// An I/O error from writing or flushing.
    pub fn ready_at(&mut self, presented: Instant) -> io::Result<()> {
        let ago = nanos(Instant::now().saturating_duration_since(presented));
        self.write_event("ready", &[("wall_ns", wall_ns().saturating_sub(ago))])
    }

    /// `armed`: with [`Input::Os`], the window has the keyboard focus and
    /// waits for the launcher's first key.
    ///
    /// # Errors
    ///
    /// An I/O error from writing or flushing.
    pub fn armed(&mut self) -> io::Result<()> {
        self.write_event("armed", &[])
    }

    /// `keystroke` for a key the launcher typed through the OS: its character
    /// presented at `presented`, on the shared clock.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::Unsupported`] if the shared clock cannot be read,
    /// then nothing is written; otherwise an I/O error.
    pub fn keystroke_presented(&mut self, presented: Instant) -> io::Result<()> {
        let at = mono_ns(presented).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "the shared monotonic clock cannot be read",
            )
        })?;
        self.write_event("keystroke", &[("present_mono_ns", at)])
    }

    /// `keystroke`: the input event at `input`, its character presented at
    /// `presented`.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`] if `presented` is before `input`, then
    /// nothing is written; otherwise an I/O error.
    pub fn keystroke(&mut self, input: Instant, presented: Instant) -> io::Result<()> {
        let latency = since(input, presented)?;
        self.write_event("keystroke", &[("latency_ns", latency)])
    }

    /// `frame`: one frame presented at `presented`.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`] if `presented` is before the origin,
    /// then nothing is written; otherwise an I/O error.
    pub fn frame(&mut self, presented: Instant) -> io::Result<()> {
        let time = since(self.origin, presented)?;
        self.write_event("frame", &[("present_ns", time)])
    }

    /// `open`: the open command at `start`, the first editable viewport
    /// presented at `viewport`, the full load finished at `full`.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`] if `viewport` or `full` is before
    /// `start`, then nothing is written; otherwise an I/O error.
    pub fn open(&mut self, start: Instant, viewport: Instant, full: Instant) -> io::Result<()> {
        let viewport = since(start, viewport)?;
        let full = since(start, full)?;
        self.write_event("open", &[("viewport_ns", viewport), ("full_ns", full)])
    }

    /// `done`: the requested mode is complete.
    ///
    /// # Errors
    ///
    /// An I/O error from writing or flushing.
    pub fn done(&mut self) -> io::Result<()> {
        self.write_event("done", &[])
    }
}

/// Nanoseconds from `earlier` to `later`; an error if `later` is earlier, so
/// a clock mistake never becomes a valid-looking zero.
fn since(earlier: Instant, later: Instant) -> io::Result<u64> {
    later
        .checked_duration_since(earlier)
        .map(nanos)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "an event time is before the time it is measured from",
            )
        })
}

#[cfg(test)]
mod tests;

//! Instrumentation event file, format `pleat-bench-events v1`.
//!
//! The measured program appends one event per line to the file named by
//! [`EVENTS_ENV`] and flushes after each line. The first line is the header
//! [`HEADER`]. Each event line is a kind, then `key=value` fields separated by
//! single spaces; every value is an unsigned decimal integer. A line without
//! its final LF is incomplete and not read yet. Writing needs only `std`.
//!
//! Kinds and fields (all times in nanoseconds):
//!
//! - `ready wall_ns=<t>`: the first presented frame that accepts input.
//!   `t` is the wall clock (`SystemTime` since the Unix epoch), the only clock
//!   that the launcher and the program share.
//! - `keystroke latency_ns=<d>`: input-event timestamp to presentation of the
//!   frame showing the character, measured in the program.
//! - `frame present_ns=<t>`: presentation time of one frame, on the program's
//!   monotonic clock.
//! - `open viewport_ns=<d> full_ns=<d>`: open command to the first presented,
//!   editable viewport, and to the end of the full load.
//! - `done`: the requested benchmark mode is complete.
//!
//! The launcher selects the mode with [`MODE_ENV`] and passes the fixture,
//! count and duration with [`FIXTURE_ENV`], [`COUNT_ENV`] and
//! [`DURATION_ENV`].

use std::collections::BTreeMap;
use std::fmt;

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
/// First line of every event file.
pub const HEADER: &str = "pleat-bench-events v1";

/// What the measured program does after `ready`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Stay idle until killed.
    Idle,
    /// Type `COUNT` characters into the fixture, one `keystroke` event each.
    Keystrokes,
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
            Self::Scroll => "scroll",
            Self::Open => "open",
        }
    }

    /// Parses a value of [`MODE_ENV`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Idle, Self::Keystrokes, Self::Scroll, Self::Open]
            .into_iter()
            .find(|mode| mode.as_str() == text)
    }
}

/// One event line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Event kind, such as `ready`.
    pub kind: String,
    /// Fields by name.
    pub fields: BTreeMap<String, u64>,
}

impl Event {
    /// A field value.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<u64> {
        self.fields.get(name).copied()
    }
}

/// A malformed event file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "event file line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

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

/// Parses the complete lines of an event file. An empty file or a file with
/// only an incomplete first line has no events yet.
///
/// # Errors
///
/// A wrong header, an empty kind, or a field that is not `name=<u64>`.
pub fn parse(text: &str) -> Result<Vec<Event>, ParseError> {
    // Only lines that end with LF are complete.
    let complete = text.rfind('\n').map_or("", |end| &text[..=end]);
    let mut lines = complete.lines().enumerate();
    match lines.next() {
        None => return Ok(Vec::new()),
        Some((_, header)) if header == HEADER => {}
        Some((_, header)) => {
            return Err(ParseError {
                line: 1,
                message: format!("expected header {HEADER:?}, found {header:?}"),
            });
        }
    }
    lines
        .map(|(index, line)| {
            parse_line(line).map_err(|message| ParseError {
                line: index + 1,
                message,
            })
        })
        .collect()
}

fn parse_line(line: &str) -> Result<Event, String> {
    let mut parts = line.split(' ');
    let kind = parts
        .next()
        .filter(|kind| is_name(kind))
        .ok_or("missing event kind")?;
    let mut fields = BTreeMap::new();
    for part in parts {
        let (name, value) = part
            .split_once('=')
            .filter(|(name, _)| is_name(name))
            .ok_or_else(|| format!("field {part:?} is not name=value"))?;
        let value = value
            .parse()
            .map_err(|_| format!("field {name} has no unsigned integer value"))?;
        if fields.insert(name.to_owned(), value).is_some() {
            return Err(format!("field {name} repeats"));
        }
    }
    Ok(Event {
        kind: kind.to_owned(),
        fields,
    })
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(lines: &[&str]) -> String {
        lines.join("\n") + "\n"
    }

    #[test]
    fn parses_every_event_kind() {
        let text = file(&[
            HEADER,
            "ready wall_ns=1765000000000000000",
            "keystroke latency_ns=2500000",
            "frame present_ns=7000",
            "open viewport_ns=150000000 full_ns=400000000",
            "done",
        ]);
        let events = parse(&text).unwrap_or_else(|error| panic!("{error}"));
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        assert_eq!(kinds, ["ready", "keystroke", "frame", "open", "done"]);
        assert_eq!(events[0].field("wall_ns"), Some(1_765_000_000_000_000_000));
        assert_eq!(events[3].field("full_ns"), Some(400_000_000));
        assert_eq!(events[4].fields.len(), 0);
    }

    #[test]
    fn format_and_parse_round_trip() {
        let mut text = format!("{HEADER}\n");
        text.push_str(&format_event(
            "open",
            &[("viewport_ns", 1), ("full_ns", u64::MAX)],
        ));
        let events = parse(&text).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(events[0].field("full_ns"), Some(u64::MAX));
    }

    #[test]
    fn incomplete_last_line_is_not_read() {
        let text = format!("{HEADER}\nready wall_ns=5\nkeystroke latency");
        let events = parse(&text).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(events.len(), 1);
        assert_eq!(parse(""), Ok(Vec::new()));
        assert_eq!(parse("pleat-bench-ev"), Ok(Vec::new()));
    }

    #[test]
    fn rejects_malformed_files() {
        assert_eq!(parse("other v9\n").map_err(|error| error.line), Err(1));
        for bad in [
            "ready wall_ns=-1",
            "ready wall_ns",
            "ready =5",
            "Ready",
            "ready a=1 a=2",
            " ready",
        ] {
            let text = file(&[HEADER, bad]);
            assert_eq!(parse(&text).map_err(|error| error.line), Err(2), "{bad:?}");
        }
    }

    #[test]
    fn modes_round_trip() {
        for mode in [Mode::Idle, Mode::Keystrokes, Mode::Scroll, Mode::Open] {
            assert_eq!(Mode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(Mode::parse("other"), None);
    }
}

//! Reads the instrumentation event file, format `pleat-bench-events v1`.
//!
//! The format, its constants and the writer are in `pleat_instrument`, which
//! the measured program uses; this module re-exports the constants and parses
//! the file.

use std::collections::BTreeMap;
use std::fmt;

pub use pleat_instrument::{
    COUNT_ENV, DURATION_ENV, EVENTS_ENV, FIXTURE_ENV, HEADER, MODE_ENV, Mode, format_event,
};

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

    /// The program's writer and the launcher's parser agree on every kind.
    #[test]
    fn writer_output_parses() {
        use std::time::{Duration, Instant};

        let path =
            std::env::temp_dir().join(format!("pleat-bench-writer-{}.events", std::process::id()));
        let origin = Instant::now();
        let ms = Duration::from_millis;
        let mut writer = pleat_instrument::EventWriter::create(&path, origin)
            .unwrap_or_else(|error| panic!("{error}"));
        let written = writer
            .ready()
            .and_then(|()| writer.keystroke(origin, origin + ms(3)))
            .and_then(|()| writer.frame(origin + ms(7)))
            .and_then(|()| writer.open(origin, origin + ms(150), origin + ms(400)))
            .and_then(|()| writer.done());
        written.unwrap_or_else(|error| panic!("{error}"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        let _ = std::fs::remove_file(&path);
        let events = parse(&text).unwrap_or_else(|error| panic!("{error}"));
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        assert_eq!(kinds, ["ready", "keystroke", "frame", "open", "done"]);
        assert_eq!(events[1].field("latency_ns"), Some(3_000_000));
        assert_eq!(events[2].field("present_ns"), Some(7_000_000));
        assert_eq!(events[3].field("full_ns"), Some(400_000_000));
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
        for mode in [
            Mode::Idle,
            Mode::Keystrokes,
            Mode::Render,
            Mode::Scroll,
            Mode::Open,
        ] {
            assert_eq!(Mode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(Mode::parse("other"), None);
    }
}

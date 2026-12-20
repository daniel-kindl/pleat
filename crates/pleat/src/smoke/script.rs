//! The smoke script format: one step per line.
//!
//! - `compositor <name>`: GPUI runs on this backend: `Wayland`, `X11` or
//!   `Windows`.
//! - `type <text>`: types each character of the rest of the line as a key
//!   press with that character, through the window's text input path.
//! - `key <keystroke>`: presses one key binding, such as `ctrl-s` or
//!   `shift-left`.
//! - `scroll <lines>`: scrolls the mouse wheel over the text by this many
//!   lines; positive scrolls down.
//! - `expect-top-line <line>`: the first line drawn at the top of the text
//!   in the last frame, counted from 0.
//! - `expect-caret-visible`: the last frame drew the whole caret inside the
//!   text bounds.
//! - `close`: closes the window. It must be the last step.
//!
//! Empty lines and lines that start with `#` are ignored.

use std::fmt;

/// One step of a smoke script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Compositor(String),
    Type(String),
    Key(String),
    Scroll(i32),
    ExpectTopLine(usize),
    ExpectCaretVisible,
    Close,
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compositor(name) => write!(formatter, "compositor {name}"),
            Self::Type(text) => write!(formatter, "type {text}"),
            Self::Key(keystroke) => write!(formatter, "key {keystroke}"),
            Self::Scroll(lines) => write!(formatter, "scroll {lines}"),
            Self::ExpectTopLine(line) => write!(formatter, "expect-top-line {line}"),
            Self::ExpectCaretVisible => write!(formatter, "expect-caret-visible"),
            Self::Close => write!(formatter, "close"),
        }
    }
}

/// A script line that is not a valid step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The line number, counted from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

/// Parses a smoke script. The script must end with `close`, and `close`
/// must not appear before the end.
pub fn parse(source: &str) -> Result<Vec<Step>, ParseError> {
    let mut steps = Vec::new();
    let mut last_line = 0;
    for (index, raw) in source.lines().enumerate() {
        let line = index + 1;
        last_line = line;
        let text = raw.trim_end_matches('\r');
        if text.trim().is_empty() || text.trim_start().starts_with('#') {
            continue;
        }
        let error = |message: String| ParseError { line, message };
        if steps.last() == Some(&Step::Close) {
            return Err(error("a step after close".to_owned()));
        }
        let (command, argument) = text.split_once(' ').unwrap_or((text, ""));
        let step =
            match command {
                "compositor" if !argument.is_empty() => Step::Compositor(argument.to_owned()),
                "type" if !argument.is_empty() => Step::Type(argument.to_owned()),
                "key" if !argument.is_empty() => Step::Key(argument.to_owned()),
                "scroll" => {
                    Step::Scroll(argument.parse().map_err(|_| {
                        error(format!("scroll needs a line count, got {argument:?}"))
                    })?)
                }
                "expect-top-line" => Step::ExpectTopLine(argument.parse().map_err(|_| {
                    error(format!("expect-top-line needs a line, got {argument:?}"))
                })?),
                "expect-caret-visible" if argument.is_empty() => Step::ExpectCaretVisible,
                "close" if argument.is_empty() => Step::Close,
                "compositor" | "type" | "key" => {
                    return Err(error(format!("{command} needs an argument")));
                }
                _ => return Err(error(format!("unknown step {text:?}"))),
            };
        steps.push(step);
    }
    if steps.last() != Some(&Step::Close) {
        return Err(ParseError {
            line: last_line,
            message: "the script must end with close".to_owned(),
        });
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::{ParseError, Step, parse};

    #[test]
    fn parses_every_step_and_skips_comments() {
        let source = "# comment\n\ncompositor Wayland\ntype Hello, é👩‍💻 \nkey ctrl-s\r\nscroll -3\nexpect-top-line 50\nexpect-caret-visible\nclose\n";
        assert_eq!(
            parse(source),
            Ok(vec![
                Step::Compositor("Wayland".to_owned()),
                Step::Type("Hello, é👩‍💻 ".to_owned()),
                Step::Key("ctrl-s".to_owned()),
                Step::Scroll(-3),
                Step::ExpectTopLine(50),
                Step::ExpectCaretVisible,
                Step::Close,
            ])
        );
    }

    #[test]
    fn rejects_bad_steps_with_their_line() {
        let cases = [
            ("jump 3\nclose", 1, "unknown step \"jump 3\""),
            ("scroll x\nclose", 1, "scroll needs a line count, got \"x\""),
            (
                "expect-top-line -1\nclose",
                1,
                "expect-top-line needs a line, got \"-1\"",
            ),
            ("type\nclose", 1, "type needs an argument"),
            (
                "expect-caret-visible 1\nclose",
                1,
                "unknown step \"expect-caret-visible 1\"",
            ),
            ("close\nkey a", 2, "a step after close"),
            ("key a\n", 1, "the script must end with close"),
            ("", 0, "the script must end with close"),
        ];
        for (source, line, message) in cases {
            assert_eq!(
                parse(source),
                Err(ParseError {
                    line,
                    message: message.to_owned()
                }),
                "{source:?}"
            );
        }
    }

    #[test]
    fn the_checked_in_smoke_scripts_parse() {
        let sources = [
            include_str!("../../../../tests/smoke/basic.script"),
            include_str!("../../../../tests/smoke/long-line.script"),
        ];
        for source in sources {
            let steps = parse(source).unwrap_or_else(|error| panic!("{error}"));
            assert!(steps.contains(&Step::Key("ctrl-s".to_owned())));
        }
    }
}

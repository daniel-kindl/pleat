//! The status line of a document (plan increment 12f4): its path and what Pleat
//! says on the left, and the caret and the format of the file on the right.

use std::ops::Range;

use gpui::{App, Div, SharedString, div, prelude::*, px, relative};
use pleat_config::Token;
use pleat_kernel::Buffer;

use super::document::format_name;
use super::{Editor, Plugins, plugin_folder};
use crate::config::Config;
use crate::startup::ReadOnly;
use crate::strings;
use crate::theme::color;

const SEPARATOR: &str = "  ·  ";

/// The most of the line that the path takes beside a message.
const PATH_BESIDE_MESSAGE: f32 = 0.4;

/// The least width of a message beside other parts, in logical pixels.
const MESSAGE_LEAST: f32 = 120.;

/// What stands between two parts of the line, in logical pixels.
const GAP: f32 = 16.;

/// The notices, each of which stays until its cause is gone, and then the last
/// message. A message never replaces a notice (spec R-009).
fn message(notices: impl IntoIterator<Item = String>, last: &str) -> String {
    let mut parts: Vec<_> = notices.into_iter().collect();
    parts.push(last.to_owned());
    parts.retain(|part| !part.is_empty());
    parts.join(SEPARATOR)
}

/// How the first line of the text ends, which the others mostly do too. To look
/// at all of them would take long in a large file.
fn line_break(buffer: &Buffer) -> Option<&'static str> {
    let start = buffer.line_range(0)?.end;
    let end = buffer.line_range(1)?.start;
    match buffer.slice(start..end).ok()?.as_str() {
        "\n" => Some("\n"),
        "\r\n" => Some("\r\n"),
        "\r" => Some("\r"),
        _ => None,
    }
}

/// What Enter inserts in place of the selection: a new line ends as the first
/// one does (R-008). An ending that would join a CR before it or an LF after it
/// gives no line, which a CRLF does. Between a CR and an LF, an LF joins
/// the CR, and the other LF ends the new line.
pub(super) fn new_line(buffer: &Buffer) -> &'static str {
    let selected = buffer.selection().range();
    let is = |range: Range<usize>, letter| buffer.slice(range).is_ok_and(|text| text == letter);
    let after_cr = selected.start > 0 && is(selected.start - 1..selected.start, "\r");
    let before_lf = is(selected.end..selected.end + 1, "\n");
    match line_break(buffer).unwrap_or("\n") {
        _ if after_cr && before_lf => "\n",
        "\n" if after_cr => "\r\n",
        "\r" if before_lf => "\r\n",
        text => text,
    }
}

/// The name of the line ending, which the status line shows.
fn line_ending(buffer: &Buffer) -> Option<&'static str> {
    line_break(buffer).map(|text| match text {
        "\r\n" => strings::CRLF,
        "\r" => strings::CR,
        _ => strings::LF,
    })
}

/// The line and the column of the caret, counted from 1. A column is a unit of
/// UTF-16, which the text finds without a look at the whole line.
fn position(buffer: &Buffer) -> (usize, usize) {
    let head = buffer.selection().head();
    let line = buffer.line_of(head).unwrap_or(0);
    let start = buffer.line_range(line).map_or(0, |range| range.start);
    let units = |offset| buffer.offset_to_utf16(offset).unwrap_or(0);
    (line + 1, units(head).saturating_sub(units(start)) + 1)
}

impl Editor {
    /// The right part of the line.
    fn facts(&self) -> Vec<SharedString> {
        let (line, column) = position(&self.buffer);
        let mut facts = vec![
            strings::place_of_caret(&line, &column).into(),
            format_name(self.target.format()).into(),
        ];
        facts.extend(line_ending(&self.buffer).map(SharedString::from));
        facts.extend(self.language().map(|language| language.to_owned().into()));
        if self.is_read_only() {
            facts.push(strings::READ_ONLY.into());
        }
        facts
    }

    fn message(&self, cx: &App) -> String {
        let tools = self.tools.read(cx);
        let is_installation_read_only = cx
            .try_global::<ReadOnly>()
            .is_some_and(|read_only| read_only.0);
        let notices = [
            is_installation_read_only.then(|| strings::READ_ONLY_INSTALLATION.to_owned()),
            // The one before says more than that recovery is off.
            self.recovery_notice()
                .filter(|_| !is_installation_read_only || self.has_recovery()),
            Plugins::now(cx).notice(),
            Config::notice(cx),
            crate::theme::notice(cx),
            tools.plugin_notice.clone(),
            tools.shortcuts.notice.clone(),
            plugin_folder::notice(cx),
        ];
        message(notices.into_iter().flatten(), &self.status)
    }

    /// The path of the file, or the name of a document without one.
    pub fn status_path(&self) -> String {
        let path = self.path().map(|path| path.display().to_string());
        path.unwrap_or_else(|| self.name())
    }

    /// The line without the path, for the smoke driver: a text that a script
    /// looks for could be in the path too.
    pub fn status(&self, cx: &App) -> String {
        let mut parts = self.facts();
        parts.push(self.message(cx).into());
        parts.retain(|part| !part.is_empty());
        parts.join(SEPARATOR)
    }

    pub(super) fn status_line(&self, cx: &App) -> Div {
        let message = self.message(cx);
        let has_message = !message.is_empty();
        let path = div()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            // The end of a path says more.
            .text_ellipsis_start()
            .child(self.status_path());
        let facts = self.facts().into_iter();
        let facts = facts.map(|fact| div().flex_none().child(fact));
        div()
            .flex_none()
            .min_h(px(28.))
            .px(px(12.))
            .py(px(4.))
            .flex()
            .flex_row()
            // A narrow window gives the message a row of its own.
            .flex_wrap()
            .items_center()
            .gap_x(px(GAP))
            .bg(color(Token::Surface, cx))
            .text_color(color(Token::Muted, cx))
            .text_size(px(12.))
            .line_height(px(20.))
            .child(if has_message {
                path.max_w(relative(PATH_BESIDE_MESSAGE))
            } else {
                path.flex_1()
            })
            // It wraps: a long one must not hide its end.
            .when(has_message, |line| {
                let text = color(Token::Text, cx);
                let part = div().flex_1().min_w(px(MESSAGE_LEAST));
                line.child(part.text_color(text).child(message))
            })
            .child(div().flex().flex_none().gap(px(GAP)).children(facts))
    }
}

#[cfg(test)]
mod tests {
    use pleat_kernel::{Buffer, Selection};

    use super::{line_ending, message, new_line, position};

    fn buffer(text: &str) -> Buffer {
        let mut buffer = Buffer::new();
        buffer.insert(text);
        buffer
    }

    #[test]
    fn a_message_never_replaces_a_notice() {
        let notices = || ["Warning: not protected".to_owned()];
        assert_eq!(
            message(notices(), "Saved a.txt"),
            "Warning: not protected  ·  Saved a.txt"
        );
        assert_eq!(message(notices(), ""), "Warning: not protected");
        assert_eq!(message([], "Saved a.txt"), "Saved a.txt");
        assert_eq!(message([], ""), "");
    }

    #[test]
    fn the_line_ending_is_the_one_of_the_first_line() {
        let ending = |text| line_ending(&buffer(text));
        assert_eq!(ending("a\nb\r\nc"), Some("LF"));
        assert_eq!(ending("a\r\nb\nc"), Some("CRLF"));
        assert_eq!(ending("\rb"), Some("CR"));
        assert_eq!(ending("a"), None);
        assert_eq!(ending(""), None);
    }

    #[test]
    fn a_new_line_ends_as_the_first_one() {
        let new = |text| new_line(&buffer(text));
        assert_eq!(new("a\nb\r\nc"), "\n");
        assert_eq!(new("a\r\nb\nc"), "\r\n");
        assert_eq!(new("a\rb"), "\r");
        assert_eq!(new("a"), "\n");
        assert_eq!(new(""), "\n");
    }

    #[test]
    fn a_new_line_is_one_more_between_any_endings() {
        let lines = |text: &str| buffer(text).line_count();
        let mut texts = vec![String::new()];
        for _ in 0..5 {
            let longer = texts
                .iter()
                .flat_map(|text| ["a", "\r", "\n"].map(|letter| format!("{text}{letter}")));
            texts = longer.chain([String::new()]).collect();
            for text in &texts {
                for (start, end) in
                    (0..=text.len()).flat_map(|end| (0..=end).map(move |s| (s, end)))
                {
                    let mut buffer = buffer(text);
                    // Also inside a CRLF.
                    assert!(buffer.set_selection(Selection::new(start, end)).is_ok());
                    let new = new_line(&buffer);
                    buffer.insert(new);
                    let (before, after) = (&text[..start], &text[end..]);
                    assert_eq!(buffer.text(), format!("{before}{new}{after}"));
                    let expected = lines(&format!("{before}{after}")) + 1;
                    assert_eq!(buffer.line_count(), expected, "{text:?} {start}..{end}");
                    // The caret begins what followed it.
                    let line = buffer.line_of(buffer.selection().head());
                    let expected = expected - lines(after);
                    assert_eq!(line, Ok(expected), "{text:?} {start}..{end}");
                }
            }
        }
    }

    #[test]
    fn the_caret_has_a_line_and_a_column_from_1() -> Result<(), pleat_kernel::EditError> {
        let mut text = buffer("ab\n\u{e9}cd\n");
        assert_eq!(position(&text), (3, 1));
        // After the é, which has two bytes.
        text.set_selection(Selection::new(5, 5))?;
        assert_eq!(position(&text), (2, 2));
        text.set_selection(Selection::new(0, 2))?;
        assert_eq!(position(&text), (1, 3));
        // An emoji has two units.
        assert_eq!(position(&buffer("\u{1f600}")), (1, 3));
        Ok(())
    }
}

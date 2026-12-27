//! The bundled plugin that colors Rust, Markdown, TOML and JSON (spec R-046,
//! plan increment 13a2).
//!
//! It goes through a text in small steps. What a step does depends on a small
//! state and on the text that it sees, so the plugin can go on at the beginning
//! of any step. It leaves such places as marks (docs/abi/v1.md, section 11.10)
//! and keeps nothing itself between two calls.

use std::ops::Range;

use pleat_plugin_sdk::{
    Error, FileType, HighlightRequest, HighlightSpan, Host, Mark, Plugin, Range as Part, plugin,
};

mod cursor;
mod json;
mod markdown;
mod rust;
mod state;
mod toml;

use cursor::{Cursor, WINDOW};
use state::State;

plugin!(Syntax, include_str!("../plugin.json"));

const HIGHLIGHTER: &str = "pleat.syntax-highlight.colors";

/// How much text one call goes through, at most, so that the fuel is enough:
/// the longest part that Pleat asks for, 16 KiB, and two steps before it.
const MOST: usize = 16_384 + 2 * WINDOW;
/// How far two marks are from each other. Pleat keeps no closer ones.
const SPACING: usize = 16_384;

/// What a part of the text is. The number is the place in [`STYLES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Keyword,
    /// Also a key of a file with settings.
    Type,
    /// A string, a number or a piece of code.
    Literal,
    Comment,
}

const STYLES: [&str; 4] = ["accent", "syntax-type", "syntax-string", "muted"];

/// Parts of the text, sorted, not empty, and no two overlap.
type Spans = Vec<(Range<usize>, Style)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Rust,
    Markdown,
    Toml,
    Json,
}

impl Language {
    const ALL: [(Self, &'static str, &'static str, &'static [&'static str]); 4] = [
        (Self::Rust, "rust", "Rust", &["rs"]),
        (Self::Markdown, "markdown", "Markdown", &["md", "markdown"]),
        (Self::Toml, "toml", "TOML", &["toml"]),
        (Self::Json, "json", "JSON", &["json"]),
    ];

    fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, known, ..)| *known == name)
            .map(|(language, ..)| *language)
    }

    /// Goes on by at least one character.
    fn step(self, state: &mut State, cursor: &mut Cursor) {
        cursor.begin_step();
        match self {
            Self::Rust => rust::step(state, cursor),
            Self::Markdown => markdown::step(state, cursor),
            Self::Toml => toml::step(state, cursor),
            Self::Json => json::step(state, cursor),
        }
    }
}

/// What one call finds. Each place counts from the beginning of its text.
#[derive(Default)]
struct Found {
    spans: Spans,
    /// Where a call can go on, and the state there.
    marks: Vec<(usize, State)>,
    /// The part is too far away. The last mark is as near as this call got.
    again: bool,
}

/// How much a call reads from the place where it begins, for `part`.
fn needed(part: &Range<usize>) -> usize {
    part.end.min(MOST) + WINDOW
}

/// Goes through `text`, which begins with `state`, to the colors of `part`.
/// `is_last` says that the document ends with the text.
fn find(
    language: Language,
    mut state: State,
    text: &str,
    is_last: bool,
    part: &Range<usize>,
) -> Found {
    let again = part.end > MOST;
    let end = if again {
        part.start.min(MOST)
    } else {
        part.end
    };
    let mut cursor = Cursor::new(text, is_last);
    let mut marks = Vec::new();
    let mut last = (0, state);
    while cursor.at() < end.min(text.len()) {
        language.step(&mut state, &mut cursor);
        let at = cursor.at();
        if at <= end {
            last = (at, state);
        }
        if at <= part.start {
            // Nobody asked for these.
            cursor.spans.clear();
        }
        let before = marks.last().map_or(0, |(at, _)| *at);
        if at <= end && at - before >= SPACING {
            marks.push(last);
        }
    }
    let mut spans = cursor.spans;
    if again {
        spans.clear();
        if marks.last() != Some(&last) {
            marks.push(last);
        }
    }
    spans.retain(|(range, _)| range.end > part.start && range.start < part.end);
    Found {
        spans,
        marks,
        again,
    }
}

struct Syntax;

impl Plugin for Syntax {
    fn activate(host: &Host) -> Result<Self, Error> {
        for (_, language, title, extensions) in Language::ALL {
            let id = format!("pleat.syntax-highlight.{language}");
            let file_type = FileType {
                title,
                language,
                extensions,
                names: &[],
            };
            host.register_file_type(&id, &file_type)?;
        }
        let languages = Language::ALL.map(|(_, name, ..)| name);
        host.register_highlighter(HIGHLIGHTER, &languages, &STYLES)?;
        Ok(Self)
    }

    fn highlight(
        &mut self,
        host: &Host,
        request: &HighlightRequest,
    ) -> Result<Vec<HighlightSpan>, Error> {
        let Some(language) = Language::named(request.language) else {
            return Ok(Vec::new());
        };
        let resumed = host.resume_highlight()?;
        let state = resumed.state.as_deref().and_then(State::read);
        // Without a state that it knows, it begins anew.
        let begin = state.map_or(0, |_| resumed.offset);
        let state = state.unwrap_or_default();
        let inside = |offset: u64| usize::try_from(offset - begin).unwrap_or(usize::MAX);
        let part = inside(request.start)..inside(request.end);
        let read = |start, end| {
            host.read_text(Part {
                document: request.document,
                revision: request.revision,
                start,
                end,
            })
        };
        let wanted = begin + needed(&part) as u64;
        let text = read(begin, wanted)?;
        // It can also end before a character that `wanted` cuts.
        let is_last = text.end() < wanted && read(text.end(), text.end() + 4)?.text.is_empty();
        let found = find(language, state, &text.text, is_last, &part);

        let states: Vec<_> = found.marks.iter().map(|(_, state)| state.write()).collect();
        let marks = found
            .marks
            .iter()
            .zip(&states)
            .map(|((at, _), state)| Mark {
                offset: begin + *at as u64,
                // The step before it saw no more than this, and whether a character
                // ends there.
                seen: begin + (*at + WINDOW + 1) as u64,
                state,
            });
        host.keep_marks(&marks.collect::<Vec<_>>(), found.again)?;
        let spans = found.spans.into_iter();
        let spans = spans.map(|(range, style)| HighlightSpan {
            start: begin + range.start as u64,
            end: begin + range.end as u64,
            style: style as u32,
        });
        Ok(spans.collect())
    }
}

#[cfg(test)]
mod tests;

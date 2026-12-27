//! The bundled plugin that colors Rust, Markdown, TOML and JSON (spec R-046,
//! plan increment 13a).
//!
//! It keeps nothing between two calls. For each part that Pleat asks for, it
//! reads the text from a place before it where no comment or string can be
//! open, so the colors depend on the text alone and an edit cannot leave wrong
//! ones behind.

use std::ops::Range;

use pleat_plugin_sdk::{
    Error, FileType, HighlightRequest, HighlightSpan, Host, Plugin, Range as Part, plugin,
};

mod cursor;
mod json;
mod markdown;
mod rust;
mod toml;

plugin!(Syntax, include_str!("../plugin.json"));

const HIGHLIGHTER: &str = "pleat.syntax-highlight.colors";

/// How much text before a part the plugin reads to know what is open there.
/// Further on in a file, the place where it begins is a guess.
const BEFORE: u64 = 262_144;
/// How much of a part gets colors, so that a line without an end costs less
/// than the fuel of a call.
const MOST: u64 = 65_536;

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

    fn spans(self, text: &str) -> Spans {
        match self {
            Self::Rust => rust::spans(text),
            Self::Markdown => markdown::spans(text),
            Self::Toml => toml::spans(text),
            Self::Json => json::spans(text),
        }
    }

    /// Whether `line` begins outside of every comment and string, as far as one
    /// can tell without the lines before it.
    fn is_outside(self, line: &str) -> bool {
        match self {
            Self::Rust => rust::is_outside(line),
            Self::Markdown => markdown::is_outside(line),
            Self::Toml => toml::is_outside(line),
            // No string goes on in the next line.
            Self::Json => true,
        }
    }
}

/// Where to begin in `before`, the text that ends at the part to color and
/// does not begin with the document: at the first line that is outside of
/// every comment and string, else at the first whole line.
fn begin(language: Language, before: &str) -> usize {
    let Some(first) = before.find('\n').map(|end| end + 1) else {
        return 0;
    };
    let mut at = first;
    for line in before[first..].split_inclusive('\n') {
        if language.is_outside(line) {
            return at;
        }
        at += line.len();
    }
    first
}

/// The spans of `text` from `asked` on; what is before it says what is open
/// there. `is_whole` says that the document begins with `text`.
fn part(language: Language, text: &str, is_whole: bool, asked: usize) -> Spans {
    let begin = match text.get(..asked) {
        Some(before) if !is_whole => begin(language, before),
        _ => 0,
    };
    let spans = language.spans(&text[begin..]).into_iter();
    let spans = spans.map(|(range, style)| (begin + range.start..begin + range.end, style));
    spans.filter(|(range, _)| range.end > asked).collect()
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
        let read = |start, end| {
            host.read_text(Part {
                document: request.document,
                revision: request.revision,
                start,
                end,
            })
        };
        let end = request.end.min(request.start + MOST);
        // A part has to begin with a character, which has at most 4 bytes.
        let from = request.start.saturating_sub(BEFORE);
        let mut text = read(from, end);
        for next in from + 1..=(from + 3).min(request.start) {
            if text.is_ok() {
                break;
            }
            text = read(next, end);
        }
        let text = text?;
        let asked = usize::try_from(request.start - text.start).unwrap_or(usize::MAX);
        let spans = part(language, &text.text, text.start == 0, asked).into_iter();
        let spans = spans.map(|(range, style)| HighlightSpan {
            start: text.start + range.start as u64,
            end: text.start + range.end as u64,
            style: style as u32,
        });
        Ok(spans.collect())
    }
}

#[cfg(test)]
mod tests;

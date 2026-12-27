//! What the user searches for (spec R-032a). The engine needs time in proportion to
//! the text for each expression.

use regex::{Regex, RegexBuilder};

/// The most bytes of a compiled expression: a larger one would be slow.
const MOST_COMPILED: usize = 1_000_000;

/// What the user typed and chose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub is_expression: bool,
    /// Whether upper and lower case are the same.
    pub ignores_case: bool,
}

/// A query that is ready.
#[derive(Debug)]
pub struct Matcher {
    expression: Regex,
    /// It says something about the ends of the text or of a line, so each line has
    /// to be looked at alone.
    by_line: bool,
}

impl Matcher {
    /// # Errors
    ///
    /// What is wrong with the expression, for the user.
    pub fn new(query: &Query) -> Result<Self, String> {
        let text = if query.is_expression {
            query.text.clone()
        } else {
            regex::escape(&query.text)
        };
        let expression = RegexBuilder::new(&text)
            .case_insensitive(query.ignores_case)
            .multi_line(true)
            .crlf(true)
            .size_limit(MOST_COMPILED)
            .build();
        let expression = expression.map_err(|error| match error {
            regex::Error::CompiledTooBig(_) => "the expression is too large".to_owned(),
            // The lines before show the place in the expression.
            error => {
                let error = error.to_string();
                let last = error.lines().last().unwrap_or_default();
                last.trim_start_matches("error: ").to_owned()
            }
        })?;
        Ok(Self {
            expression,
            by_line: query.is_expression && looks_at_ends(&query.text),
        })
    }

    /// The first place from `from` on whose line can have a match: no line before it
    /// has one. `text` is whole lines.
    pub fn candidate(&self, text: &str, from: usize) -> Option<usize> {
        if self.by_line {
            return (from < text.len()).then_some(from);
        }
        let found = self.expression.find_at(text, from)?;
        Some(found.start())
    }

    /// The matches in a line without its end, each as its start and its end. One
    /// without a character is nothing to show.
    pub fn matches<'a>(&'a self, line: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
        let found = self.expression.find_iter(line);
        found
            .map(|found| (found.start(), found.end()))
            .filter(|(start, end)| start < end)
    }
}

/// Whether the expression has `\A` or `\z`, or sets the flag `m` or `R`. Only the
/// speed depends on it, so a wrong yes is no mistake.
fn looks_at_ends(expression: &str) -> bool {
    if expression.contains(r"\A") || expression.contains(r"\z") {
        return true;
    }
    let mut groups = expression.split("(?").skip(1);
    groups.any(|group| {
        let mut flags = group
            .chars()
            .take_while(|c| c.is_ascii_alphabetic() || *c == '-');
        flags.any(|flag| matches!(flag, 'm' | 'R'))
    })
}

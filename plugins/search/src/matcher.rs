//! What the user searches for (spec R-032a). One engine finds fast the lines with a
//! match, and another one the places in them. Neither goes back in the text for another
//! try, but the second one begins again after each match, so an expression that looks
//! far ahead costs the square of a line. What they do is counted, so that a job can end
//! in time.

use pleat_strings::search as strings;
use regex_automata::nfa::thompson::{self, WhichCaptures};
use regex_automata::util::syntax;

use crate::exact::Exact;
use crate::filter::{Filter, NoAnswer};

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

/// The start and the end of a match, if there is one.
pub type Found = Option<(usize, usize)>;

/// What is [left](Matcher::left) is used up: the same call goes on when there is more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Later;

/// A query that is ready. The texts that it looks at are UTF-8.
#[derive(Debug)]
pub struct Matcher {
    /// None once it was too slow.
    filter: Option<Filter>,
    exact: Exact,
    /// The expression says something about the ends of the text, of a line or of a
    /// word, so the filter has to look at each line alone.
    by_line: bool,
    /// What it may cost until it has to stop. One is the time for four bytes in the
    /// filter, or for one state of the expression in the exact engine.
    pub left: usize,
}

/// Takes the costs of a step from what is left.
pub const fn take(left: &mut usize, costs: usize) {
    *left = left.saturating_sub(costs);
}

impl Matcher {
    /// # Errors
    ///
    /// What is wrong with the expression, for the user.
    pub fn new(query: &Query) -> Result<Self, String> {
        let text = if query.is_expression {
            query.text.clone()
        } else {
            literal(&query.text)
        };
        let rules = syntax::Config::new()
            .case_insensitive(query.ignores_case)
            .multi_line(true)
            .crlf(true);
        let parsed = syntax::parse_with(&text, &rules).map_err(|error| {
            // The lines before show the place in the expression.
            let error = error.to_string();
            let last = error.lines().last().unwrap_or_default();
            last.trim_start_matches("error: ").to_owned()
        })?;
        let too_large = || strings::EXPRESSION_TOO_LARGE.to_owned();
        let limits = thompson::Config::new()
            .nfa_size_limit(Some(MOST_COMPILED))
            .which_captures(WhichCaptures::None);
        let mut compiler = thompson::NFA::compiler();
        let expression = compiler.configure(limits).build_from_hir(&parsed);
        let expression = expression.map_err(|_| too_large())?;
        Ok(Self {
            filter: Some(Filter::new(expression.clone()).ok_or_else(too_large)?),
            exact: Exact::new(expression),
            by_line: query.is_expression && looks_at_ends(&query.text),
            left: usize::MAX,
        })
    }

    /// The first place from `from` on whose line can have a match: no line before it
    /// has one. `text` is whole lines.
    ///
    /// # Errors
    ///
    /// [`Later`]: the next call has to be the same.
    pub fn candidate(&mut self, text: &[u8], from: usize) -> Result<Option<usize>, Later> {
        if self.by_line {
            return Ok((from < text.len()).then_some(from));
        }
        let end = self.filtered(text, from)?;
        // An empty match can be at the end of the line before it.
        Ok(end.map(|end| end.saturating_sub(1).max(from)))
    }

    /// Whether a line that [`candidate`](Self::candidate) named, without its end, can
    /// have a match.
    ///
    /// # Errors
    ///
    /// [`Later`]: the next call has to be the same.
    pub fn can_match(&mut self, line: &[u8]) -> Result<bool, Later> {
        Ok(!self.by_line || self.filtered(line, 0)?.is_some())
    }

    /// Where the first match ends from `from` on, or `from` if the filter does not know.
    fn filtered(&mut self, text: &[u8], from: usize) -> Result<Option<usize>, Later> {
        let Some(filter) = &mut self.filter else {
            return Ok(Some(from));
        };
        match filter.find(text, from, &mut self.left) {
            Ok(end) => return Ok(end),
            Err(NoAnswer::Later) => return Err(Later),
            Err(NoAnswer::Unknown) => {}
            Err(NoAnswer::TooSlow) => self.filter = None,
        }
        Ok(Some(from))
    }

    /// The next match from `from` on in a line without its end, as its start and its
    /// end. One without a character is nothing to show.
    ///
    /// # Errors
    ///
    /// [`Later`]: the next call has to be the same.
    pub fn next(&mut self, line: &[u8], from: usize) -> Result<Found, Later> {
        self.exact.find(line, from, &mut self.left)
    }
}

/// An expression that finds exactly this text.
fn literal(text: &str) -> String {
    let mut expression = String::new();
    for character in text.chars() {
        // With a backslash, these two are the ends of a word.
        if character.is_ascii_punctuation() && !matches!(character, '<' | '>') {
            expression.push('\\');
        }
        expression.push(character);
    }
    expression
}

/// Whether the expression has `\A`, `\z`, `\b`, `\B`, `\<` or `\>`, or sets the flag `m`
/// or `R`. Only the speed depends on it, so a wrong yes is no mistake.
fn looks_at_ends(expression: &str) -> bool {
    let ends = [r"\A", r"\z", r"\b", r"\B", r"\<", r"\>"];
    if ends.iter().any(|end| expression.contains(end)) {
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

#[cfg(test)]
mod tests {
    use super::{Matcher, Query};

    #[test]
    fn a_plain_text_finds_itself() {
        for character in (0..128_u8).map(char::from) {
            for ignores_case in [false, true] {
                let query = Query {
                    text: format!("a{character}b"),
                    is_expression: false,
                    ignores_case,
                };
                let mut matcher = Matcher::new(&query).unwrap_or_else(|error| panic!("{error}"));
                let text = format!("ab aab {}", query.text);
                let found = matcher.next(text.as_bytes(), 0);
                let start = if ignores_case {
                    text.to_lowercase().find(&query.text.to_lowercase())
                } else {
                    text.find(&query.text)
                };
                assert_eq!(
                    found,
                    Ok(start.map(|start| (start, start + 3))),
                    "{character:?}"
                );
            }
        }
    }
}

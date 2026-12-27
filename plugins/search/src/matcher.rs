//! What the user searches for (spec R-032a). The engine needs time in proportion to
//! the text for each expression.

use regex_automata::Input;
use regex_automata::meta::Regex;
use regex_automata::util::syntax;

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

/// A query that is ready. The texts that it looks at are UTF-8.
#[derive(Debug)]
pub struct Matcher {
    expression: Regex,
    /// It says something about the ends of the text or of a line, or of a word, so
    /// each line has to be looked at alone.
    by_line: bool,
    /// It says something about the ends of a word. The fast engine of the crate
    /// knows them only in ASCII, and a much slower one looks at the other lines.
    has_words: bool,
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
        // In the sandbox, the search for literals before the engine costs more than
        // the engine.
        let limits = Regex::config()
            .auto_prefilter(false)
            .nfa_size_limit(Some(MOST_COMPILED));
        let expression = Regex::builder()
            .syntax(rules)
            .configure(limits)
            .build(&text);
        let expression = expression.map_err(|error| match error.syntax_error() {
            // The lines before show the place in the expression.
            Some(error) => {
                let error = error.to_string();
                let last = error.lines().last().unwrap_or_default();
                last.trim_start_matches("error: ").to_owned()
            }
            None => "the expression is too large".to_owned(),
        })?;
        let has_words = query.is_expression && looks_at_words(&query.text);
        Ok(Self {
            expression,
            by_line: has_words || query.is_expression && looks_at_ends(&query.text),
            has_words,
        })
    }

    /// Whether the search of this line is slow.
    pub fn is_slow_in(&self, line: &[u8]) -> bool {
        self.has_words && !line.is_ascii()
    }

    /// The first place from `from` on whose line can have a match: no line before it
    /// has one. `text` is whole lines.
    pub fn candidate(&self, text: &[u8], from: usize) -> Option<usize> {
        if self.by_line {
            return (from < text.len()).then_some(from);
        }
        let found = self.expression.find(Input::new(text).range(from..))?;
        Some(found.start())
    }

    /// The next match from `from` on in a line without its end, as its start and its
    /// end. One without a character is nothing to show.
    pub fn next(&self, line: &[u8], mut from: usize) -> Option<(usize, usize)> {
        while from <= line.len() {
            let found = self.expression.find(Input::new(line).range(from..))?;
            if !found.is_empty() {
                return Some((found.start(), found.end()));
            }
            from = found.end() + 1;
        }
        None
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

/// Whether the expression has `\b`, `\B`, `\<` or `\>`. A wrong yes only costs time.
fn looks_at_words(expression: &str) -> bool {
    let ends = [r"\b", r"\B", r"\<", r"\>"];
    ends.iter().any(|end| expression.contains(end))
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
                let matcher = Matcher::new(&query).unwrap_or_else(|error| panic!("{error}"));
                let text = format!("ab aab {}", query.text);
                let found = matcher.next(text.as_bytes(), 0);
                let start = if ignores_case {
                    text.to_lowercase().find(&query.text.to_lowercase())
                } else {
                    text.find(&query.text)
                };
                assert_eq!(
                    found,
                    start.map(|start| (start, start + 3)),
                    "{character:?}"
                );
            }
        }
    }
}

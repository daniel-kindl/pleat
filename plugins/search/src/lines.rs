//! Goes through a text in parts and finds the matches in each line.
//!
//! A line ends as in Pleat: with a line feed, a carriage return, or both. A match
//! never goes over the end of a line. A line that several parts share is looked at as
//! a whole.

use crate::matcher::Matcher;

/// The most bytes of a line that is searched (`docs/plan.md`, increment 13).
pub const MOST_LINE: usize = 16_000_000;

/// The byte order mark, which is no part of the text.
const MARK: &[u8] = b"\xef\xbb\xbf";

/// One result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Where it is in the file.
    pub offset: u32,
    /// From 1.
    pub line: u32,
    /// The bytes of the line before it.
    pub column: u32,
    /// The column that Pleat shows for it: units of UTF-16, from 1.
    pub shown: u32,
    /// Its bytes.
    pub length: u32,
}

/// Why nothing of a file counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoText;

/// Where the search of one text is.
#[derive(Debug, Default)]
pub struct Lines {
    /// The number of the lines before `kept`.
    line: usize,
    /// The offset of `kept`.
    offset: usize,
    /// The beginning of a line whose end has not come.
    kept: Vec<u8>,
    /// What comes belongs to a line that is too long.
    skips: bool,
    /// The lines that were too long.
    pub too_long: Vec<usize>,
}

impl Lines {
    /// Goes on with the next bytes. `left` is about how many come after them, and 0
    /// if there are none. `hit` says whether it takes more.
    ///
    /// # Errors
    ///
    /// [`NoText`] if the bytes are not UTF-8.
    pub fn feed(
        &mut self,
        matcher: &Matcher,
        mut bytes: &[u8],
        left: usize,
        mut hit: impl FnMut(Hit) -> bool,
    ) -> Result<(), NoText> {
        if self.offset == 0 && self.kept.is_empty() && !self.skips && bytes.starts_with(MARK) {
            bytes = &bytes[MARK.len()..];
            self.offset = MARK.len();
        }
        if self.skips {
            let end = bytes.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
            let end = end.unwrap_or(bytes.len());
            self.offset += end;
            bytes = &bytes[end..];
            // The end of the line stays, as an empty line with its number.
            self.skips = bytes.is_empty();
        }
        let old = self.kept.len();
        if old + bytes.len() > self.kept.capacity() {
            // Once for a long line, since the memory of a plugin is small.
            let more = left.min(MOST_LINE.saturating_sub(old));
            let more = if old > bytes.len() { more } else { 0 };
            self.kept.reserve_exact(bytes.len() + more);
        }
        self.kept.extend_from_slice(bytes);
        let whole = if left == 0 {
            self.kept.len()
        } else {
            // A carriage return at the very end may be half of a line end.
            let known = &self.kept[..self.kept.len().saturating_sub(1)];
            let from = old.saturating_sub(1).min(known.len());
            let new = &self.kept[from..];
            let feeds = new.iter().rposition(|byte| *byte == b'\n');
            let returns = known[from..].iter().rposition(|byte| *byte == b'\r');
            let end = feeds.max(returns.map(|at| {
                // Both are one end.
                at + usize::from(new.get(at + 1) == Some(&b'\n'))
            }));
            end.map_or(0, |end| from + end + 1)
        };
        let text = str::from_utf8(&self.kept[..whole]).map_err(|_| NoText)?;
        let place = (self.line, self.offset);
        self.line += find(matcher, text, place, &mut self.too_long, &mut hit);
        self.offset += whole;
        if whole == self.kept.len() {
            // The memory of a long line is for others.
            self.kept = Vec::new();
        } else {
            self.kept.drain(..whole);
        }
        // This may be the end of the line.
        let returns = usize::from(self.kept.ends_with(b"\r"));
        let length = self.kept.len() - returns;
        if length > MOST_LINE {
            self.too_long.push(self.line + 1);
            self.offset += length;
            self.kept = self.kept.split_off(length);
            self.skips = self.kept.is_empty();
        }
        Ok(())
    }
}

/// Finds the matches in whole lines, which begin after `line` lines at `offset`.
/// Returns how many lines end.
fn find(
    matcher: &Matcher,
    text: &str,
    (line, offset): (usize, usize),
    too_long: &mut Vec<usize>,
    hit: &mut impl FnMut(Hit) -> bool,
) -> usize {
    let number = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    let mut candidate = matcher.candidate(text, 0);
    let (mut ends, mut start) = (0, 0);
    while start < text.len() {
        let (end, next) = line_end(text.as_bytes(), start);
        if end - start > MOST_LINE {
            too_long.push(line + ends + 1);
            candidate = matcher.candidate(text, next);
        } else if candidate.is_some_and(|at| at < next) {
            let content = &text[start..end];
            // Up to the last match.
            let (mut at, mut units) = (0, 0);
            for (from, to) in matcher.matches(content) {
                units += content[at..from].encode_utf16().count();
                at = from;
                let takes_more = hit(Hit {
                    offset: number(offset + start + from),
                    line: number(line + ends + 1),
                    column: number(from),
                    shown: number(units + 1),
                    length: number(to - from),
                });
                if !takes_more {
                    return ends;
                }
            }
            candidate = matcher.candidate(text, next);
        }
        ends += usize::from(end < next);
        start = next;
    }
    ends
}

/// Where the line at `start` ends, and where the next one starts.
fn line_end(text: &[u8], start: usize) -> (usize, usize) {
    let rest = &text[start..];
    let end = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
    let Some(end) = end.map(|end| start + end) else {
        return (text.len(), text.len());
    };
    let is_pair = text[end] == b'\r' && text.get(end + 1) == Some(&b'\n');
    (end, end + 1 + usize::from(is_pair))
}

#[cfg(test)]
mod tests {
    use super::{Hit, Lines, MOST_LINE, NoText};
    use crate::matcher::{Matcher, Query};

    fn matcher(text: &str) -> Matcher {
        let query = Query {
            text: text.to_owned(),
            is_expression: true,
            ignores_case: false,
        };
        Matcher::new(&query).unwrap_or_else(|error| panic!("{error}"))
    }

    /// What is found in parts of this size.
    fn found(expression: &str, text: &[u8], size: usize) -> Vec<Hit> {
        let matcher = matcher(expression);
        let mut lines = Lines::default();
        let mut hits = Vec::new();
        let mut left = text.len();
        for part in text.chunks(size) {
            left -= part.len();
            let result = lines.feed(&matcher, part, left, |hit| {
                hits.push(hit);
                true
            });
            assert_eq!(result, Ok(()));
        }
        hits
    }

    /// The line, the column and the length of each.
    fn places(expression: &str, text: &str) -> Vec<(u32, u32, u32)> {
        let whole = found(expression, text.as_bytes(), text.len());
        for size in 1..=text.len().min(9) {
            let parts = found(expression, text.as_bytes(), size);
            assert_eq!(parts, whole, "{expression} in {size}");
        }
        for hit in &whole {
            let offset = hit.offset as usize;
            assert!(text.is_char_boundary(offset));
        }
        let places = whole.iter();
        places
            .map(|hit| (hit.line, hit.column, hit.length))
            .collect()
    }

    #[test]
    fn a_line_ends_as_in_pleat() {
        let text = "a\nb a\r\n\ra\r\r\nxa";
        assert_eq!(
            places("a", text),
            [(1, 0, 1), (2, 2, 1), (4, 0, 1), (6, 1, 1)]
        );
        // At the ends of each line, and never over one.
        assert_eq!(places("^a$", text), [(1, 0, 1), (4, 0, 1)]);
        assert_eq!(places(r"\Aa\z", text), [(1, 0, 1), (4, 0, 1)]);
        assert_eq!(places("(?-m)^a$", text), [(1, 0, 1), (4, 0, 1)]);
        assert_eq!(places(r"\s+", text), [(2, 1, 1)]);
        assert_eq!(places("[^b]+", "x\ny\nb"), [(1, 0, 1), (2, 0, 1)]);
        assert_eq!(places("(?s)x.+", "x\ny\nxz"), [(3, 0, 2)]);
        assert_eq!(places("q*", text), []);
        assert_eq!(places("", text), []);
    }

    #[test]
    fn a_column_counts_as_pleat_shows_it() {
        let text = "\u{feff}\u{1f600}\u{e9}a a";
        let hits = found("a", text.as_bytes(), text.len());
        let columns: Vec<_> = hits
            .iter()
            .map(|hit| (hit.offset, hit.column, hit.shown))
            .collect();
        assert_eq!(columns, [(9, 6, 4), (11, 8, 6)]);
        assert_eq!(places("a", &text[3..]), [(1, 6, 1), (1, 8, 1)]);
    }

    #[test]
    fn what_is_no_text_says_so() {
        let matcher = matcher("a");
        for (parts, expected) in [
            ([&b"a\xc3"[..], &b"\xa9"[..]], Ok(())),
            ([&b"a\xc3"[..], &b"a"[..]], Err(NoText)),
            ([&b"a\n"[..], &b"\xff"[..]], Err(NoText)),
        ] {
            let mut lines = Lines::default();
            let first = lines.feed(&matcher, parts[0], parts[1].len(), |_| true);
            assert_eq!(first, Ok(()));
            assert_eq!(lines.feed(&matcher, parts[1], 0, |_| true), expected);
        }
    }

    #[test]
    fn a_line_that_is_too_long_is_named_and_the_others_are_searched() {
        for (size, end) in [
            (MOST_LINE, "\r\n"),
            (MOST_LINE + 1, "\r\n"),
            (MOST_LINE + 1, "\n"),
        ] {
            let mut text = b"a\n".to_vec();
            text.resize(text.len() + size, b'a');
            text.extend(end.as_bytes());
            text.extend(b"ba");
            let matcher = matcher("a+");
            let mut lines = Lines::default();
            let mut hits = Vec::new();
            let mut left = text.len();
            // The parts end inside the line end too.
            for part in text.chunks(MOST_LINE / 4 + 1) {
                left -= part.len();
                let result = lines.feed(&matcher, part, left, |hit| {
                    hits.push((hit.line, hit.column, hit.length as usize));
                    true
                });
                assert_eq!(result, Ok(()));
            }
            if size > MOST_LINE {
                assert_eq!(hits, [(1, 0, 1), (3, 1, 1)]);
                assert_eq!(lines.too_long, [2]);
            } else {
                assert_eq!(hits, [(1, 0, 1), (2, 0, size), (3, 1, 1)]);
                assert_eq!(lines.too_long, []);
            }
        }
    }
}

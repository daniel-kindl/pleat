//! Goes through a text in parts and finds the matches in each line.
//!
//! A line ends as in Pleat: with a line feed, a carriage return, or both. A match
//! never goes over the end of a line. A line that several parts share is looked at as
//! a whole, and the search can stop at each byte and go on later.

use memchr::{memchr2, memrchr};

use crate::matcher::{Found, Later, Matcher, take};

/// The most bytes of a line that is searched (`docs/plan.md`, increment 13).
pub const MOST_LINE: usize = 16_000_000;

/// How many bytes are counted at once, and how many cost as much as one step.
const PART: usize = 65_536;
const BYTES_FOR_ONE: usize = 8;
/// What a line and a match cost, however short they are.
const COST_OF_LINE: usize = 4;
const COST_OF_HIT: usize = 16;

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
    /// The whole lines that are searched now, and the beginning of a line whose end
    /// has not come.
    kept: Vec<u8>,
    /// How many bytes of `kept` are whole lines.
    whole: usize,
    /// How many are known to be UTF-8.
    checked: usize,
    at: Place,
    /// What comes belongs to a line that is too long.
    skips: bool,
    /// The part of a character with which the bytes of such a line end.
    half: Vec<u8>,
    /// The lines that were too long.
    pub too_long: Vec<usize>,
}

/// The first place from here on whose line can have a match.
#[derive(Clone, Copy, Debug, Default)]
enum Candidate {
    #[default]
    Unknown,
    At(usize),
    Nowhere,
}

/// Where the search of the whole lines is.
#[derive(Debug, Default)]
struct Place {
    /// The start of the line in `kept`.
    start: usize,
    /// How many bytes from there on have no line end.
    looked: usize,
    /// Where it ends, and where the next one starts.
    ends: Option<(usize, usize)>,
    candidate: Candidate,
    /// Whether the line was looked at alone and can have a match.
    is_checked: bool,
    /// Where in the line the search goes on.
    from: usize,
    /// The match whose place is counted.
    found: Found,
    /// The units of UTF-16 in the first bytes of the line, and how many bytes.
    units: usize,
    counted: usize,
}

impl Place {
    /// Where the line ends, and where the next one starts.
    #[inline(never)]
    fn ends(&mut self, matcher: &mut Matcher, text: &[u8]) -> Result<(usize, usize), Later> {
        while self.ends.is_none() {
            if matcher.left == 0 {
                return Err(Later);
            }
            let from = self.start + self.looked;
            let part = &text[from..text.len().min(from + PART)];
            take(&mut matcher.left, COST_OF_LINE);
            if let Some(end) = memchr2(b'\n', b'\r', part).map(|end| from + end) {
                let is_pair = text[end] == b'\r' && text.get(end + 1) == Some(&b'\n');
                self.ends = Some((end, end + 1 + usize::from(is_pair)));
            } else if from + part.len() == text.len() {
                self.ends = Some((text.len(), text.len()));
            } else {
                self.looked += part.len();
                take(&mut matcher.left, part.len() / BYTES_FOR_ONE);
            }
        }
        Ok(self.ends.unwrap_or_default())
    }

    /// Whether the line, which ends before `next`, can have a match.
    #[inline(never)]
    fn is_candidate(
        &mut self,
        matcher: &mut Matcher,
        text: &[u8],
        next: usize,
    ) -> Result<bool, Later> {
        if matches!(self.candidate, Candidate::Unknown) {
            let found = matcher.candidate(text, self.start)?;
            self.candidate = found.map_or(Candidate::Nowhere, Candidate::At);
        }
        let is_here = matches!(self.candidate, Candidate::At(place) if place < next);
        if is_here && !self.is_checked {
            let end = self.ends.map_or(next, |(end, _)| end);
            if !matcher.can_match(&text[self.start..end])? {
                self.candidate = Candidate::Unknown;
                return Ok(false);
            }
            self.is_checked = true;
        }
        Ok(is_here)
    }

    /// The next match in this line, once the units before it are counted.
    #[inline(never)]
    fn next(&mut self, matcher: &mut Matcher, line: &[u8]) -> Result<Found, Later> {
        if self.found.is_none() {
            self.found = matcher.next(line, self.from)?;
        }
        let Some((from, _)) = self.found else {
            return Ok(None);
        };
        while self.counted < from {
            if matcher.left == 0 {
                return Err(Later);
            }
            let end = from.min(self.counted + PART);
            self.units += units(&line[self.counted..end]);
            take(&mut matcher.left, (end - self.counted) / BYTES_FOR_ONE + 1);
            self.counted = end;
        }
        Ok(self.found)
    }
}

impl Lines {
    /// Takes the next bytes. `left` is about how many come after them, and 0 if there
    /// are none. [`search`](Self::search) has to have ended.
    ///
    /// # Errors
    ///
    /// [`NoText`] if the bytes are not UTF-8.
    pub fn feed(&mut self, mut bytes: &[u8], left: usize) -> Result<(), NoText> {
        if self.offset == 0 && self.kept.is_empty() && !self.skips && bytes.starts_with(MARK) {
            bytes = &bytes[MARK.len()..];
            self.offset = MARK.len();
        }
        if self.skips {
            let end = memchr2(b'\n', b'\r', bytes).unwrap_or(bytes.len());
            self.check_skipped(&bytes[..end], end < bytes.len() || left == 0)?;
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
        self.check(left == 0)?;
        self.whole = if left == 0 {
            self.kept.len()
        } else {
            // A carriage return at the very end may be half of a line end.
            let known = self.kept.len().saturating_sub(1);
            let from = old.saturating_sub(1).min(known);
            let feed = memrchr(b'\n', &self.kept[from..]).map(|at| from + at);
            let after = feed.map_or(from, |feed| feed + 1).min(known);
            let end = memrchr(b'\r', &self.kept[after..known]).map(|at| after + at);
            end.or(feed).map_or(0, |end| end + 1)
        };
        Ok(())
    }

    /// Checks what is new. The last character may be a part of one.
    fn check(&mut self, is_last: bool) -> Result<(), NoText> {
        let new = &self.kept[self.checked..];
        self.checked += match str::from_utf8(new) {
            Ok(new) => new.len(),
            Err(error) if error.error_len().is_none() && !is_last => error.valid_up_to(),
            Err(_) => return Err(NoText),
        };
        Ok(())
    }

    /// The same for a part of a line that is not kept.
    fn check_skipped(&mut self, part: &[u8], is_last: bool) -> Result<(), NoText> {
        let mut text = std::mem::take(&mut self.half);
        text.extend_from_slice(part);
        match str::from_utf8(&text) {
            Ok(_) => Ok(()),
            Err(error) if error.error_len().is_none() && !is_last => {
                self.half = text.split_off(error.valid_up_to());
                Ok(())
            }
            Err(_) => Err(NoText),
        }
    }

    /// Finds the matches in the whole lines. Returns whether that were all: false if
    /// the matcher has nothing left and this has to go on later. `hit` says whether it
    /// takes more.
    #[inline(never)]
    pub fn search(&mut self, matcher: &mut Matcher, mut hit: impl FnMut(Hit) -> bool) -> bool {
        let number = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        let text = &self.kept[..self.whole];
        while self.at.start < text.len() {
            let at = &mut self.at;
            let start = at.start;
            let Ok((end, next)) = at.ends(matcher, text) else {
                return false;
            };
            if end - start > MOST_LINE {
                self.too_long.push(self.line + 1);
                at.candidate = Candidate::Unknown;
            } else {
                let content = &text[start..end];
                match at.is_candidate(matcher, text, next) {
                    Ok(true) => loop {
                        let Ok(found) = at.next(matcher, content) else {
                            return false;
                        };
                        let Some((from, to)) = found else {
                            at.candidate = Candidate::Unknown;
                            break;
                        };
                        take(&mut matcher.left, COST_OF_HIT);
                        at.from = to;
                        at.found = None;
                        let takes_more = hit(Hit {
                            offset: number(self.offset + start + from),
                            line: number(self.line + 1),
                            column: number(from),
                            shown: number(at.units + 1),
                            length: number(to - from),
                        });
                        if !takes_more {
                            return true;
                        }
                    },
                    Ok(false) => {}
                    Err(Later) => return false,
                }
            }
            self.line += usize::from(end < next);
            self.at = Place {
                start: next,
                candidate: at.candidate,
                ..Place::default()
            };
        }
        self.leave();
        true
    }

    /// The whole lines were searched.
    fn leave(&mut self) {
        self.at = Place::default();
        self.offset += self.whole;
        self.checked -= self.whole;
        if self.whole == self.kept.len() {
            // The memory of a long line is for others.
            self.kept = Vec::new();
        } else {
            self.kept.drain(..self.whole);
        }
        self.whole = 0;
        // This may be the end of the line.
        let returns = usize::from(self.kept.ends_with(b"\r"));
        let length = self.kept.len() - returns;
        if length > MOST_LINE {
            self.too_long.push(self.line + 1);
            self.offset += length;
            self.half = self.kept[self.checked.min(length)..length].to_vec();
            self.kept = self.kept.split_off(length);
            self.checked = self.kept.len();
            self.skips = self.kept.is_empty();
        }
    }
}

/// How many units of UTF-16 this text has: one for each character, and one more for
/// one of four bytes.
fn units(text: &[u8]) -> usize {
    let units = |byte: &u8| usize::from(byte & 0xC0 != 0x80) + usize::from(*byte >= 0xF0);
    text.iter().map(units).sum()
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

    /// What is found in parts of this size, when a job does so much.
    fn found(expression: &str, text: &[u8], size: usize, left_of_job: usize) -> Vec<Hit> {
        let mut matcher = matcher(expression);
        let mut lines = Lines::default();
        let mut hits = Vec::new();
        let mut left = text.len();
        for part in text.chunks(size) {
            left -= part.len();
            assert_eq!(lines.feed(part, left), Ok(()));
            let mut jobs = 0;
            while !lines.search(&mut matcher, |hit| {
                hits.push(hit);
                true
            }) {
                matcher.left = left_of_job;
                jobs += 1;
                assert!(jobs < 1_000_000, "{expression} does not end");
            }
        }
        hits
    }

    /// The line, the column and the length of each.
    fn places(expression: &str, text: &str) -> Vec<(u32, u32, u32)> {
        let whole = found(expression, text.as_bytes(), text.len(), usize::MAX);
        for size in 1..=text.len().min(9) {
            for left in [1, 5, usize::MAX] {
                let parts = found(expression, text.as_bytes(), size, left);
                assert_eq!(parts, whole, "{expression} in {size} with {left}");
            }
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
        let hits = found("a", text.as_bytes(), text.len(), 1);
        let columns: Vec<_> = hits
            .iter()
            .map(|hit| (hit.offset, hit.column, hit.shown))
            .collect();
        assert_eq!(columns, [(9, 6, 4), (11, 8, 6)]);
        assert_eq!(places("a", &text[3..]), [(1, 6, 1), (1, 8, 1)]);
    }

    #[test]
    fn what_is_no_text_says_so() {
        let mut matcher = matcher("a");
        for (parts, expected) in [
            ([&b"a\xc3"[..], &b"\xa9"[..]], Ok(())),
            ([&b"a\xc3"[..], &b"a"[..]], Err(NoText)),
            ([&b"a\n"[..], &b"\xff"[..]], Err(NoText)),
        ] {
            let mut lines = Lines::default();
            assert_eq!(lines.feed(parts[0], parts[1].len()), Ok(()));
            assert!(lines.search(&mut matcher, |_| true));
            assert_eq!(lines.feed(parts[1], 0), expected);
        }
    }

    /// Also what is not searched has to be text.
    #[test]
    fn a_line_that_is_too_long_is_text_too() {
        let long = "a".repeat(MOST_LINE);
        for (start, end, expected) in [
            ("aa", &b"\xa9\nb"[..], Err(NoText)),
            ("aa", b"a\xff\nb", Err(NoText)),
            ("aa", b"a\xc3\nb", Err(NoText)),
            ("aa", b"a\xc3", Err(NoText)),
            ("aa", b"\xc3\xa9\nb", Ok(())),
            ("a\u{e9}", b"\xa9\nb", Ok(())),
            ("a\u{e9}", b"\xa9", Ok(())),
            ("a\u{e9}", b"a\nb", Err(NoText)),
        ] {
            let mut text = long.clone().into_bytes();
            text.extend(start.as_bytes());
            if start.ends_with('\u{e9}') {
                // The first part ends inside the character.
                text.pop();
            }
            for size in [1, 9] {
                let mut lines = Lines::default();
                let mut matcher = matcher("b");
                assert_eq!(lines.feed(&text, end.len()), Ok(()));
                assert!(lines.search(&mut matcher, |_| true));
                assert!(lines.skips);
                let mut left = end.len();
                let mut fed = Ok(());
                for part in end.chunks(size) {
                    left -= part.len();
                    fed = fed.and_then(|()| lines.feed(part, left));
                    assert!(lines.search(&mut matcher, |_| true));
                }
                assert_eq!(fed, expected, "{start} {end:?} {size}");
            }
        }
    }

    /// The filter finds the same lines as the exact engine alone, also when it has to
    /// give up in the middle, or cannot read a line.
    #[test]
    fn the_filter_leaves_out_no_line() {
        let mut state = 1_u32;
        let text: String = (0..60_000)
            .map(|index| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let letter = b"efgx"[(state >> 16) as usize % 4];
                char::from(if index % 101 == 0 { b'\n' } else { letter })
            })
            .collect();
        let text = text.replace("gg\n", "gg \u{e9} fx\n");
        let mut expected = Vec::new();
        for (line, text) in text.split('\n').enumerate() {
            let characters: Vec<char> = text.chars().collect();
            let mut from = 0;
            // The first `e` or `f` with an `x` 14 characters after it.
            while let Some(start) = (from..characters.len().saturating_sub(14))
                .find(|at| matches!(characters[*at], 'e' | 'f') && characters[at + 14] == 'x')
            {
                let column: usize = characters[..start].iter().map(|c| c.len_utf8()).sum();
                expected.push((line + 1, column));
                from = start + 15;
            }
        }
        assert!(expected.len() > 100, "{}", expected.len());
        for expression in [r"(e|f).{13}x", r"(e|f).{13}x|\bQ"] {
            for left in [10_000, usize::MAX] {
                let found = found(expression, text.as_bytes(), text.len(), left);
                let found = found
                    .iter()
                    .map(|hit| (hit.line as usize, hit.column as usize));
                assert_eq!(found.collect::<Vec<_>>(), expected);
            }
        }
        let ends = text.matches(" \u{e9} fx\n").count();
        let found = found(r"\bfx\b", text.as_bytes(), 4_096, 100);
        assert!(ends > 10 && found.len() == ends, "{ends} {}", found.len());
    }

    /// A long line with many matches costs what its bytes cost, not its length for each
    /// match (a job once found only one).
    #[test]
    fn a_long_line_takes_few_jobs() {
        let line = "ab ".repeat(400_000);
        for (expression, count) in [("ab", 400_000), ("q*", 0), (r"\d*", 0), (r"ab\b", 400_000)] {
            let mut matcher = matcher(expression);
            let mut lines = Lines::default();
            assert_eq!(lines.feed(line.as_bytes(), 0), Ok(()));
            let (mut jobs, mut hits) = (0, 0);
            loop {
                matcher.left = 4_000_000;
                jobs += 1;
                if lines.search(&mut matcher, |_| {
                    hits += 1;
                    true
                }) {
                    break;
                }
            }
            assert_eq!(hits, count, "{expression}");
            assert!(jobs <= 6, "{expression}: {jobs}");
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
            let mut matcher = matcher("a+");
            let mut lines = Lines::default();
            let mut hits = Vec::new();
            let mut left = text.len();
            // The parts end inside the line end too.
            for part in text.chunks(MOST_LINE / 4 + 1) {
                left -= part.len();
                assert_eq!(lines.feed(part, left), Ok(()));
                let all = lines.search(&mut matcher, |hit| {
                    hits.push((hit.line, hit.column, hit.length as usize));
                    true
                });
                assert!(all);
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

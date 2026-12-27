//! Goes through a text in parts and finds the matches in each line.
//!
//! A line ends as in Pleat: with a line feed, a carriage return, or both. A match
//! never goes over the end of a line. A line that several parts share is looked at as
//! a whole, and the search can stop between two matches and go on later.

use memchr::{memchr2, memrchr};

use crate::matcher::{Costs, Matcher};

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
    /// The lines that were too long.
    pub too_long: Vec<usize>,
    /// Those that were too long for this expression alone.
    pub too_slow: Vec<usize>,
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
    /// Where it ends, and where the next one starts.
    ends: Option<(usize, usize)>,
    candidate: Candidate,
    /// Where in the line the search goes on.
    from: usize,
    /// The start of the last match, and the units of UTF-16 before it.
    last: (usize, usize),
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

    /// Finds the matches in the whole lines, at most about `most` of them. Returns
    /// whether that were all. `hit` says whether it takes more.
    ///
    /// It also stops before a line that costs more than what is left. A line that
    /// costs more than `most_costs` is left out.
    pub fn search(
        &mut self,
        matcher: &mut Matcher,
        mut most: usize,
        most_costs: usize,
        mut hit: impl FnMut(Hit) -> bool,
    ) -> bool {
        let number = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        let text = &self.kept[..self.whole];
        while self.at.start < text.len() {
            let at = &mut self.at;
            let start = at.start;
            let (end, next) = *at.ends.get_or_insert_with(|| line_end(text, start));
            if end - start > MOST_LINE {
                self.too_long.push(self.line + 1);
                at.candidate = Candidate::Unknown;
            } else if match at.candidate {
                Candidate::At(place) => place < next,
                Candidate::Nowhere => false,
                Candidate::Unknown => {
                    let Ok(found) = matcher.candidate(text, start) else {
                        return false;
                    };
                    at.candidate = found.map_or(Candidate::Nowhere, Candidate::At);
                    found.is_some_and(|place| place < next)
                }
            } {
                let content = &text[start..end];
                loop {
                    let (from, to) = match matcher.next(content, at.from) {
                        Ok(Some(found)) => found,
                        Ok(None) => break,
                        Err(Costs(costs)) if costs > most_costs => {
                            self.too_slow.push(self.line + 1);
                            break;
                        }
                        Err(_) => return false,
                    };
                    if most == 0 {
                        return false;
                    }
                    most -= 1;
                    let units = at.last.1 + units(&content[at.last.0..from]);
                    at.last = (from, units);
                    at.from = to;
                    let takes_more = hit(Hit {
                        offset: number(self.offset + start + from),
                        line: number(self.line + 1),
                        column: number(from),
                        shown: number(units + 1),
                        length: number(to - from),
                    });
                    if !takes_more {
                        return true;
                    }
                }
                at.candidate = Candidate::Unknown;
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
            self.kept = self.kept.split_off(length);
            self.checked = self.kept.len();
            self.skips = self.kept.is_empty();
        }
    }
}

/// Where the line at `start` ends, and where the next one starts.
fn line_end(text: &[u8], start: usize) -> (usize, usize) {
    let Some(end) = memchr2(b'\n', b'\r', &text[start..]).map(|end| start + end) else {
        return (text.len(), text.len());
    };
    let is_pair = text[end] == b'\r' && text.get(end + 1) == Some(&b'\n');
    (end, end + 1 + usize::from(is_pair))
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

    /// What is found in parts of this size.
    fn found(expression: &str, text: &[u8], size: usize) -> Vec<Hit> {
        let mut matcher = matcher(expression);
        let mut lines = Lines::default();
        let mut hits = Vec::new();
        let mut left = text.len();
        for part in text.chunks(size) {
            left -= part.len();
            assert_eq!(lines.feed(part, left), Ok(()));
            // One match at a time, each in a new job.
            while !lines.search(&mut matcher, 1, usize::MAX, |hit| {
                hits.push(hit);
                true
            }) {
                matcher.left = usize::MAX;
            }
        }
        hits
    }

    /// The same, when every line is a long one and a job goes over few bytes.
    fn found_far(expression: &str, text: &[u8], most: usize) -> Vec<Hit> {
        let mut matcher = matcher(expression);
        matcher.long = 0;
        let mut lines = Lines::default();
        assert_eq!(lines.feed(text, 0), Ok(()));
        let mut hits = Vec::new();
        for _ in 0..100_000 {
            // For the search of the first line, which cannot stop.
            matcher.left = 64 + text.len() / 4 + most;
            let is_all = lines.search(&mut matcher, usize::MAX, usize::MAX, |hit| {
                hits.push(hit);
                true
            });
            if is_all {
                return hits;
            }
        }
        panic!("{expression} does not end");
    }

    /// The line, the column and the length of each.
    fn places(expression: &str, text: &str) -> Vec<(u32, u32, u32)> {
        let whole = found(expression, text.as_bytes(), text.len());
        for size in 1..=text.len().min(9) {
            let parts = found(expression, text.as_bytes(), size);
            assert_eq!(parts, whole, "{expression} in {size}");
            let far = found_far(expression, text.as_bytes(), size);
            assert_eq!(far, whole, "{expression}, {size} at once");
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
        let mut matcher = matcher("a");
        for (parts, expected) in [
            ([&b"a\xc3"[..], &b"\xa9"[..]], Ok(())),
            ([&b"a\xc3"[..], &b"a"[..]], Err(NoText)),
            ([&b"a\n"[..], &b"\xff"[..]], Err(NoText)),
        ] {
            let mut lines = Lines::default();
            assert_eq!(lines.feed(parts[0], parts[1].len()), Ok(()));
            assert!(lines.search(&mut matcher, 9, usize::MAX, |_| true));
            assert_eq!(lines.feed(parts[1], 0), expected);
        }
    }

    /// What costs too much waits until there is room, or is named if there never is.
    /// All that the fast engine can do goes on.
    #[test]
    fn a_line_that_costs_too_much_is_named_and_the_others_are_searched() {
        let end = "\u{e9} b\n";
        let large = "a".repeat(1_000) + end;
        let text = format!("{large}{end}{}{end}", large.replace('\u{e9}', ""));
        let mut matcher = matcher(r"\bb");
        let mut search = |left, most_costs| {
            let mut lines = Lines::default();
            assert_eq!(lines.feed(text.as_bytes(), 0), Ok(()));
            let mut found = Vec::new();
            matcher.left = left;
            let all = lines.search(&mut matcher, 9, most_costs, |hit| {
                found.push(hit.line);
                true
            });
            (all, found, lines.too_slow, matcher.left < left)
        };
        let all = vec![1, 2, 3, 4];
        assert_eq!(search(1_000_000, 1_000_000), (true, all, vec![], true));
        assert_eq!(search(20_000, 20_000), (true, vec![2, 3, 4], vec![1], true));
        assert_eq!(search(20_000, 1_000_000), (false, vec![], vec![], false));
    }

    /// Both engines find the same, also for an expression with too many states for the
    /// fast one.
    #[test]
    fn the_slow_engine_finds_the_same() {
        let mut state = 1_u32;
        let text: String = (0..60_000)
            .map(|index| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let letter = b"efgx"[(state >> 16) as usize % 4];
                char::from(if index % 101 == 0 { b'\n' } else { letter })
            })
            .collect();
        let mut expected = Vec::new();
        for (line, text) in text.split('\n').enumerate() {
            let mut from = 0;
            // The first `e` or `f` with an `x` 14 characters after it.
            while let Some(start) = (from..text.len().saturating_sub(14)).find(|at| {
                matches!(text.as_bytes()[*at], b'e' | b'f') && text.as_bytes()[at + 14] == b'x'
            }) {
                expected.push((line + 1, start));
                from = start + 15;
            }
        }
        assert!(expected.len() > 100, "{}", expected.len());
        let found = found(r"(e|f).{13}x", text.as_bytes(), text.len());
        let found: Vec<_> = found
            .iter()
            .map(|hit| (hit.line as usize, hit.column as usize))
            .collect();
        assert_eq!(found, expected);
        // The slow one alone finds them too.
        let text = text.as_bytes();
        let mut slow = matcher(r"(e|f).{13}x");
        slow.give_up();
        slow.left = usize::MAX;
        let mut lines = Lines::default();
        assert_eq!(lines.feed(text, 0), Ok(()));
        let mut found = Vec::new();
        assert!(lines.search(&mut slow, usize::MAX, usize::MAX, |hit| {
            found.push((hit.line as usize, hit.column as usize));
            true
        }));
        assert_eq!(found, expected);
        // The fast engine gives up when it has to go through all of the text.
        let mut matcher = matcher(r"(e|f).{13}Q");
        assert_eq!(matcher.candidate(text, 0), Ok(Some(0)));
        assert_eq!(matcher.left, 0);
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
                let all = lines.search(&mut matcher, 9, usize::MAX, |hit| {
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

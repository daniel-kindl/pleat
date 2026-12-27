//! What the user searches for (spec R-032a). Both engines need time in proportion to
//! the text for each expression, but one is much slower, so what it does is counted.

use regex_automata::hybrid::{LazyStateID, dfa, regex as fast};
use regex_automata::nfa::thompson::{self, State, Transition, WhichCaptures, pikevm as slow};
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input, MatchErrorKind, MatchKind};

/// The most bytes of a compiled expression: a larger one would be slow.
const MOST_COMPILED: usize = 1_000_000;

/// What a byte costs in the slow engine, as bytes that are read and have the same
/// fuel: so much, and so much for each place in the expression, since a match can be
/// at each of them.
const COST: usize = 24;
const COST_OF_PLACE: usize = 8;

/// What the fast engine costs: so much for each search, and one for so many bytes.
const COST_OF_SEARCH: usize = 64;
const BYTES_FOR_ONE: usize = 4;
/// Half of a job. A search that could cost more than what is left of it waits for the
/// next job, so that one with many matches in a long line still finds many.
const RESERVE: usize = 2_000_000;
/// In a line with more bytes, the search can stop at each byte and go on in the next
/// job. That takes longer, as much for a byte as to read it.
const LONG: usize = 1_000_000;

/// The fast engine keeps the states that it has met. A new one costs as much as some
/// bytes in the slow engine, so the memory for them is smaller for a large expression.
/// Once it was full, the engine has to get as much from each new state, or it gives up.
const COST_OF_STATE: usize = 3;
const STATES: usize = 60_000_000;
const LEAST_STATES: usize = 30_000;
const MOST_STATES: usize = 500_000;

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
    fast: fast::Regex,
    slow: slow::PikeVM,
    fast_cache: fast::Cache,
    /// Most expressions never need it.
    slow_cache: Option<slow::Cache>,
    /// The fast engine gave up: the slow one does the rest.
    is_slow: bool,
    /// It says something about the ends of the text, of a line or of a word, or the
    /// fast engine gave up, so each line has to be looked at alone.
    by_line: bool,
    /// What a byte costs in the slow engine.
    cost: usize,
    /// The search in a long line that goes on in the next job.
    far: Option<Far>,
    /// A line with more bytes is a long one.
    pub long: usize,
    /// What it may cost until the end of the job.
    pub left: usize,
}

/// The start and the end of a match, if there is one.
type Found = Option<(usize, usize)>;

/// What the slow engine would cost for a line is more than [`Matcher::left`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Costs(pub usize);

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
        let too_large = || "the expression is too large".to_owned();
        let expression = |is_reverse, captures| {
            let limits = thompson::Config::new()
                .nfa_size_limit(Some(MOST_COMPILED))
                .reverse(is_reverse)
                .which_captures(captures);
            let mut compiler = thompson::NFA::compiler();
            let states = compiler.configure(limits).build_from_hir(&parsed);
            states.map_err(|_| too_large())
        };
        let forward = expression(false, WhichCaptures::Implicit)?;
        let backward = expression(true, WhichCaptures::None)?;
        let cost = COST + COST_OF_PLACE * places(&forward);
        let engine = |states, kind| {
            let limits = dfa::Config::new()
                .match_kind(kind)
                .unicode_word_boundary(true)
                .skip_cache_capacity_check(true)
                .cache_capacity((STATES / cost).clamp(LEAST_STATES, MOST_STATES))
                .minimum_cache_clear_count(Some(1))
                .minimum_bytes_per_state(Some(COST_OF_STATE * cost));
            let engine = dfa::DFA::builder().configure(limits).build_from_nfa(states);
            engine.map_err(|_| too_large())
        };
        let fast = fast::Builder::new().build_from_dfas(
            engine(forward.clone(), MatchKind::LeftmostFirst)?,
            engine(backward, MatchKind::All)?,
        );
        Ok(Self {
            fast_cache: fast.create_cache(),
            fast,
            slow: slow::PikeVM::new_from_nfa(forward).map_err(|_| too_large())?,
            slow_cache: None,
            is_slow: false,
            by_line: query.is_expression && looks_at_ends(&query.text),
            cost,
            far: None,
            long: LONG,
            left: usize::MAX,
        })
    }

    /// The first place from `from` on whose line can have a match: no line before it
    /// has one. `text` is whole lines.
    ///
    /// # Errors
    ///
    /// [`Costs`] if nobody looked.
    pub fn candidate(&mut self, text: &[u8], from: usize) -> Result<Option<usize>, Costs> {
        if !self.by_line {
            self.has_left(text.len() - from)?;
            // Of all matches, the end that comes first: none ends in a line before it,
            // also if this match began there.
            let input = Input::new(text).range(from..).earliest(true);
            let cache = self.fast_cache.as_parts_mut().0;
            if let Ok(found) = self.fast.forward().try_search_fwd(cache, &input) {
                // An empty match can be at the end of the line before it.
                let end = found.map(|found| found.offset().saturating_sub(1).max(from));
                self.took(end.unwrap_or(text.len()) - from);
                return Ok(end);
            }
            self.give_up();
        }
        Ok((from < text.len()).then_some(from))
    }

    /// The next match from `from` on in a line without its end, as its start and its
    /// end. One without a character is nothing to show.
    ///
    /// # Errors
    ///
    /// [`Costs`] if nobody looked.
    pub fn next(&mut self, line: &[u8], mut from: usize) -> Result<Found, Costs> {
        while from <= line.len() {
            let Some((start, end)) = self.find(line, from)? else {
                return Ok(None);
            };
            if start < end {
                return Ok(Some((start, end)));
            }
            from = end + 1;
        }
        Ok(None)
    }

    /// The fast engine is of no use here. It had to do much to know that, so the slow
    /// one begins in another job.
    pub const fn give_up(&mut self) {
        self.is_slow = true;
        self.by_line = true;
        self.left = 0;
    }

    /// Whether the fast engine may go over so many bytes.
    fn has_left(&self, bytes: usize) -> Result<(), Costs> {
        let costs = COST_OF_SEARCH + bytes / BYTES_FOR_ONE;
        if costs.min(RESERVE) > self.left {
            return Err(Costs(0));
        }
        Ok(())
    }

    /// The fast engine went over so many bytes.
    const fn took(&mut self, bytes: usize) {
        let costs = COST_OF_SEARCH + bytes / BYTES_FOR_ONE;
        self.left = self.left.saturating_sub(costs);
    }

    fn find(&mut self, line: &[u8], from: usize) -> Result<Found, Costs> {
        let input = Input::new(line).range(from..);
        if !self.is_slow {
            match self.find_fast(line, &input)? {
                Ok(found) => return Ok(found),
                // It knows the ends of words in ASCII alone, but the next line may be.
                Err(MatchErrorKind::Quit { .. }) => {}
                Err(_) => self.give_up(),
            }
        }
        let costs = (line.len() - from) * self.cost;
        if costs > self.left {
            return Err(Costs(costs));
        }
        let slow = &self.slow;
        let cache = self.slow_cache.get_or_insert_with(|| slow.create_cache());
        let found = slow.find(cache, input);
        let seen = found.map_or(line.len(), |found| found.end());
        self.left -= (seen - from) * self.cost;
        Ok(found.map(|found| (found.start(), found.end())))
    }

    /// Goes on to the end of a match, and then back to its start, as the engine does it
    /// itself in one search. The inner error is why it gave up.
    fn find_fast(
        &mut self,
        line: &[u8],
        input: &Input,
    ) -> Result<Result<Found, MatchErrorKind>, Costs> {
        if line.len() - input.start() > self.long {
            return self.find_far(line, input.start());
        }
        self.has_left(line.len() - input.start())?;
        Ok(match self.fast.try_search(&mut self.fast_cache, input) {
            Ok(found) => {
                let found = found.map(|found| (found.start(), found.end()));
                let (length, end) =
                    found.map_or((0, line.len()), |(start, end)| (end - start, end));
                self.took(end - input.start());
                // Each byte of it can end or begin a match, which takes longer.
                self.left = self.left.saturating_sub(length);
                Ok(found)
            }
            Err(error) => Err(error.kind().clone()),
        })
    }

    /// The same in a long line, over several jobs.
    fn find_far(
        &mut self,
        line: &[u8],
        from: usize,
    ) -> Result<Result<Found, MatchErrorKind>, Costs> {
        let (forward, backward) = self.fast_cache.as_parts_mut();
        let there = Input::new(line).range(from..);
        let mut far = match self.far.take() {
            Some(far) => far,
            None => match self.fast.forward().start_state_forward(forward, &there) {
                Ok(state) => Far::from(state, from),
                Err(error) => return Ok(Err(error.kind().clone())),
            },
        };
        loop {
            let result = if let Some(end) = far.end {
                far.go_back(
                    self.fast.reverse(),
                    backward,
                    &line[..end],
                    from,
                    &mut self.left,
                )
            } else {
                far.go(self.fast.forward(), forward, line, &mut self.left)
            };
            match result {
                Err(why) => return Ok(Err(why)),
                Ok(false) => {
                    self.far = Some(far);
                    return Err(Costs(0));
                }
                Ok(true) => {}
            }
            let Some(last) = far.last else {
                return Ok(Ok(None));
            };
            if let Some(end) = far.end {
                return Ok(Ok(Some((last, end))));
            }
            let back = Input::new(line).range(from..last).anchored(Anchored::Yes);
            far = match self.fast.reverse().start_state_reverse(backward, &back) {
                Ok(state) => Far {
                    end: Some(last),
                    last: Some(last),
                    ..Far::from(state, last)
                },
                Err(error) => return Ok(Err(error.kind().clone())),
            };
        }
    }
}

/// Where the fast engine is in a long line.
#[derive(Clone, Copy, Debug)]
struct Far {
    state: LazyStateID,
    at: usize,
    /// Where the match ends that it found last, or begins.
    last: Option<usize>,
    /// The end of the match, on the way back to its start.
    end: Option<usize>,
}

impl Far {
    const fn from(state: LazyStateID, at: usize) -> Self {
        Self {
            state,
            at,
            last: None,
            end: None,
        }
    }

    /// Goes on in `line` until the match is known, or `left` is used up: then false.
    fn go(
        &mut self,
        engine: &dfa::DFA,
        cache: &mut dfa::Cache,
        line: &[u8],
        left: &mut usize,
    ) -> Result<bool, MatchErrorKind> {
        let stop = line.len().min(self.at.saturating_add(*left));
        *left -= stop - self.at;
        while self.at < stop {
            // The state after a byte says whether a match ended before it.
            if self.step(engine, cache, line[self.at], self.at)? {
                return Ok(true);
            }
            self.at += 1;
        }
        if self.at < line.len() {
            return Ok(false);
        }
        self.end_of_line(engine, cache, line.len())?;
        Ok(true)
    }

    /// The same from the end of `line` back to `from`.
    fn go_back(
        &mut self,
        engine: &dfa::DFA,
        cache: &mut dfa::Cache,
        line: &[u8],
        from: usize,
        left: &mut usize,
    ) -> Result<bool, MatchErrorKind> {
        let stop = from.max(self.at.saturating_sub(*left));
        *left -= self.at - stop;
        while self.at > stop {
            if self.step(engine, cache, line[self.at - 1], self.at)? {
                return Ok(true);
            }
            self.at -= 1;
        }
        if self.at > from {
            return Ok(false);
        }
        if from > 0 {
            self.step(engine, cache, line[from - 1], from)?;
        } else {
            self.end_of_line(engine, cache, 0)?;
        }
        Ok(true)
    }

    /// Takes the next byte. Returns whether no match can follow. A match that ends, or
    /// on the way back begins, before this byte is at `place`.
    fn step(
        &mut self,
        engine: &dfa::DFA,
        cache: &mut dfa::Cache,
        byte: u8,
        place: usize,
    ) -> Result<bool, MatchErrorKind> {
        let next = engine.next_state(cache, self.state, byte);
        self.state = next.map_err(|_| MatchErrorKind::GaveUp { offset: place })?;
        if !self.state.is_tagged() {
            return Ok(false);
        }
        if self.state.is_quit() {
            return Err(MatchErrorKind::Quit {
                byte,
                offset: place,
            });
        }
        if self.state.is_match() {
            self.last = Some(place);
        }
        Ok(self.state.is_dead())
    }

    fn end_of_line(
        &mut self,
        engine: &dfa::DFA,
        cache: &mut dfa::Cache,
        place: usize,
    ) -> Result<(), MatchErrorKind> {
        let next = engine.next_eoi_state(cache, self.state);
        self.state = next.map_err(|_| MatchErrorKind::GaveUp { offset: place })?;
        if self.state.is_match() {
            self.last = Some(place);
        }
        Ok(())
    }
}

/// How many states of the expression are between two characters. The others, which wait
/// for the rest of a character, are many in a class like `\w`, but a match is in few.
fn places(expression: &thompson::NFA) -> usize {
    let begins = |part: &Transition| part.start < 0x80 || part.end >= 0xC0;
    let is_place = |state: &&State| match state {
        State::ByteRange { trans } => begins(trans),
        State::Sparse(parts) => parts.transitions.iter().any(begins),
        State::Fail | State::Match { .. } => false,
        _ => true,
    };
    expression.states().iter().filter(is_place).count()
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

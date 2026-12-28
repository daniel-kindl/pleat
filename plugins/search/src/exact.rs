//! Finds the place of each match in one line. It goes through the line once with all
//! the places in the expression where a match can be ("Pike's algorithm"), so it can
//! stop at each byte and go on in another job.
//!
//! The interpreter takes the fuel for a whole round of a loop, also for the branches that
//! the round does not take. So what a loop seldom does, or does only for some states, is
//! in functions that the compiler keeps apart (`inline(never)`), here and in the other
//! modules of the search.

use regex_automata::nfa::thompson::{NFA, State};
use regex_automata::util::look::Look;
use regex_automata::util::primitives::StateID;

use crate::matcher::{Found, Later, take};

/// What each state of the expression costs at a place, what a look at the characters
/// beside the place costs more, and how many bytes cost one that can begin no match.
const COST_OF_STATE: usize = 2;
const COST_OF_LOOK: usize = 8;
const BYTES_FOR_ONE: usize = 8;
/// So many ranges of bytes, of the many in a class like `\w`, cost one.
const RANGES_FOR_ONE: usize = 8;

/// See the module.
#[derive(Debug)]
pub struct Exact {
    expression: NFA,
    /// Whether a match that is not empty can begin with this byte.
    begins: Vec<bool>,
    /// The threads at the place, the one that wins first, and those at the next one.
    now: Vec<Thread>,
    next: Vec<Thread>,
    /// The round in which a state of the expression was met last. Each place has one.
    met: Vec<u32>,
    round: u32,
    /// The states that wait while threads are added.
    waits: Vec<StateID>,
    /// The search that goes on.
    search: Option<Search>,
}

/// One place in the expression, with the start of its match.
#[derive(Clone, Copy, Debug)]
struct Thread {
    state: StateID,
    start: usize,
}

#[derive(Clone, Copy, Debug)]
struct Search {
    at: usize,
    /// The best match so far. Only the threads before it go on.
    found: Found,
}

impl Exact {
    pub fn new(expression: NFA) -> Self {
        let mut exact = Self {
            begins: Vec::new(),
            now: Vec::new(),
            next: Vec::new(),
            met: vec![0; expression.states().len()],
            round: 0,
            waits: Vec::new(),
            search: None,
            expression,
        };
        exact.begins = exact.beginnings();
        exact
    }

    /// The bytes with which a match can begin, whatever stands beside it.
    fn beginnings(&self) -> Vec<bool> {
        let states = self.expression.states();
        let mut is_met = vec![false; states.len()];
        let mut waits = vec![self.expression.start_anchored()];
        let mut begins = vec![false; 256];
        while let Some(state) = waits.pop() {
            if std::mem::replace(&mut is_met[state.as_usize()], true) {
                continue;
            }
            match &states[state.as_usize()] {
                State::Look { next, .. } | State::Capture { next, .. } => waits.push(*next),
                State::Union { alternates } => waits.extend(alternates),
                State::BinaryUnion { alt1, alt2 } => waits.extend([*alt1, *alt2]),
                state => {
                    for (byte, begins) in (0..=u8::MAX).zip(&mut begins) {
                        *begins |= follow(state, byte).is_some();
                    }
                }
            }
        }
        begins
    }

    /// The next match from `from` on that is not empty, as its start and its end. It
    /// takes what it costs from `left`.
    ///
    /// # Errors
    ///
    /// [`Later`] if `left` is used up. The next call, with the same line, goes on.
    #[inline(never)]
    pub fn find(&mut self, line: &[u8], from: usize, left: &mut usize) -> Result<Found, Later> {
        let mut search = self.search.take().unwrap_or(Search {
            at: from,
            found: None,
        });
        loop {
            if self.now.is_empty() {
                match search.found.take() {
                    Some((start, end)) if start < end => return Ok(Some((start, end))),
                    Some((_, end)) => search.at = end + 1,
                    None => {}
                }
                if search.at >= line.len() {
                    return Ok(None);
                }
            }
            if *left == 0 {
                self.search = Some(search);
                return Err(Later);
            }
            if self.now.is_empty() {
                let most = left.saturating_mul(BYTES_FOR_ONE);
                let rest = &line[search.at..];
                let rest = &rest[..rest.len().min(most)];
                let begin = rest.iter().position(|byte| self.begins[usize::from(*byte)]);
                let skipped = begin.unwrap_or(rest.len());
                search.at += skipped;
                take(left, skipped / BYTES_FOR_ONE + 1);
                if begin.is_none() {
                    continue;
                }
                self.begin_round();
            }
            self.step(line, &mut search, left);
        }
    }

    /// Takes the byte at the place of the search, or the end of the line.
    #[inline(never)]
    fn step(&mut self, line: &[u8], search: &mut Search, left: &mut usize) {
        let at = search.at;
        let byte = line.get(at).copied();
        let mut now = std::mem::take(&mut self.now);
        let mut next = std::mem::take(&mut self.next);
        // The start that comes last wins last, and none after a match.
        if search.found.is_none() && byte.is_some_and(|byte| self.begins[usize::from(byte)]) {
            let start = self.expression.start_anchored();
            let thread = Thread {
                state: start,
                start: at,
            };
            self.add(&mut now, thread, (line, at), left);
        }
        self.begin_round();
        take(left, COST_OF_STATE * (now.len() + 1));
        for thread in now.drain(..) {
            let state = self.expression.state(thread.state);
            if let State::Sparse(parts) = state {
                take(left, parts.transitions.len() / RANGES_FOR_ONE);
            }
            if matches!(state, State::Match { .. }) {
                search.found = Some((thread.start, at));
                break;
            }
            if let Some(state) = byte.and_then(|byte| follow(state, byte)) {
                let thread = Thread { state, ..thread };
                self.add(&mut next, thread, (line, at + 1), left);
            }
        }
        self.now = next;
        self.next = now;
        search.at += 1;
    }

    /// Adds the states that follow without a character, in the order in which they win.
    #[inline(never)]
    fn add(
        &mut self,
        threads: &mut Vec<Thread>,
        thread: Thread,
        (line, at): (&[u8], usize),
        left: &mut usize,
    ) {
        let mut costs = 0;
        let mut first = Some(thread.state);
        while let Some(state) = first.take().or_else(|| self.waits.pop()) {
            costs += COST_OF_STATE;
            let met = &mut self.met[state.as_usize()];
            if std::mem::replace(met, self.round) == self.round {
                continue;
            }
            match self.expression.state(state) {
                State::Look { look, next } => {
                    costs += COST_OF_LOOK;
                    if self.is_there(*look, line, at) {
                        first = Some(*next);
                    }
                }
                State::Union { alternates } => self.waits.extend(alternates.iter().rev()),
                State::BinaryUnion { alt1, alt2 } => {
                    self.waits.push(*alt2);
                    first = Some(*alt1);
                }
                State::Capture { next, .. } => first = Some(*next),
                State::Fail => {}
                _ => threads.push(Thread { state, ..thread }),
            }
        }
        take(left, costs);
    }

    #[inline(never)]
    fn is_there(&self, look: Look, line: &[u8], at: usize) -> bool {
        self.expression.look_matcher().matches(look, line, at)
    }

    fn begin_round(&mut self) {
        if self.round == u32::MAX {
            self.forget_rounds();
        }
        self.round += 1;
    }

    #[cold]
    #[inline(never)]
    fn forget_rounds(&mut self) {
        self.met.fill(0);
        self.round = 0;
    }
}

/// The state after this byte.
fn follow(state: &State, byte: u8) -> Option<StateID> {
    match state {
        State::ByteRange { trans } => trans.matches_byte(byte).then_some(trans.next),
        State::Sparse(parts) => parts.matches_byte(byte),
        State::Dense(parts) => parts.matches_byte(byte),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use regex_automata::Input;
    use regex_automata::nfa::thompson::NFA;
    use regex_automata::nfa::thompson::pikevm::PikeVM;

    use super::Exact;
    use crate::matcher::{Found, Later};

    /// Each match that is not empty, as the engine of the library finds it.
    fn expected(expression: &NFA, line: &str) -> Vec<(usize, usize)> {
        let engine = PikeVM::new_from_nfa(expression.clone());
        let engine = engine.unwrap_or_else(|error| panic!("{error}"));
        let mut cache = engine.create_cache();
        let mut found = Vec::new();
        let mut from = 0;
        while from <= line.len() {
            let Some(next) = engine.find(&mut cache, Input::new(line).range(from..)) else {
                break;
            };
            from = next.end();
            if next.is_empty() {
                from += 1;
            } else {
                found.push((next.start(), next.end()));
            }
        }
        found
    }

    /// The same with this engine, which stops each time after `left`.
    fn found(expression: &NFA, line: &str, left: usize) -> Vec<(usize, usize)> {
        let mut engine = Exact::new(expression.clone());
        let mut found = Vec::new();
        let mut from = 0;
        for _ in 0..1_000_000 {
            match engine.find(line.as_bytes(), from, &mut { left }) {
                Ok(Some(next)) => {
                    found.push(next);
                    from = next.1;
                }
                Ok(None) => return found,
                Err(Later) => {}
            }
        }
        panic!("no end");
    }

    #[test]
    fn it_finds_what_the_library_finds() {
        let mut state = 7_u32;
        let mut random = |count: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as usize % count
        };
        let mut lines = vec![String::new(), "a".to_owned()];
        let letters = ["a", "b", "ab", "x", " ", "\u{e9}", "\u{1f600}", "_", "-"];
        for length in 1..60 {
            lines.push((0..length).map(|_| letters[random(9)]).collect());
        }
        let mut count = 0;
        for expression in [
            "a",
            "ab|a",
            "a|ab",
            "a*",
            "a*?",
            "a+?b",
            "(a|ab)(c|bcd)?",
            "(|a)",
            "(a|)",
            "(|a)+",
            "a.*b|a",
            "a.*?b",
            "(?:a.*x|)",
            r"\b",
            r"\bab?\b",
            r"\B.",
            r"\b\w+\b",
            r"\w+\s\w+",
            "^a.",
            "^",
            "$",
            ".$",
            "(^a|b$)",
            r"\Aa*",
            r"b*\z",
            "(?i)AB",
            "[^a]+",
            "(a*)*b",
            "(a*b*)*",
            "(a|b|ab)*?x",
            ".",
            ".{3}",
            "(.a){2,}?",
            r"\<a",
            r"b\>",
            "x{0}",
            "[a&&b]",
            "\u{e9}+",
            ".*",
            "a??b",
            "(b|a??)x",
            r"(?-u:\b)a",
            "a{2,4}|b{3}",
            "(?:)|a",
        ] {
            let compiled = NFA::new(expression).unwrap_or_else(|error| panic!("{error}"));
            for line in &lines {
                let expected = expected(&compiled, line);
                count += expected.len();
                for left in [1, 7, usize::MAX] {
                    let found = found(&compiled, line, left);
                    assert_eq!(found, expected, "{expression} in {line:?} with {left}");
                }
            }
        }
        assert!(count > 10_000, "{count}");
    }

    #[test]
    fn a_round_with_a_large_number_is_followed_by_the_first() {
        let expression = NFA::new("a+b").unwrap_or_else(|error| panic!("{error}"));
        let mut engine = Exact::new(expression);
        engine.round = u32::MAX - 2;
        let found: Result<Found, _> = engine.find(b"xaaaaab", 0, &mut 1_000);
        assert_eq!(found, Ok(Some((1, 7))));
        assert!(engine.round < 10);
    }

    /// Bytes that begin no match, also if an empty one is there, cost little.
    #[test]
    fn it_skips_what_begins_no_match() {
        let line = "x".repeat(80_000);
        for expression in ["q*", r"\d*", "needle", r"\bq"] {
            let expression = NFA::new(expression).unwrap_or_else(|error| panic!("{error}"));
            let mut left = 10_100;
            let mut engine = Exact::new(expression);
            assert_eq!(engine.find(line.as_bytes(), 0, &mut left), Ok(None));
        }
    }
}

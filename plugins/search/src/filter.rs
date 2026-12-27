//! Finds fast which text has a match, but not where it begins. The engine keeps the
//! states that it has met, and each new one costs as much as many bytes.

use regex_automata::Input;
use regex_automata::hybrid::{LazyStateID, dfa};
use regex_automata::nfa::thompson::{NFA, State, Transition};

use crate::matcher::take;

/// So many bytes cost one, and a new search costs this.
const BYTES_FOR_ONE: usize = 4;
const COST_OF_SEARCH: usize = 8;
/// What a new state costs, and how much more for each place in the expression where a
/// match can be.
const COST_OF_STATE: usize = 24;
const COST_OF_PLACE: usize = 8;

/// The bytes of memory for the states.
const MEMORY: usize = 500_000;

/// After so many new states, each has to serve for so many bytes. Otherwise the exact
/// engine alone is faster.
const FIRST_STATES: usize = 500;
const BYTES_OF_STATE: usize = 8;

/// See the module.
#[derive(Debug)]
pub struct Filter {
    engine: dfa::DFA,
    cache: dfa::Cache,
    /// What a new state costs.
    cost: usize,
    /// How many states it made, and the bytes that it went over.
    states: usize,
    bytes: usize,
    /// The state and the place of the search that goes on.
    search: Option<(LazyStateID, usize)>,
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// The next call goes on.
    Later,
    /// It cannot search this text: it knows the ends of words in ASCII alone.
    Unknown,
    /// It needs too many states for this expression.
    TooSlow,
}

impl Filter {
    /// None if the expression is too large.
    pub fn new(expression: NFA) -> Option<Self> {
        let cost = COST_OF_STATE + COST_OF_PLACE * places(&expression);
        let limits = dfa::Config::new()
            .unicode_word_boundary(true)
            .skip_cache_capacity_check(true)
            .cache_capacity(MEMORY);
        let engine = dfa::DFA::builder()
            .configure(limits)
            .build_from_nfa(expression)
            .ok()?;
        Some(Self {
            cache: engine.create_cache(),
            engine,
            cost,
            states: 0,
            bytes: 0,
            search: None,
        })
    }

    /// Where the match ends that ends first of all from `from` on, if there is one. It
    /// takes what it costs from `left`.
    #[inline(never)]
    pub fn find(
        &mut self,
        text: &[u8],
        from: usize,
        left: &mut usize,
    ) -> Result<Option<usize>, NoAnswer> {
        let (mut state, mut at) = if let Some(search) = self.search.take() {
            search
        } else {
            take(left, COST_OF_SEARCH);
            let input = Input::new(text).range(from..);
            let state = self.engine.start_state_forward(&mut self.cache, &input);
            (state.map_err(|_| NoAnswer::Unknown)?, from)
        };
        loop {
            if state.is_dead() {
                return Ok(None);
            }
            if state.is_match() {
                // The state after a byte says whether a match ended before it.
                return Ok(Some(at - 1));
            }
            if state.is_tagged() {
                return Err(NoAnswer::Unknown);
            }
            let begin = at;
            let stop = text
                .len()
                .min(at.saturating_add(left.saturating_mul(BYTES_FOR_ONE)));
            let mut next = state;
            while at < stop {
                next = self
                    .engine
                    .next_state_untagged(&self.cache, state, text[at]);
                if next.is_tagged() {
                    break;
                }
                state = next;
                at += 1;
            }
            self.bytes += at - begin;
            take(left, (at - begin) / BYTES_FOR_ONE + 1);
            if at == text.len() {
                let end = self.engine.next_eoi_state(&mut self.cache, state);
                let end = end.map_err(|_| NoAnswer::TooSlow)?;
                return Ok(end.is_match().then_some(at));
            }
            if at == stop {
                self.search = Some((state, at));
                return Err(NoAnswer::Later);
            }
            if next.is_unknown() {
                next = self.make(state, text[at], left)?;
            }
            state = next;
            at += 1;
        }
    }

    /// Makes the state that follows `state` with this byte.
    #[inline(never)]
    fn make(
        &mut self,
        state: LazyStateID,
        byte: u8,
        left: &mut usize,
    ) -> Result<LazyStateID, NoAnswer> {
        self.states += 1;
        take(left, self.cost);
        if self.states > FIRST_STATES && self.states * BYTES_OF_STATE > self.bytes {
            return Err(NoAnswer::TooSlow);
        }
        let made = self.engine.next_state(&mut self.cache, state, byte);
        made.map_err(|_| NoAnswer::TooSlow)
    }
}

/// How many states of the expression are between two characters. The others, which wait
/// for the rest of a character, are many in a class like `\w`, but a match is in few.
fn places(expression: &NFA) -> usize {
    let begins = |part: &Transition| part.start < 0x80 || part.end >= 0xC0;
    let is_place = |state: &&State| match state {
        State::ByteRange { trans } => begins(trans),
        State::Sparse(parts) => parts.transitions.iter().any(begins),
        State::Fail | State::Match { .. } => false,
        _ => true,
    };
    expression.states().iter().filter(is_place).count()
}

#[cfg(test)]
mod tests {
    use regex_automata::nfa::thompson::NFA;

    use super::{Filter, NoAnswer};

    fn filter(expression: &str) -> Filter {
        let expression = NFA::new(expression).unwrap_or_else(|error| panic!("{error}"));
        Filter::new(expression).unwrap_or_else(|| panic!("too large"))
    }

    #[test]
    fn it_finds_the_first_end_also_in_parts() {
        for (expression, text, from, expected) in [
            ("ab", "xxabab", 0, Ok(Some(4))),
            ("ab", "xxabab", 3, Ok(Some(6))),
            ("ab", "xxabab", 5, Ok(None)),
            ("a.*b|c", "a c b", 0, Ok(Some(3))),
            ("a*", "xa", 0, Ok(Some(0))),
            ("^a", "xa", 1, Ok(None)),
            (r"\bab", "x ab", 0, Ok(Some(4))),
            (r"\bab", "x \u{e9} ab", 0, Err(NoAnswer::Unknown)),
            (r"\bab", "\u{e9}ab", 2, Err(NoAnswer::Unknown)),
            ("[a&&b]", "ab", 0, Ok(None)),
            ("b", "", 0, Ok(None)),
        ] {
            for left in [1, 2, 9_999] {
                let mut filter = filter(expression);
                let found = loop {
                    let found = filter.find(text.as_bytes(), from, &mut { left });
                    if found != Err(NoAnswer::Later) {
                        break found;
                    }
                };
                assert_eq!(found, expected, "{expression} in {text}");
                // The next search begins anew.
                let again = filter.find(text.as_bytes(), from, &mut 9_999);
                assert_eq!(again, expected, "{expression} in {text}");
            }
        }
    }

    #[test]
    fn it_gives_up_when_it_needs_too_many_states() {
        let mut state = 1_u32;
        let text: Vec<u8> = (0..60_000)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                b"efgx"[(state >> 16) as usize % 4]
            })
            .collect();
        let find = |expression| filter(expression).find(&text, 0, &mut { usize::MAX });
        assert_eq!(find(r"(e|f).{13}Q"), Err(NoAnswer::TooSlow));
        assert_eq!(find(r"(e|f).{2}Q"), Ok(None));
    }
}

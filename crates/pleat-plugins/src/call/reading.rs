//! Reads that hang in the system, as on a network drive (section 11.12). No
//! program can end one, so its thread is lost until the system answers.

use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};

use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use super::Answer;

/// From how many reads on that hang Pleat begins no other one.
const MOST_HUNG: isize = 2;

/// How many reads of the process hang.
static HUNG: Hung = Hung(AtomicIsize::new(0));

#[derive(Debug)]
struct Hung(AtomicIsize);

const IDLE: u8 = 0;
const READS: u8 = 1;
/// It reads, and nobody waits for the call any more.
const GIVEN_UP: u8 = 2;

/// Whether a call reads now.
#[derive(Clone, Debug)]
pub struct Reading {
    state: Arc<AtomicU8>,
    hung: &'static Hung,
}

impl Default for Reading {
    fn default() -> Self {
        Self::among(&HUNG)
    }
}

impl Reading {
    fn among(hung: &'static Hung) -> Self {
        let state = Arc::default();
        Self { state, hung }
    }

    /// The call reads until the result is dropped, unless too many reads hang.
    pub(super) fn begin(&self) -> Answer<Reads> {
        if self.hung.0.load(Ordering::Relaxed) >= MOST_HUNG {
            return Err(Refusal::new(
                Status::Internal,
                strings::reason::READS_HANG.to_owned(),
            ));
        }
        self.state.store(READS, Ordering::Relaxed);
        Ok(Reads(self.clone()))
    }

    /// Nobody waits for the call any more. If it reads, that read hangs.
    pub fn give_up(&self) {
        let (from, order) = (READS, Ordering::Relaxed);
        let reads = self.state.compare_exchange(from, GIVEN_UP, order, order);
        if reads.is_ok() {
            self.hung.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// See [`Reading::begin`].
#[derive(Debug)]
pub(super) struct Reads(Reading);

impl Drop for Reads {
    fn drop(&mut self) {
        if self.0.state.swap(IDLE, Ordering::Relaxed) == GIVEN_UP {
            self.0.hung.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use pleat_plugin_api::Status;

    use super::{Hung, Reading};

    #[test]
    fn no_read_begins_while_two_hang() {
        static HUNG: Hung = Hung(AtomicIsize::new(0));
        let calls = [(); 3].map(|()| Reading::among(&HUNG));
        // One that does not read does not hang.
        calls[2].give_up();
        let begin = |place: usize| calls[place].begin().map_err(|refusal| refusal.status());
        let first = begin(0);
        let second = begin(1);
        assert!(first.is_ok() && second.is_ok());
        calls[0].give_up();
        calls[0].give_up();
        assert!(begin(2).is_ok());
        calls[1].give_up();
        assert_eq!(begin(2).err(), Some(Status::Internal));
        // The system answers one of them.
        drop(first);
        assert!(begin(2).is_ok());
        drop(second);
        assert!(begin(2).is_ok());
    }

    #[test]
    fn a_call_that_is_given_up_while_it_reads_counts_as_hung() {
        static HUNG: Hung = Hung(AtomicIsize::new(0));
        let mut call = crate::call::tests::call("abc");
        call.reading = Reading::among(&HUNG);
        let of_call = call.reading();
        let reads = call.reading.begin();
        assert!(reads.is_ok());
        of_call.give_up();
        assert_eq!(HUNG.0.load(Ordering::Relaxed), 1);
        drop(reads);
        assert_eq!(HUNG.0.load(Ordering::Relaxed), 0);
    }
}

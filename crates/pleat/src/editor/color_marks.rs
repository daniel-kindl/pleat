//! The places in a text from which its highlighter can go on (plan increment
//! 13a1; `docs/abi/v1.md`, section 11.10). So a jump into a long text and an edit
//! there need not have all of it read again.

use pleat_plugins::Mark;

/// How far two marks are from each other, at least, so that a highlighter that
/// leaves many takes no more room than a part of the text.
pub(super) const SPACING: usize = 16_384;

/// The marks of one text and one highlighter.
#[derive(Debug, Default)]
pub(super) struct Marks {
    /// Sorted, and apart from each other.
    all: Vec<Mark>,
    /// Where the highlighter goes on that has not reached its part. It can be
    /// close to another one.
    next: Option<Mark>,
}

impl Marks {
    /// The last one at or before `start`.
    pub(super) fn before(&self, start: usize) -> Option<&Mark> {
        let place = self.all.partition_point(|mark| mark.offset <= start);
        let next = self.next.iter().filter(|mark| mark.offset <= start);
        let known = self.all[..place].last().into_iter().chain(next);
        known.max_by_key(|mark| mark.offset)
    }

    /// Forgets those that an edit made wrong: the text changed from `first` on.
    pub(super) fn follow_change(&mut self, first: usize) {
        self.all.retain(|mark| mark.seen <= first);
        self.next.take_if(|mark| mark.seen > first);
    }

    /// Adds the marks of an answer about the part at `start`, sorted, unless
    /// there is one less than `spacing` before.
    pub(super) fn add(&mut self, marks: &[Mark], start: usize, spacing: usize) {
        self.next = marks.iter().rfind(|mark| mark.offset <= start).cloned();
        for mark in marks {
            let offset = mark.offset;
            let place = self.all.partition_point(|other| other.offset < offset);
            let before = self.all[..place].last().map_or(0, |other| other.offset);
            if offset - before < spacing {
                continue;
            }
            // It takes the place of those that follow too closely.
            let mut close = self.all[place..].iter();
            let close = close.position(|other| other.offset - offset >= spacing);
            let end = close.map_or(self.all.len(), |close| place + close);
            self.all.splice(place..end, [mark.clone()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugins::Mark;

    use super::Marks;

    fn marks(places: &[(usize, usize)]) -> Vec<Mark> {
        let marks = places.iter().map(|(offset, seen)| Mark {
            offset: *offset,
            seen: *seen,
            state: String::new(),
        });
        marks.collect()
    }

    fn places(marks: &Marks) -> Vec<usize> {
        marks.all.iter().map(|mark| mark.offset).collect()
    }

    #[test]
    fn marks_stay_apart() {
        let mut kept = Marks::default();
        kept.add(&marks(&[(9, 9), (10, 10), (19, 19), (20, 20)]), 99, 10);
        assert_eq!(places(&kept), [10, 20]);
        kept.add(&marks(&[(55, 55)]), 99, 10);
        kept.add(&marks(&[(31, 31), (46, 46)]), 99, 10);
        assert_eq!(places(&kept), [10, 20, 31, 46]);
        // The same place again has another state.
        kept.add(&marks(&[(31, 99)]), 99, 10);
        kept.follow_change(98);
        assert_eq!(places(&kept), [10, 20, 46]);
    }

    #[test]
    fn the_last_mark_before_the_part_is_there_for_the_next_question() {
        let mut kept = Marks::default();
        assert_eq!(kept.before(9), None);
        kept.add(&marks(&[(10, 10), (12, 13), (30, 30)]), 25, 10);
        let before = |kept: &Marks, start| kept.before(start).map(|mark| mark.offset);
        assert_eq!(before(&kept, 25), Some(12));
        assert_eq!(before(&kept, 11), Some(10));
        assert_eq!(before(&kept, 30), Some(30));
        // It has seen what changed, and the one before it has not.
        kept.follow_change(12);
        assert_eq!(before(&kept, 25), Some(10));
        kept.add(&marks(&[(12, 13)]), 25, 10);
        kept.add(&[], 25, 10);
        assert_eq!(before(&kept, 25), Some(10));
    }
}

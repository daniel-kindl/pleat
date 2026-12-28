//! Seeded damage to a valid input, for the tests of what reads a text or a
//! payload (spec R-044, AC-044).

use crate::SplitMix64;

/// The most bytes that one change removes, repeats or moves.
const LONGEST_RUN: usize = 64;
/// Bytes at the ends of a range, of ASCII and of a sign.
const ENDS: [u8; 6] = [0, 1, 0x7f, 0x80, 0xfe, 0xff];

/// Makes damaged copies of an input. A seed gives the same ones each time.
pub struct Damage<'a> {
    random: SplitMix64,
    /// What a change can put into the input.
    parts: &'a [&'a str],
}

impl<'a> Damage<'a> {
    /// The changes of `seed`, with `parts` to put into the input.
    #[must_use]
    pub const fn new(seed: u64, parts: &'a [&'a str]) -> Self {
        Self {
            random: SplitMix64(seed),
            parts,
        }
    }

    /// `source` after 1 to 6 changes, which can also make it no UTF-8.
    pub fn bytes(&mut self, source: &[u8]) -> Vec<u8> {
        let mut bytes = source.to_vec();
        for _ in 0..=self.below(6) {
            if self.below(2) == 0 {
                self.change_byte(&mut bytes);
            } else {
                self.change_run(&mut bytes);
            }
        }
        bytes
    }

    /// `source` after 1 to 6 changes between its characters.
    pub fn text(&mut self, source: &str) -> String {
        let mut bytes = source.as_bytes().to_vec();
        for _ in 0..=self.below(6) {
            self.change_run(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// A value in `0..bound`, or 0.
    pub fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.random.below(bound.max(1) as u64)).unwrap_or(0)
    }

    fn change_byte(&mut self, bytes: &mut [u8]) {
        let at = self.below(bytes.len());
        match self.below(3) {
            0 => {
                if let Some(byte) = bytes.get_mut(at) {
                    *byte ^= 1 << self.below(8);
                }
            }
            1 => {
                if let Some(byte) = bytes.get_mut(at) {
                    *byte = ENDS[self.below(ENDS.len())];
                }
            }
            // A number of a record: a small one, or one near the length.
            _ => {
                let near = [0, bytes.len(), usize::MAX - 8];
                let value = near[self.below(near.len())] + self.below(9);
                let word = value.to_le_bytes();
                if let Some(place) = bytes.get_mut(at / 4 * 4..at / 4 * 4 + 4) {
                    place.copy_from_slice(&word[..4]);
                }
            }
        }
    }

    /// Changes whole characters only, if the bytes are UTF-8.
    fn change_run(&mut self, bytes: &mut Vec<u8>) {
        let start = self.place(bytes, 0, bytes.len());
        let end = self.place(bytes, start, bytes.len().min(start + LONGEST_RUN));
        let run = bytes[start..end].to_vec();
        match self.below(8) {
            0 => bytes.truncate(start),
            1 | 2 => drop(bytes.drain(start..end)),
            3 => drop(bytes.splice(end..end, run.repeat(1 + self.below(8)))),
            4 => {
                let to = self.place(bytes, 0, bytes.len());
                bytes.splice(to..to, run);
            }
            _ => {
                let part = self.parts.get(self.below(self.parts.len()));
                bytes.splice(start..start, part.unwrap_or(&"").bytes());
            }
        }
    }

    /// A place from `start` to `end` that is not inside a character.
    fn place(&mut self, bytes: &[u8], start: usize, end: usize) -> usize {
        let at = start + self.below(end - start + 1);
        let inside = |at: &usize| bytes.get(*at).is_some_and(|byte| byte & 0xc0 == 0x80);
        (at..=bytes.len())
            .find(|at| !inside(at))
            .unwrap_or(bytes.len())
    }
}

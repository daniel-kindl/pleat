//! What a search found, as numbers: up to a million results have to fit the memory of
//! the plugin.

use crate::lines::Hit;

/// The most results (`docs/plan.md`, increment 13).
pub const MOST_HITS: usize = 1_000_000;

/// The most bytes that the paths of the files with a result take.
const MOST_PATHS: usize = 8_000_000;

/// How many results one block of memory has. A vector that grows would need its old
/// place and a new one at the same time.
const BLOCK: usize = 16_384;

/// The results that one page shows.
pub const PAGE: usize = 200;

/// Where a result is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The active document.
    Document,
    /// A file below a folder of the window.
    File { root: u64, path: String },
}

/// See the module.
#[derive(Debug, Default)]
pub struct Results {
    blocks: Vec<Vec<Hit>>,
    /// Also those of the source that is searched now.
    count: usize,
    /// Those of the sources that were searched.
    known: usize,
    /// Each source with a result, with the number of its first one.
    sources: Vec<(usize, Source)>,
    /// The bytes of their paths.
    paths: usize,
}

impl Results {
    pub const fn len(&self) -> usize {
        self.known
    }

    /// How many there are with those of the source that is searched now.
    pub const fn found(&self) -> usize {
        self.count
    }

    pub const fn files(&self) -> usize {
        self.sources.len()
    }

    /// Whether nothing more fits.
    pub const fn is_full(&self) -> bool {
        self.count >= MOST_HITS || self.paths >= MOST_PATHS
    }

    /// Adds a result, unless there are too many. Says whether more fit.
    pub fn push(&mut self, hit: Hit) -> bool {
        if self.count >= MOST_HITS {
            return false;
        }
        if self.count.is_multiple_of(BLOCK) {
            self.blocks.push(Vec::with_capacity(BLOCK));
        }
        if let Some(block) = self.blocks.last_mut() {
            block.push(hit);
            self.count += 1;
        }
        self.count < MOST_HITS
    }

    /// The results since the last time are those of `source`.
    pub fn end(&mut self, source: Source) {
        if self.known < self.count {
            if let Source::File { path, .. } = &source {
                self.paths += path.len() + size_of::<(usize, Source)>();
            }
            self.sources.push((self.known, source));
            self.known = self.count;
        }
    }

    /// Forgets the results since the last [`end`](Self::end).
    pub fn forget(&mut self) {
        self.count = self.known;
        self.blocks.truncate(self.count.div_ceil(BLOCK));
        if let (Some(block), Some(last)) = (self.blocks.last_mut(), self.count.checked_sub(1)) {
            block.truncate(last % BLOCK + 1);
        }
    }

    /// The result with this number and where it is. None while its file is read.
    pub fn get(&self, number: usize) -> Option<(&Source, Hit)> {
        if number >= self.known {
            return None;
        }
        let hit = self.blocks.get(number / BLOCK)?.get(number % BLOCK)?;
        let after = self.sources.partition_point(|(first, _)| *first <= number);
        let (_, source) = self.sources.get(after.checked_sub(1)?)?;
        Some((source, *hit))
    }
}

#[cfg(test)]
mod tests {
    use super::{BLOCK, Hit, MOST_HITS, Results, Source};

    fn hit(line: usize) -> Hit {
        Hit {
            offset: 0,
            line: u32::try_from(line).unwrap_or(0),
            column: 0,
            shown: 0,
            length: 1,
        }
    }

    fn file(path: &str) -> Source {
        let path = path.to_owned();
        Source::File { root: 1, path }
    }

    #[test]
    fn a_result_knows_its_file() {
        let mut results = Results::default();
        for (path, count) in [("a", 3), ("none", 0), ("b", BLOCK), ("c", 1)] {
            for line in 0..count {
                assert!(results.push(hit(line)));
            }
            results.end(file(path));
        }
        // This one is no text.
        for line in 0..BLOCK * 2 {
            results.push(hit(line));
        }
        assert_eq!(results.found(), 3 * BLOCK + 4);
        assert_eq!(results.get(BLOCK + 4), None);
        results.forget();
        assert_eq!((results.found(), results.files()), (BLOCK + 4, 3));
        for (number, path, line) in [
            (0, "a", 0),
            (2, "a", 2),
            (3, "b", 0),
            (BLOCK + 2, "b", BLOCK - 1),
            (BLOCK + 3, "c", 0),
        ] {
            assert_eq!(results.get(number), Some((&file(path), hit(line))));
        }
        // The next ones stand after them.
        assert!(results.push(hit(9)));
        results.end(file("d"));
        assert_eq!(results.get(BLOCK + 4), Some((&file("d"), hit(9))));
        assert_eq!((results.len(), results.get(BLOCK + 5)), (BLOCK + 5, None));
    }

    #[test]
    fn a_million_results_fit() {
        let mut results = Results::default();
        assert!((1..MOST_HITS).all(|line| results.push(hit(line))));
        assert!(!results.push(hit(0)));
        assert!(!results.push(hit(0)));
        assert_eq!(results.found(), MOST_HITS);
        assert!(results.is_full());
    }
}

//! What a search found, as numbers: up to a million results have to fit the memory of
//! the plugin.

use crate::lines::Hit;

/// The most results (`docs/plan.md`, increment 13).
pub const MOST_HITS: usize = 1_000_000;

/// The most bytes that the files with a result take. A path takes only what differs from
/// the one before it, so this is enough for a million of them.
const MOST_PATHS: usize = 14_000_000;

/// How many files have their paths together.
const GROUP: usize = 32;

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

/// Some files with results, one after the other.
#[derive(Debug)]
struct Group {
    /// The number of the first result.
    first: usize,
    /// The folder of the window. None for the document.
    root: Option<u64>,
    count: usize,
    /// For each file, three numbers: its results, the bytes that its path shares with the
    /// one before, and the bytes that follow, which come next.
    files: Vec<u8>,
}

/// See the module.
#[derive(Debug, Default)]
pub struct Results {
    blocks: Vec<Vec<Hit>>,
    /// Also those of the source that is searched now.
    count: usize,
    /// Those of the sources that were searched.
    known: usize,
    /// The sources with a result.
    groups: Vec<Group>,
    /// The path of the last one.
    last: String,
    files: usize,
    /// The bytes of the groups.
    paths: usize,
}

impl Results {
    pub const fn len(&self) -> usize {
        self.known
    }

    pub const fn files(&self) -> usize {
        self.files
    }

    /// Whether no more files with a result fit.
    pub const fn is_full(&self) -> bool {
        self.paths >= MOST_PATHS
    }

    /// Adds a result, unless there are too many: then it says false.
    #[inline(never)]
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
        true
    }

    /// The results since the last time are those of `source`.
    pub fn end(&mut self, source: Source) {
        let count = self.count - self.known;
        if count == 0 {
            return;
        }
        let (root, path) = match source {
            Source::Document => (None, String::new()),
            Source::File { root, path } => (Some(root), path),
        };
        let group = self.groups.last_mut();
        let group = group.filter(|group| group.count < GROUP && group.root == root);
        let (group, shared) = if let Some(group) = group {
            let pairs = self.last.bytes().zip(path.bytes());
            let shared = pairs.take_while(|(one, other)| one == other).count();
            (group, path.floor_char_boundary(shared))
        } else {
            if let Some(group) = self.groups.last_mut() {
                group.files.shrink_to_fit();
            }
            self.paths += size_of::<Group>();
            self.groups.push(Group {
                first: self.known,
                root,
                count: 0,
                files: Vec::new(),
            });
            let last = self.groups.len() - 1;
            (&mut self.groups[last], 0)
        };
        let before = group.files.len();
        for number in [count, shared, path.len() - shared] {
            write(&mut group.files, number);
        }
        group.files.extend_from_slice(&path.as_bytes()[shared..]);
        group.count += 1;
        self.paths += group.files.len() - before;
        self.files += 1;
        self.last = path;
        self.known = self.count;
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
    pub fn get(&self, number: usize) -> Option<(Source, Hit)> {
        if number >= self.known {
            return None;
        }
        let hit = self.blocks.get(number / BLOCK)?.get(number % BLOCK)?;
        let after = self.groups.partition_point(|group| group.first <= number);
        let group = self.groups.get(after.checked_sub(1)?)?;
        let mut files = &*group.files;
        let mut path = Vec::new();
        let mut end = group.first;
        while end <= number {
            end += read(&mut files)?;
            path.truncate(read(&mut files)?);
            let length = read(&mut files)?;
            let (new, rest) = files.split_at_checked(length)?;
            path.extend_from_slice(new);
            files = rest;
        }
        let source = match group.root {
            None => Source::Document,
            Some(root) => Source::File {
                root,
                path: String::from_utf8(path).ok()?,
            },
        };
        Some((source, *hit))
    }
}

/// Adds a number, a small one in one byte: seven bits in each, the lowest first.
fn write(bytes: &mut Vec<u8>, mut number: usize) {
    loop {
        let low = u8::try_from(number & 0x7F).unwrap_or(0);
        number >>= 7;
        if number == 0 {
            bytes.push(low);
            return;
        }
        bytes.push(low | 0x80);
    }
}

/// Takes the number at the start.
fn read(bytes: &mut &[u8]) -> Option<usize> {
    let mut number = 0;
    for place in 0.. {
        let (byte, rest) = bytes.split_first()?;
        *bytes = rest;
        number |= usize::from(byte & 0x7F) << (7 * place);
        if *byte < 0x80 {
            break;
        }
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::{BLOCK, Hit, MOST_HITS, MOST_PATHS, Results, Source};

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
        assert_eq!(results.count, 3 * BLOCK + 4);
        assert_eq!(results.get(BLOCK + 4), None);
        results.forget();
        assert_eq!((results.count, results.files()), (BLOCK + 4, 3));
        for (number, path, line) in [
            (0, "a", 0),
            (2, "a", 2),
            (3, "b", 0),
            (BLOCK + 2, "b", BLOCK - 1),
            (BLOCK + 3, "c", 0),
        ] {
            assert_eq!(results.get(number), Some((file(path), hit(line))));
        }
        // The next ones stand after them.
        assert!(results.push(hit(9)));
        results.end(file("d"));
        assert_eq!(results.get(BLOCK + 4), Some((file("d"), hit(9))));
        assert_eq!((results.len(), results.get(BLOCK + 5)), (BLOCK + 5, None));
    }

    /// Paths that share nothing, a part of a character, and all of the one before, in
    /// folders that change.
    #[test]
    fn each_file_keeps_its_path() {
        let long = "folder/".repeat(100);
        let mut expected = Vec::new();
        let mut results = Results::default();
        for index in 0..100 {
            let root = 7 + index / 30;
            for path in [
                format!("{long}{index}"),
                format!("{index}\u{e9}"),
                format!("{index}\u{ea}"),
                format!("{index}\u{ea}.txt"),
                index.to_string(),
                String::new(),
            ] {
                expected.push(Source::File { root, path });
            }
        }
        expected.push(Source::Document);
        for (index, source) in expected.iter().enumerate() {
            for line in 0..=index % 200 {
                results.push(hit(line));
            }
            results.end(source.clone());
        }
        let mut number = 0;
        for (index, source) in expected.iter().enumerate() {
            for line in [0, index % 200] {
                let found = results.get(number + line);
                assert_eq!(found, Some((source.clone(), hit(line))));
            }
            number += index % 200 + 1;
        }
        assert_eq!((results.len(), results.files()), (number, expected.len()));
    }

    /// A million files with one result each, and paths of a hundred bytes.
    #[test]
    fn a_million_files_fit() {
        let mut results = Results::default();
        let folder = "a folder with a long name/".repeat(3);
        let path = |index: usize| {
            let folder = format!("{folder}{:03}", index / 1_000);
            format!("{folder}/a file {:03}.txt", index % 1_000)
        };
        assert_eq!(path(0).len(), 96);
        for index in 0..MOST_HITS {
            assert!(!results.is_full(), "{index}");
            assert!(results.push(hit(index)));
            results.end(file(&path(index)));
        }
        for index in [0, 1, 15, 16, 999, 1_000, 123_456, MOST_HITS - 1] {
            assert_eq!(results.get(index), Some((file(&path(index)), hit(index))));
        }
        assert_eq!(results.files(), MOST_HITS);
        assert!(results.paths < MOST_PATHS, "{}", results.paths);
    }

    #[test]
    fn a_million_results_fit() {
        let mut results = Results::default();
        assert!((0..MOST_HITS).all(|line| results.push(hit(line))));
        // Only one more says that there are too many.
        assert!(!results.push(hit(0)));
        assert_eq!(results.count, MOST_HITS);
        assert!(!results.is_full());
    }
}

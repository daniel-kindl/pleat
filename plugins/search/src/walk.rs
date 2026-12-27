//! Goes through the files of the folders in the order of the results: that of the
//! folders in the window, then that of the relative paths in bytes (spec R-032a).
//! It says what to read next, and reads nothing.

use std::cmp::Ordering;
use std::collections::VecDeque;

use pleat_plugin_sdk::{Entry, EntryKind};

/// The most memory of the entries that wait. If they need more, those of the folders
/// above are forgotten and read again when it is their turn.
const MOST_WAITING: usize = 3_000_000;

/// What an entry takes beside its name.
const SIZE_OF_ENTRY: usize = 48;

/// The folders in which a version control keeps its own files.
const OWN: [&str; 3] = [".git", ".hg", ".svn"];

/// What to read next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// The entries of a folder after a name.
    Folder {
        root: u64,
        path: String,
        after: Option<String>,
    },
    File {
        root: u64,
        path: String,
        size: u64,
    },
}

/// See the module.
#[derive(Debug, Default)]
pub struct Walk {
    roots: VecDeque<u64>,
    root: u64,
    /// The folder that is read now, after those above it.
    open: Vec<Open>,
    /// The path of that folder.
    path: String,
    /// See [`MOST_WAITING`].
    most: usize,
}

/// A folder whose files are searched. Its entries come in parts in the order of their
/// names, and the next part only when the search needs it.
#[derive(Debug)]
struct Open {
    /// Its name in the one above. Its path would need much memory for each of thousands
    /// of folders in each other.
    name: String,
    /// What comes, the last one first.
    waiting: Vec<Waiting>,
    /// The last name so far, also of an entry that does not count.
    last: Option<String>,
    has_more: bool,
    /// The folder in it that was read last before names were forgotten: what comes
    /// before it was searched.
    searched: Option<Waiting>,
}

impl Open {
    fn new(name: String) -> Self {
        Self {
            name,
            waiting: Vec::new(),
            last: None,
            has_more: true,
            searched: None,
        }
    }

    /// About the memory of what waits.
    fn size(&self) -> usize {
        let names = self.waiting.iter().map(|entry| entry.name.len());
        names.sum::<usize>() + self.waiting.capacity() * SIZE_OF_ENTRY
    }

    /// Forgets the names after that of the folder in it which is read now. They come
    /// again after it. A few before it can wait: `a` with its separator comes after `a-`.
    fn forget(&mut self, name: &str) {
        self.waiting.retain(|entry| *entry.name < *name);
        self.waiting.shrink_to_fit();
        self.last = Some(name.to_owned());
        self.has_more = true;
        self.searched = Some(Waiting {
            name: name.to_owned(),
            size: None,
        });
    }

    /// Whether the next part can have something that comes before what waits. After the
    /// folder `a` with its separator, `a.txt` comes first, which is a later name.
    fn needs_more(&self) -> bool {
        let Some(next) = self.waiting.last() else {
            return self.has_more;
        };
        let last = self.last.as_deref().unwrap_or_default();
        self.has_more && next.size.is_none() && last.as_bytes().iter().lt(next.bytes())
    }
}

#[derive(Debug)]
struct Waiting {
    name: String,
    /// The bytes of a file. None for a folder.
    size: Option<u64>,
}

impl Waiting {
    /// Its path in the folder, where the name of a folder goes on with a separator.
    fn bytes(&self) -> impl Iterator<Item = &u8> {
        let end: &[u8] = if self.size.is_none() { b"/" } else { b"" };
        self.name.as_bytes().iter().chain(end)
    }

    /// The order of the paths.
    fn order(&self, other: &Self) -> Ordering {
        let (own, others) = (self.name.as_bytes(), other.name.as_bytes());
        let shared = own.len().min(others.len());
        // Most names differ early.
        own[..shared]
            .cmp(&others[..shared])
            .then_with(|| self.bytes().cmp(other.bytes()))
    }
}

impl Walk {
    pub fn new(roots: impl IntoIterator<Item = u64>) -> Self {
        let roots = roots.into_iter().collect();
        Self {
            roots,
            most: MOST_WAITING,
            ..Self::default()
        }
    }

    /// What to read now. A folder stays until one of the other functions follows.
    pub fn step(&mut self) -> Option<Next> {
        loop {
            let Some(open) = self.open.last_mut() else {
                self.root = self.roots.pop_front()?;
                self.open.push(Open::new(String::new()));
                continue;
            };
            if open.needs_more() {
                return Some(Next::Folder {
                    root: self.root,
                    path: self.path.clone(),
                    after: open.last.clone(),
                });
            }
            let Some(entry) = open.waiting.pop() else {
                let above = self.path.len() - open.name.len();
                self.path.truncate(above.saturating_sub(1));
                self.open.pop();
                continue;
            };
            let path = join(&self.path, &entry.name);
            let Some(size) = entry.size else {
                // The place of what was searched is for the folders inside.
                open.waiting.shrink_to_fit();
                self.path = path;
                self.open.push(Open::new(entry.name));
                continue;
            };
            return Some(Next::File {
                root: self.root,
                path,
                size,
            });
        }
    }

    /// Entries of the folder that [`step`](Self::step) named.
    pub fn entries(&mut self, entries: Vec<Entry>, has_more: bool) {
        let Some(open) = self.open.last_mut() else {
            return;
        };
        open.has_more = has_more && !entries.is_empty();
        if let Some(last) = entries.last() {
            open.last = Some(last.name.clone());
        }
        let searched = open.searched.as_ref();
        let new = entries.into_iter().filter_map(|entry| {
            let size = match entry.kind {
                EntryKind::File => Some(entry.size),
                EntryKind::Folder if OWN.contains(&&*entry.name) => return None,
                EntryKind::Folder => None,
                EntryKind::Link | EntryKind::Other => return None,
            };
            let name = entry.name;
            Some(Waiting { name, size })
        });
        // `a.txt` comes again after `a`, but it was searched before that folder.
        let new = new.filter(|entry| searched.is_none_or(|last| entry.order(last).is_gt()));
        open.waiting.extend(new);
        open.waiting.sort_by(|one, other| other.order(one));
        self.make_room();
    }

    /// Forgets what waits in the folders above, the first one first.
    fn make_room(&mut self) {
        let mut size: usize = self.open.iter().map(Open::size).sum();
        for index in 1..self.open.len() {
            if size <= self.most {
                return;
            }
            let (above, below) = self.open.split_at_mut(index);
            if let Some(open) = above.last_mut() {
                size -= open.size();
                open.forget(&below[0].name);
                size += open.size();
            }
        }
    }

    /// The folder that [`step`](Self::step) named has no more entries.
    pub fn read(&mut self) {
        if let Some(open) = self.open.last_mut() {
            open.has_more = false;
        }
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugin_sdk::{Entry, EntryKind};

    use super::{Next, Walk};

    /// The files of a folder with these paths, two entries at a time. A path that
    /// ends with `@` is a link.
    fn walked(roots: &[u64], files: &[&str]) -> Vec<String> {
        let found = walked_with(super::MOST_WAITING, roots, files);
        for most in [0, 60, 200] {
            assert_eq!(walked_with(most, roots, files), found, "{most}");
        }
        found
    }

    fn walked_with(most: usize, roots: &[u64], files: &[&str]) -> Vec<String> {
        let mut walk = Walk::new(roots.iter().copied());
        walk.most = most;
        let mut found = Vec::new();
        while let Some(next) = walk.step() {
            let (path, after) = match next {
                Next::File { root, path, size } => {
                    assert_eq!(size, 7);
                    found.push(format!("{root} {path}"));
                    continue;
                }
                Next::Folder { path, after, .. } => (path, after),
            };
            let inside = files.iter().filter_map(|file| {
                let rest = match &*path {
                    "" => file,
                    path => file.strip_prefix(path)?.strip_prefix('/')?,
                };
                Some(match rest.split_once('/') {
                    Some((name, _)) => (name, EntryKind::Folder, 0),
                    None if rest.ends_with('@') => (rest, EntryKind::Link, 0),
                    None => (rest, EntryKind::File, 7),
                })
            });
            let mut inside: Vec<_> = inside
                .filter(|(name, ..)| after.as_deref().is_none_or(|after| *name > after))
                .collect();
            inside.sort_unstable_by_key(|(name, ..)| *name);
            inside.dedup();
            let more = inside.len() > 2;
            inside.truncate(2);
            let entries = inside.into_iter().map(|(name, kind, size)| Entry {
                name: name.to_owned(),
                kind,
                size,
            });
            walk.entries(entries.collect(), more);
        }
        found
    }

    #[test]
    fn the_order_is_that_of_the_paths() {
        let mut files = [
            "a/x", "a/b/c", "a/b.txt", "a/b0", "a.txt", "a-b", "a0", "B", "\u{e9}", "z/z", "z/@",
            "1@", "2@", "3@", "4@",
        ];
        let found = walked(&[2, 1], &files);
        files.sort_unstable();
        let own = files.iter().filter(|file| !file.ends_with('@'));
        let expected = ["2", "1"].iter().flat_map(|root| {
            let own = own.clone();
            own.map(move |file| format!("{root} {file}"))
        });
        assert_eq!(found, expected.collect::<Vec<_>>());
    }

    #[test]
    fn the_folders_of_a_version_control_are_left_out() {
        let files = [".git/config", ".github/a", "a/.git/b", "a/.svn", "b/.hg/c"];
        assert_eq!(walked(&[1], &files), ["1 .github/a", "1 a/.svn"]);
    }

    /// The folder `a` comes after files whose names stand several parts later.
    #[test]
    fn a_folder_waits_for_the_files_before_it() {
        let names = [
            "a ", "a!", "a#", "a$", "a%", "a+", "a-", "a.", "a.b", "a0", "a1",
        ];
        let files: Vec<_> = names.into_iter().chain(["a/x", "a/y", "b"]).collect();
        let mut expected: Vec<_> = files.iter().map(|file| format!("1 {file}")).collect();
        expected.sort_unstable();
        assert_eq!(walked(&[1], &files), expected);
    }

    /// Any folders, whose names have bytes before and after the separator.
    #[test]
    fn each_file_comes_once_and_in_order() {
        let mut state = 3_u32;
        let mut random = |count: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as usize % count
        };
        let names = ["a", "a-", "a.", "a!", "a0", "a-b", "b", "-", "0", "\u{e9}"];
        for _ in 0..1_000 {
            let mut files: Vec<String> = Vec::new();
            for _ in 0..=random(40) {
                let depth = 1 + random(5);
                let path: Vec<_> = (0..depth).map(|_| names[random(10)]).collect();
                let path = path.join("/");
                // One name is a file or a folder.
                let is_there = |file: &String| {
                    let (one, other) = (format!("{file}/"), format!("{path}/"));
                    one.starts_with(&other) || other.starts_with(&one)
                };
                if !files.iter().any(is_there) {
                    files.push(path);
                }
            }
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            let mut expected: Vec<_> = files.iter().map(|file| format!("1 {file}")).collect();
            expected.sort_unstable();
            assert_eq!(walked(&[1], &files), expected);
        }
    }

    fn many(kind: EntryKind, count: usize, from: usize) -> Vec<Entry> {
        let entries = (from..from + count).map(|index| Entry {
            name: format!("{index:08}"),
            kind,
            size: 0,
        });
        entries.collect()
    }

    #[test]
    fn a_large_folder_is_read_to_its_end() {
        const PART: usize = 4_096;
        let mut walk = Walk::new([1]);
        let (mut parts, mut files) = (0, 0);
        while let Some(next) = walk.step() {
            match next {
                Next::File { path, .. } => {
                    assert_eq!(path, format!("{files:08}"));
                    files += 1;
                }
                Next::Folder { .. } => {
                    // Only the next part waits.
                    assert_eq!(files, parts * PART);
                    let entries = many(EntryKind::File, PART, files);
                    parts += 1;
                    walk.entries(entries, parts < 100);
                }
            }
        }
        assert_eq!((parts, files), (100, 100 * PART));
    }

    /// A folder with a hundred others in each other, each of them with many files after
    /// it, some before it, also with a later name, and one folder that comes later than
    /// its name.
    #[test]
    fn large_folders_in_each_other_are_read_to_their_end() {
        const DEPTH: usize = 100;
        const FILES: usize = 3_000;
        let long = "z".repeat(230);
        let mut inside: Vec<_> = (0..FILES)
            .map(|index| (format!("{long}{index:04}"), EntryKind::File))
            .collect();
        inside.extend([
            ("m-".to_owned(), EntryKind::Folder),
            ("m".to_owned(), EntryKind::Folder),
            ("a".to_owned(), EntryKind::File),
            ("m-,".to_owned(), EntryKind::File),
            ("m-0".to_owned(), EntryKind::File),
            ("m.txt".to_owned(), EntryKind::File),
        ]);
        inside.sort_unstable_by(|one, other| one.0.cmp(&other.0));
        let mut walk = Walk::new([1]);
        let (mut files, mut parts, mut last) = (0, 0, String::new());
        while let Some(next) = walk.step() {
            let size: usize = walk.open.iter().map(super::Open::size).sum();
            assert!(size <= super::MOST_WAITING);
            match next {
                Next::File { path, .. } => {
                    assert!(last < path, "{last} {path}");
                    last = path;
                    files += 1;
                }
                Next::Folder { path, after, .. } => {
                    parts += 1;
                    // The folder `m-` goes on, and `m` has one file.
                    let depth = path.split('/').filter(|name| *name == "m-").count();
                    let is_end = path.ends_with('m') || depth == DEPTH;
                    let entries = inside.iter().filter(|(name, kind)| {
                        let is_new = after.as_deref().is_none_or(|after| **name > *after);
                        is_new && (!is_end || (*kind == EntryKind::File && name == "a"))
                    });
                    let entries = entries.map(|(name, kind)| Entry {
                        name: name.clone(),
                        kind: *kind,
                        size: 0,
                    });
                    walk.entries(entries.collect(), false);
                }
            }
        }
        // Those of each folder, that of its `m`, and that of the last one.
        assert_eq!(files, DEPTH * (FILES + 5) + 1);
        assert!(parts < DEPTH * 4, "{parts}");
    }

    /// Files that were searched leave no memory behind in the folders above.
    #[test]
    fn folders_after_many_files_need_little_memory() {
        let mut walk = Walk::new([1]);
        let mut files = 0;
        while let Some(next) = walk.step() {
            let Next::Folder { path, .. } = next else {
                files += 1;
                continue;
            };
            let places: usize = walk.open.iter().map(|open| open.waiting.capacity()).sum();
            assert!(places < 200, "{places}");
            let mut entries = many(EntryKind::File, 4_095, 0);
            if path.len() < 200 {
                entries.extend(many(EntryKind::Folder, 1, 5_000));
            }
            walk.entries(entries, false);
        }
        assert_eq!(files, 24 * 4_095);
    }

    #[test]
    fn a_path_of_many_folders_needs_little_memory() {
        const DEPTH: usize = 16_000;
        let mut walk = Walk::new([1, 2]);
        for root in [1, 2] {
            for depth in 0..DEPTH {
                let Some(Next::Folder {
                    root: found, path, ..
                }) = walk.step()
                else {
                    panic!("no folder {depth}");
                };
                assert_eq!((found, path.len()), (root, (depth * 2).saturating_sub(1)));
                walk.entries(many(EntryKind::Folder, 1, 0), false);
                // Names of one byte, as many as the longest path has.
                if let Some(entry) = walk
                    .open
                    .last_mut()
                    .and_then(|open| open.waiting.last_mut())
                {
                    entry.name = "a".to_owned();
                }
            }
            let names: usize = walk.open.iter().map(|open| open.name.len()).sum();
            assert_eq!((names, walk.open.len()), (DEPTH - 1, DEPTH));
            assert!(walk.step().is_some());
            walk.read();
        }
        assert_eq!(walk.step(), None);
        assert_eq!(walk.path, "");
    }

    #[test]
    fn an_answer_without_entries_is_the_last() {
        let mut walk = Walk::new([1]);
        assert!(walk.step().is_some());
        walk.entries(Vec::new(), true);
        assert_eq!(walk.step(), None);
    }
}

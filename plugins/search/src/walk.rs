//! Goes through the files of the folders in the order of the results: that of the
//! folders in the window, then that of the relative paths in bytes (spec R-032a).
//! It says what to read next, and reads nothing.

use std::cmp::Ordering;
use std::collections::VecDeque;

use pleat_plugin_sdk::{Entry, EntryKind};

/// The most entries that wait at a time, for the memory of the plugin. A folder has only
/// some thousands of them here, so this is for many large ones that are in each other.
const MOST_WAITING: usize = 200_000;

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
}

/// A folder whose files are searched. Its entries come in parts in the order of their
/// names, and the next part only when the search needs it.
#[derive(Debug)]
struct Open {
    path: String,
    /// What comes, the last one first.
    waiting: Vec<Waiting>,
    /// The last name so far, also of an entry that does not count.
    last: Option<String>,
    has_more: bool,
}

impl Open {
    fn new(path: String) -> Self {
        Self {
            path,
            waiting: Vec::new(),
            last: None,
            has_more: true,
        }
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
                    path: open.path.clone(),
                    after: open.last.clone(),
                });
            }
            let Some(entry) = open.waiting.pop() else {
                self.open.pop();
                continue;
            };
            let path = join(&open.path, &entry.name);
            let Some(size) = entry.size else {
                self.open.push(Open::new(path));
                continue;
            };
            return Some(Next::File {
                root: self.root,
                path,
                size,
            });
        }
    }

    /// Entries of the folder that [`step`](Self::step) named. Says whether there is
    /// room for them. If not, the folder counts as read.
    pub fn entries(&mut self, entries: Vec<Entry>, has_more: bool) -> bool {
        let waiting: usize = self.open.iter().map(|open| open.waiting.len()).sum();
        let has_room = waiting + entries.len() <= MOST_WAITING;
        let Some(open) = self.open.last_mut() else {
            return true;
        };
        open.has_more = has_more && has_room && !entries.is_empty();
        open.last = entries.last().map(|entry| entry.name.clone());
        open.waiting.extend(entries.into_iter().filter_map(|entry| {
            let size = match entry.kind {
                EntryKind::File => Some(entry.size),
                EntryKind::Folder if OWN.contains(&&*entry.name) => return None,
                EntryKind::Folder => None,
                EntryKind::Link | EntryKind::Other => return None,
            };
            Some(Waiting {
                name: entry.name,
                size,
            })
        }));
        open.waiting.sort_by(|one, other| other.order(one));
        has_room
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
        let mut walk = Walk::new(roots.iter().copied());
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
            assert!(walk.entries(entries.collect(), more));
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
                    assert!(walk.entries(entries, parts < 100));
                }
            }
        }
        assert_eq!((parts, files), (100, 100 * PART));
    }

    #[test]
    fn large_folders_in_each_other_end() {
        let mut walk = Walk::new([1]);
        let mut answers = Vec::new();
        for _ in 0..4 {
            assert!(matches!(walk.step(), Some(Next::Folder { .. })));
            answers.push(walk.entries(many(EntryKind::Folder, 70_000, 0), false));
        }
        assert_eq!(answers, [true, true, false, false]);
        // An answer that names no entry has no next one.
        let mut walk = Walk::new([1]);
        assert!(walk.step().is_some());
        assert!(walk.entries(Vec::new(), true));
        assert_eq!(walk.step(), None);
    }
}

//! Goes through the files of the folders in the order of the results: that of the
//! folders in the window, then that of the relative paths in bytes (spec R-032a).
//! It says what to read next, and reads nothing.

use std::cmp::Ordering;
use std::collections::VecDeque;

use pleat_plugin_sdk::{Entry, EntryKind};

/// The most entries that wait at a time, for the memory of the plugin.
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
    /// The folder that is read now.
    reads: Option<Reads>,
    /// The folders above, each with what comes in it, the last one first.
    open: Vec<(String, Vec<Waiting>)>,
}

/// What was read of a folder so far.
#[derive(Debug, Default)]
struct Reads {
    path: String,
    entries: Vec<Waiting>,
    /// The last name, also of an entry that does not count.
    last: Option<String>,
}

#[derive(Debug)]
struct Waiting {
    name: String,
    /// The bytes of a file. None for a folder.
    size: Option<u64>,
}

impl Waiting {
    /// The order of the paths: a folder's name goes on with a separator.
    fn order(&self, other: &Self) -> Ordering {
        let bytes = |waiting: &Self| {
            let end = waiting.size.is_none().then_some(b'/');
            let name = waiting.name.clone().into_bytes();
            name.into_iter().chain(end)
        };
        let (own, others) = (self.name.as_bytes(), other.name.as_bytes());
        let shared = own.len().min(others.len());
        // Most names differ early.
        own[..shared]
            .cmp(&others[..shared])
            .then_with(|| bytes(self).cmp(bytes(other)))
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
            if let Some(reads) = &self.reads {
                return Some(Next::Folder {
                    root: self.root,
                    path: reads.path.clone(),
                    after: reads.last.clone(),
                });
            }
            let Some((path, waiting)) = self.open.last_mut() else {
                self.root = self.roots.pop_front()?;
                self.reads = Some(Reads::default());
                continue;
            };
            let Some(entry) = waiting.pop() else {
                self.open.pop();
                continue;
            };
            let path = join(path, &entry.name);
            match entry.size {
                Some(size) => {
                    return Some(Next::File {
                        root: self.root,
                        path,
                        size,
                    });
                }
                None => {
                    self.reads = Some(Reads {
                        path,
                        ..Reads::default()
                    });
                }
            }
        }
    }

    /// Entries of the folder that [`step`](Self::step) named. Says whether there is
    /// room for them. If not, the folder counts as read.
    pub fn entries(&mut self, entries: Vec<Entry>, has_more: bool) -> bool {
        let waiting: usize = self.open.iter().map(|(_, waiting)| waiting.len()).sum();
        let Some(reads) = &mut self.reads else {
            return true;
        };
        reads.last = entries.last().map(|entry| entry.name.clone());
        let known = &mut reads.entries;
        let has_room = waiting + known.len() + entries.len() <= MOST_WAITING;
        known.extend(entries.into_iter().filter_map(|entry| {
            let size = match entry.kind {
                EntryKind::File => Some(entry.size),
                EntryKind::Folder => None,
                EntryKind::Link | EntryKind::Other => return None,
            };
            Some(Waiting {
                name: entry.name,
                size,
            })
        }));
        if !has_more || !has_room {
            self.read();
        }
        has_room
    }

    /// The folder that [`step`](Self::step) named has no more entries.
    pub fn read(&mut self) {
        if let Some(reads) = self.reads.take() {
            let mut entries = reads.entries;
            entries.retain(|entry| entry.size.is_some() || !OWN.contains(&&*entry.name));
            entries.sort_by(|one, other| other.order(one));
            self.open.push((reads.path, entries));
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
            let (root, path, after) = match next {
                Next::File { root, path, size } => {
                    assert_eq!(size, 7);
                    found.push(format!("{root} {path}"));
                    continue;
                }
                Next::Folder { root, path, after } => (root, path, after),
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

    #[test]
    fn a_folder_that_is_too_large_is_read_in_part() {
        let mut walk = Walk::new([1]);
        let mut answers = Vec::new();
        while let Some(Next::Folder { .. }) = walk.step() {
            let entries = (0..70_000).map(|_| Entry {
                name: "a".to_owned(),
                kind: EntryKind::File,
                size: 0,
            });
            answers.push(walk.entries(entries.collect(), true));
        }
        assert_eq!(answers, [true, true, false]);
    }
}

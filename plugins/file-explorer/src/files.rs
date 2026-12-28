//! What the panel shows: the folders of the window, and below each open one its
//! entries.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use pleat_plugin_sdk::{Entry, EntryKind, Node, Root};
use pleat_strings::file_explorer as strings;

/// The most entries of a folder that the plugin reads.
pub const MOST_READ: usize = 10_000;

/// The most lines. Pleat draws at most 4,096 nodes of a panel, and a line has two.
const MOST_LINES: usize = 1_900;

/// The most bytes of their texts. Pleat draws at most 64 KiB.
const MOST_TEXT: usize = 60_000;

/// The theme tokens of the panel.
pub const STYLES: [&str; 3] = ["text", "muted", "warning"];
const TEXT: u32 = 0;
const MUTED: u32 = 1;
const WARNING: u32 = 2;

/// Where something is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// The handle of the folder of the window.
    pub root: u64,
    /// The path in it; empty for that folder itself.
    pub path: String,
}

impl Place {
    /// What has this name in it.
    fn join(&self, name: &str) -> Self {
        let path = if self.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", self.path)
        };
        Self { path, ..*self }
    }

    /// Whether `other` is this folder or in it.
    fn has(&self, other: &Self) -> bool {
        let rest = other.path.strip_prefix(&*self.path);
        let is_in = |rest: &str| rest.is_empty() || self.path.is_empty() || rest.starts_with('/');
        self.root == other.root && rest.is_some_and(is_in)
    }
}

/// What a button is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// It opens.
    File(Place),
    /// It shows or hides its entries.
    Folder(Place),
}

impl Item {
    const fn place(&self) -> &Place {
        match self {
            Self::File(place) | Self::Folder(place) => place,
        }
    }
}

/// An open folder.
#[derive(Debug, Default)]
struct Open {
    /// Folders first, then by name.
    entries: Vec<Entry>,
    /// How many names it has that are not UTF-8.
    skipped: u64,
    /// Whether the plugin read only a part.
    has_more: bool,
    /// Why there are no entries.
    problem: Option<String>,
    /// Whether it has to be read, for the first time or again.
    waits: bool,
}

/// See the module.
#[derive(Debug, Default)]
pub struct Files {
    roots: Vec<Root>,
    open: BTreeMap<Place, Open>,
    /// The items of the last tree with their action numbers. An item keeps its
    /// number, so the keyboard stays on it.
    numbers: BTreeMap<Place, (u16, Item)>,
    /// The last number that an item got.
    last: u16,
}

impl Files {
    /// The folders of the window as they are now.
    pub fn set_roots(&mut self, roots: Vec<Root>) {
        self.roots = roots;
        let roots = &self.roots;
        let is_there = |place: &Place| {
            let mut roots = roots.iter();
            roots.any(|root| root.handle == place.root && !root.missing)
        };
        self.open.retain(|place, _| is_there(place));
    }

    /// Each open folder may have other entries by now.
    pub fn read_again(&mut self) {
        for open in self.open.values_mut() {
            open.waits = true;
        }
    }

    /// Opens a folder, or closes it with all that is in it.
    pub fn toggle(&mut self, place: Place) {
        let count = self.open.len();
        self.open.retain(|other, _| !place.has(other));
        // It was not open, and neither was anything in it.
        if self.open.len() == count {
            let open = Open {
                waits: true,
                ..Open::default()
            };
            self.open.insert(place, open);
        }
    }

    /// The user stopped the reading: a folder that shows nothing yet closes.
    pub fn stop(&mut self) {
        self.open
            .retain(|_, open| !open.waits || !open.entries.is_empty());
        for open in self.open.values_mut() {
            open.waits = false;
        }
    }

    /// The open folders that have to be read.
    pub fn waiting(&self) -> Vec<Place> {
        let waiting = self.open.iter().filter(|(_, open)| open.waits);
        waiting.map(|(place, _)| place.clone()).collect()
    }

    /// What was read of a folder.
    pub fn set(&mut self, place: &Place, mut entries: Vec<Entry>, skipped: u64, has_more: bool) {
        let has_more = has_more || entries.len() > MOST_READ;
        entries.truncate(MOST_READ);
        entries.sort_by_cached_key(|entry| {
            let is_folder = entry.kind == EntryKind::Folder;
            (Reverse(is_folder), entry.name.to_lowercase())
        });
        self.finish(
            place,
            Open {
                entries,
                skipped,
                has_more,
                ..Open::default()
            },
        );
    }

    /// Why a folder was not read.
    pub fn set_problem(&mut self, place: &Place, problem: &str) {
        self.finish(
            place,
            Open {
                problem: Some(problem.to_owned()),
                ..Open::default()
            },
        );
    }

    fn finish(&mut self, place: &Place, read: Open) {
        if let Some(open) = self.open.get_mut(place) {
            *open = read;
        }
    }

    /// The item whose button has this number in the last tree.
    pub fn item(&self, number: u16) -> Option<Item> {
        let mut items = self.numbers.values();
        let item = items.find(|(found, _)| *found == number);
        item.map(|(_, item)| item.clone())
    }

    /// The tree of the panel.
    pub fn draw(&mut self) -> Node {
        let mut lines = Lines::default();
        for root in &self.roots {
            let place = Place {
                root: root.handle,
                path: String::new(),
            };
            let mut same = self.roots.iter().filter(|other| other.name == root.name);
            let name = match &root.path {
                Some(path) if same.nth(1).is_some() => path,
                _ => &root.name,
            };
            if root.missing {
                lines.add(0, &strings::missing(&name), WARNING, None);
            } else {
                self.folder(&place, name, 0, &mut lines);
            }
        }
        if self.roots.is_empty() {
            lines.add(0, strings::NO_FOLDER, MUTED, None);
        }
        if lines.left > 0 {
            let text = strings::more_lines(&lines.left);
            lines.shown.push((text, MUTED, None));
        }
        self.number(lines.shown)
    }

    /// The line of a folder, and those of what is in it if it is open.
    fn folder(&self, place: &Place, name: &str, level: usize, lines: &mut Lines) {
        let open = self.open.get(place);
        let mark = if open.is_some() {
            '\u{25be}'
        } else {
            '\u{25b8}'
        };
        let item = Some(Item::Folder(place.clone()));
        lines.add(level, &format!("{mark} {name}"), TEXT, item);
        let Some(open) = open else {
            return;
        };
        let level = level + 1;
        if let Some(problem) = &open.problem {
            lines.add(level, problem, WARNING, None);
        }
        // They stand first, since the lines after them may not fit.
        if open.has_more {
            let text = strings::only_first(&MOST_READ);
            lines.add(level, &text, MUTED, None);
        }
        if open.skipped > 0 {
            let count = open.skipped;
            let names = if count == 1 {
                strings::NAME
            } else {
                strings::NAMES
            };
            let text = strings::not_utf_8(&count, &names);
            lines.add(level, &text, WARNING, None);
        }
        for entry in &open.entries {
            let name = &*entry.name;
            match entry.kind {
                EntryKind::Folder => self.folder(&place.join(name), name, level, lines),
                EntryKind::File => {
                    let item = Some(Item::File(place.join(name)));
                    lines.add(level, &format!("  {name}"), TEXT, item);
                }
                // Pleat does not follow it.
                EntryKind::Link => {
                    lines.add(level, &strings::link(&name), MUTED, None);
                }
                EntryKind::Other => lines.add(level, &format!("  {name}"), MUTED, None),
            }
        }
    }

    /// The nodes of the lines. Each item gets the number that it had, or a new
    /// one.
    fn number(&mut self, lines: Vec<Line>) -> Node {
        let count = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        if self.last > u16::MAX - count {
            self.numbers.clear();
            self.last = 0;
        }
        let mut before = std::mem::take(&mut self.numbers);
        let nodes = lines.into_iter().map(|(text, style, item)| {
            let node = Node::text(text).style(style);
            let Some(item) = item else {
                return node;
            };
            let place = item.place().clone();
            let number = before.remove(&place).map_or_else(
                || {
                    self.last += 1;
                    self.last
                },
                |(number, _)| number,
            );
            self.numbers.insert(place, (number, item));
            Node::button(number, vec![node])
        });
        Node::column(nodes.collect())
    }
}

/// A text with its style, and what a press of it does.
type Line = (String, u32, Option<Item>);

#[derive(Default)]
struct Lines {
    shown: Vec<Line>,
    /// The bytes of the texts.
    size: usize,
    /// How many did not fit.
    left: usize,
}

impl Lines {
    fn add(&mut self, level: usize, text: &str, style: u32, item: Option<Item>) {
        let text = "  ".repeat(level) + text;
        let fits = self.shown.len() < MOST_LINES && self.size + text.len() <= MOST_TEXT;
        // Nothing after the first one that is left out.
        if self.left > 0 || !fits {
            self.left += 1;
            return;
        }
        self.size += text.len();
        self.shown.push((text, style, item));
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugin_sdk::{Entry, EntryKind, Node, Root};

    use super::{Files, Item, MOST_LINES, MOST_READ, Place};

    fn root(handle: u64, name: &str, missing: bool) -> Root {
        Root {
            handle,
            name: name.to_owned(),
            path: Some(format!("/{handle}/{name}")),
            missing,
        }
    }

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            name: name.to_owned(),
            kind,
            size: 0,
        }
    }

    fn place(root: u64, path: &str) -> Place {
        Place {
            root,
            path: path.to_owned(),
        }
    }

    /// The text of each line; one that is no button has a `!` before it.
    fn lines(tree: &Node) -> Vec<String> {
        let lines = tree.children().iter();
        let lines = lines.map(|line| match line.children() {
            [] => format!("!{}", line.content()),
            [text, ..] => text.content().to_owned(),
        });
        lines.collect()
    }

    /// The number of the item at `place`.
    fn number(files: &Files, place: &Place) -> Option<u16> {
        files.numbers.get(place).map(|(number, _)| *number)
    }

    fn opened() -> Files {
        let mut files = Files::default();
        files.set_roots(vec![root(1, "a", false), root(2, "b", true)]);
        files.toggle(place(1, ""));
        let entries = vec![
            entry("B.txt", EntryKind::File),
            entry("a.txt", EntryKind::File),
            entry("in", EntryKind::Folder),
            entry("link", EntryKind::Link),
            entry("pipe", EntryKind::Other),
        ];
        files.set(&place(1, ""), entries, 0, false);
        files
    }

    #[test]
    fn a_folder_shows_its_folders_and_then_its_files_by_name() {
        let mut files = Files::default();
        assert_eq!(lines(&files.draw()), ["!No folder is open"]);
        let mut files = opened();
        let expected = [
            "\u{25be} a",
            "  \u{25b8} in",
            "    a.txt",
            "    B.txt",
            "!    link (link)",
            "!    pipe",
            "!b (missing)",
        ];
        assert_eq!(lines(&files.draw()), expected);
        assert_eq!(files.waiting(), []);
    }

    #[test]
    fn folders_with_one_name_show_their_paths() {
        let mut files = Files::default();
        let roots = [(1, "a"), (2, "a"), (3, "b")];
        files.set_roots(roots.map(|(handle, name)| root(handle, name, false)).into());
        let expected = ["\u{25b8} /1/a", "\u{25b8} /2/a", "\u{25b8} b"];
        assert_eq!(lines(&files.draw()), expected);
    }

    #[test]
    fn an_item_keeps_its_number() {
        let mut files = opened();
        files.draw();
        let file = place(1, "a.txt");
        let before = number(&files, &file);
        let item = before.and_then(|number| files.item(number));
        assert_eq!(item, Some(Item::File(file.clone())));
        files.toggle(place(1, "in"));
        assert_eq!(files.waiting(), [place(1, "in")]);
        files.set(
            &place(1, "in"),
            vec![entry("new", EntryKind::File)],
            0,
            false,
        );
        files.draw();
        assert_eq!(number(&files, &file), before);
        let new = number(&files, &place(1, "in/new"));
        assert!(new.is_some() && new != before);
        // Many trees later there is no number left, and all begin anew.
        files.last = u16::MAX - 2;
        files.draw();
        let mut numbers: Vec<_> = files.numbers.values().map(|(number, _)| *number).collect();
        numbers.sort_unstable();
        assert_eq!(numbers, [1, 2, 3, 4, 5]);
        assert_eq!(files.item(9), None);
    }

    #[test]
    fn a_folder_closes_with_all_that_is_in_it() {
        let mut files = opened();
        for path in ["in", "in/deep", "into"] {
            files.toggle(place(1, path));
        }
        files.toggle(place(1, "in"));
        let left: Vec<_> = files.open.keys().map(|place| &*place.path).collect();
        assert_eq!(left, ["", "into"]);
        files.toggle(place(1, ""));
        assert!(files.open.is_empty());
    }

    #[test]
    fn a_folder_that_was_not_read_closes_when_the_user_stops() {
        let mut files = opened();
        files.read_again();
        files.toggle(place(1, "in"));
        files.stop();
        assert_eq!(files.waiting(), []);
        let left: Vec<_> = files.open.keys().map(|place| &*place.path).collect();
        assert_eq!(left, [""]);
    }

    #[test]
    fn folders_that_leave_the_window_are_forgotten_and_the_others_read_again() {
        let mut files = opened();
        files.set_roots(vec![root(1, "a", false), root(3, "c", false)]);
        files.toggle(place(3, ""));
        files.set_problem(&place(3, ""), "no");
        assert_eq!(files.waiting(), []);
        files.set_roots(vec![root(3, "c", false)]);
        files.read_again();
        assert_eq!(files.waiting(), [place(3, "")]);
        // Until then it shows what it was.
        assert_eq!(lines(&files.draw()), ["\u{25be} c", "!  no"]);
        files.set_roots(vec![root(3, "c", true)]);
        assert!(files.open.is_empty());
        // The job may have read one that has gone meanwhile.
        files.set(&place(3, ""), Vec::new(), 0, false);
        assert!(files.open.is_empty());
    }

    #[test]
    fn a_tree_fits_what_the_window_draws() {
        for (count, name) in [(MOST_LINES * 2, "a"), (1_000, &*"a".repeat(200))] {
            let mut files = opened();
            let entries = (0..count).map(|index| entry(&format!("{name}{index}"), EntryKind::File));
            files.set(&place(1, ""), entries.collect(), 2, true);
            let lines = lines(&files.draw());
            assert!(lines.len() <= MOST_LINES + 1);
            assert!(lines.iter().map(String::len).sum::<usize>() < 64 * 1024);
            // What the user cannot see otherwise is at the start.
            let first = ["!  Only the first 10000 entries", "!  2 names not in UTF-8"];
            assert_eq!(lines[1..3], first);
            let left = count + 4 - (lines.len() - 1);
            let last = format!("!{left} more lines do not fit");
            assert_eq!(lines.last(), Some(&last));
        }
    }

    #[test]
    fn a_folder_keeps_no_more_entries_than_the_plugin_reads() {
        for (count, is_cut) in [(MOST_READ, false), (MOST_READ + 1, true)] {
            let mut files = opened();
            let entries = (0..count).map(|index| entry(&index.to_string(), EntryKind::File));
            files.set(&place(1, ""), entries.collect(), 1, false);
            assert_eq!(files.open[&place(1, "")].entries.len(), MOST_READ);
            let lines = lines(&files.draw());
            let says = |text: &str| lines.iter().any(|line| line == text);
            assert_eq!(says("!  Only the first 10000 entries"), is_cut);
            assert!(says("!  1 name not in UTF-8"));
        }
    }
}

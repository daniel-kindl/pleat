//! The folders that the user knows (plan increment 12n2, R-028), in
//! `data/folders.toml`. `docs/plan.md` 12n describes the format.
//!
//! A provider of workspaces names folders of its own choice. Only the ones here
//! are used without a question.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global};
use toml::{Table, Value};

use super::format::{self, Unusable};
use super::kept::Kept;

const VERSION: i64 = 1;

/// What names the file in the environment, for the smoke suite, and in `data/`.
const FILE: (&str, &str) = ("PLEAT_FOLDERS_FILE", "folders.toml");

/// The most folders in each list. The oldest one goes.
const MOST: usize = 1_000;

/// The one used last is at the end of each list. A path is compared as it is
/// written: to follow a link would touch a folder that the user may not know.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct KnownFolders {
    /// The user opened them, so plugins may read them.
    opened: Vec<Opened>,
    /// The user let Pleat show them for this provider, by its identifier.
    shown: Vec<(String, PathBuf)>,
}

/// A folder that the user opened.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Opened {
    path: PathBuf,
    /// Where it was without a link on the way. If the path leads elsewhere later,
    /// no plugin reads it. None until Pleat has looked: it is not trusted before.
    real: Option<PathBuf>,
}

/// What Pleat does with a folder that a provider names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// The user opened it himself before.
    Opened,
    /// The user said for this provider that it may be shown.
    Shown,
    /// Pleat has to ask, and must not look at it before.
    Unknown,
}

impl KnownFolders {
    /// Reads the text of the file. A key that it does not know changes nothing.
    fn parse(text: &str) -> Result<Self, Unusable> {
        let table = format::read_version(text, VERSION)?;
        let read = || {
            Some(Self {
                opened: format::read_each(&table, "opened", read_opened)?,
                shown: format::read_each(&table, "shown", read_shown)?,
            })
        };
        let mut known = read().ok_or(Unusable::Broken)?;
        keep_newest(&mut known.opened);
        keep_newest(&mut known.shown);
        Ok(known)
    }

    fn to_text(&self) -> String {
        let opened = self.opened.iter().filter_map(|folder| {
            let mut table = write_folder(&folder.path)?;
            format::write_real(&mut table, folder.real.as_deref());
            Some(table)
        });
        let shown = self.shown.iter().filter_map(|(provider, path)| {
            let mut table = write_folder(path)?;
            table.insert("provider".to_owned(), Value::String(provider.clone()));
            Some(table)
        });
        let array = |tables: Vec<Table>| {
            let tables = tables.into_iter().map(Value::Table);
            Value::Array(tables.collect())
        };
        let table = [
            ("version", Value::Integer(VERSION)),
            ("opened", array(opened.collect())),
            ("shown", array(shown.collect())),
        ];
        format::to_table(table).to_string()
    }

    fn trust(&self, provider: &str, path: &Path) -> Trust {
        let is_same = |known: &Path| known.as_os_str() == path.as_os_str();
        if self.real_path(path).is_some() {
            return Trust::Opened;
        }
        let mut shown = self.shown.iter();
        if shown.any(|(by, known)| by == provider && is_same(known)) {
            Trust::Shown
        } else {
            Trust::Unknown
        }
    }

    fn add_opened(&mut self, path: &Path) {
        self.opened
            .retain(|known| known.path.as_os_str() != path.as_os_str());
        self.opened.push(Opened {
            path: path.to_path_buf(),
            real: None,
        });
        keep_newest(&mut self.opened);
    }

    fn real_path(&self, path: &Path) -> Option<&Path> {
        let mut opened = self.opened.iter();
        let known = opened.find(|known| known.path.as_os_str() == path.as_os_str())?;
        known.real.as_deref()
    }

    /// Keeps the first answer until the user opens the folder again.
    fn set_real_path(&mut self, path: &Path, real: &Path) {
        let mut opened = self.opened.iter_mut();
        let known = opened.find(|known| known.path.as_os_str() == path.as_os_str());
        if let Some(known) = known {
            known.real.get_or_insert_with(|| real.to_path_buf());
        }
    }

    fn add_shown(&mut self, provider: &str, path: &Path) {
        self.shown
            .retain(|(by, known)| by != provider || known.as_os_str() != path.as_os_str());
        self.shown.push((provider.to_owned(), path.to_path_buf()));
        keep_newest(&mut self.shown);
    }
}

fn keep_newest<T>(list: &mut Vec<T>) {
    list.drain(..list.len().saturating_sub(MOST));
}

fn read_opened(table: &Table) -> Option<Opened> {
    Some(Opened {
        path: format::read_path(table)?,
        real: format::read_real(table).ok()?,
    })
}

fn read_shown(table: &Table) -> Option<(String, PathBuf)> {
    let provider = table.get("provider")?.as_str()?.to_owned();
    Some((provider, format::read_path(table)?))
}

fn write_folder(path: &Path) -> Option<Table> {
    let (key, path) = format::path_entry(path)?;
    Some(format::to_table([(key, Value::String(path))]))
}

/// The folders of this process. Without a file, as in safe mode, they are
/// forgotten when it ends.
#[derive(Default)]
struct Shared {
    known: KnownFolders,
    file: Option<Arc<Kept>>,
    /// Counts the texts to write.
    number: u64,
}

impl Global for Shared {}

/// What `data/folders.toml` held at the start, for [`keep`](Self::keep).
pub struct Folders(KnownFolders, Kept);

impl Folders {
    /// Reads the file. A smoke run has one only if the suite names it.
    pub fn at_start(is_driven: bool) -> Option<Self> {
        let (known, file) = Kept::at_start(is_driven, FILE, KnownFolders::parse)?;
        Some(Self(known, file))
    }

    /// Knows the folders from now on.
    pub fn keep(self, cx: &mut App) {
        cx.set_global(Shared {
            known: self.0,
            file: Some(Arc::new(self.1)),
            number: 0,
        });
        // The last write may still wait when the app ends.
        cx.on_app_quit(|cx| {
            if let Some((file, number, text)) = cx.global::<Shared>().next() {
                file.write(number, text);
            }
            std::future::ready(())
        })
        .detach();
    }
}

impl Shared {
    /// What to write now, with its number.
    fn next(&self) -> Option<(Arc<Kept>, u64, String)> {
        let file = self.file.clone()?;
        Some((file, self.number, self.known.to_text()))
    }
}

/// What the user said about the folder that `provider` names.
pub fn trust(provider: &str, path: &Path, cx: &App) -> Trust {
    let shared = cx.try_global::<Shared>();
    shared.map_or(Trust::Unknown, |shared| shared.known.trust(provider, path))
}

/// The user opened a folder himself.
pub fn opened(path: &Path, cx: &mut App) {
    change(cx, |known| known.add_opened(path));
}

/// Where the folder was, without a link on the way, when the user opened it.
pub fn real_path(path: &Path, cx: &App) -> Option<PathBuf> {
    let shared = cx.try_global::<Shared>()?;
    shared.known.real_path(path).map(Path::to_path_buf)
}

/// The first look since the user opened the folder found it there.
pub fn set_real_path(path: &Path, real: &Path, cx: &mut App) {
    change(cx, |known| known.set_real_path(path, real));
}

/// The user lets Pleat show these folders that `provider` names.
pub fn shown(provider: &str, paths: &[PathBuf], cx: &mut App) {
    change(cx, |known| {
        for path in paths {
            known.add_shown(provider, path);
        }
    });
}

/// Changes what is known, and writes it at once: Pleat must not ask again after
/// a crash, and the user opens few folders.
fn change(cx: &mut App, change: impl FnOnce(&mut KnownFolders)) {
    let shared = cx.default_global::<Shared>();
    change(&mut shared.known);
    shared.number += 1;
    if let Some((file, number, text)) = shared.next() {
        let write = cx.background_executor();
        write
            .spawn(async move { file.write(number, text) })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pleat_fixtures::Damage;

    use super::{KnownFolders, MOST, Trust, Unusable};

    /// An absolute path on each system.
    fn path(name: &str) -> PathBuf {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        PathBuf::from(root).join(name)
    }

    fn known() -> KnownFolders {
        let mut known = KnownFolders::default();
        known.add_opened(&path("notes"));
        known.set_real_path(&path("notes"), &path("real"));
        known.add_shown("a.b.c", &path("shared"));
        known
    }

    #[test]
    fn a_folder_is_known_for_its_provider_and_as_it_is_written() {
        let known = known();
        for (provider, name, trust) in [
            ("a.b.c", "notes", Trust::Opened),
            ("d.e.f", "notes", Trust::Opened),
            ("a.b.c", "shared", Trust::Shown),
            ("d.e.f", "shared", Trust::Unknown),
            ("a.b.c", "Notes", Trust::Unknown),
            // Another folder, if `notes` is a link.
            ("a.b.c", "notes/", Trust::Unknown),
            ("a.b.c", "notes/more", Trust::Unknown),
        ] {
            assert_eq!(
                known.trust(provider, &path(name)),
                trust,
                "{provider} {name}"
            );
        }
    }

    /// AC-044: a damaged file is not used, or gives folders that Pleat can write
    /// and read again.
    #[test]
    fn a_damaged_file_is_not_used_or_comes_back() {
        let parts = [
            "[",
            "]",
            "[[opened]]\n",
            "[[shown]]\n",
            "=",
            "\"",
            "\n",
            "\\",
            "\0",
            "2",
            "\u{e9}",
            " ",
            "path_bytes = \"2f6\"\n",
        ];
        let text = known().to_text();
        let mut used = 0;
        for seed in 0..20_000 {
            let text = Damage::new(seed, &parts).text(&text);
            if let Ok(known) = KnownFolders::parse(&text) {
                used += 1;
                assert_eq!(KnownFolders::parse(&known.to_text()), Ok(known), "{text}");
            }
        }
        assert!(used > 200, "{used} used");
    }

    #[test]
    fn the_newest_folders_are_kept() {
        let mut known = known();
        known.add_opened(&path("second"));
        known.add_opened(&path("notes"));
        let opened: Vec<_> = known
            .opened
            .iter()
            .map(|known| known.path.clone())
            .collect();
        assert_eq!(opened, [path("second"), path("notes")]);
        for index in 0..MOST {
            let folder = path(&index.to_string());
            known.add_opened(&folder);
            known.set_real_path(&folder, &folder);
            known.add_shown("a.b.c", &path(&index.to_string()));
        }
        assert_eq!((known.opened.len(), known.shown.len()), (MOST, MOST));
        assert_eq!(known.trust("a.b.c", &path("notes")), Trust::Unknown);
        assert_eq!(known.trust("a.b.c", &path("shared")), Trust::Unknown);
        assert_eq!(known.trust("a.b.c", &path("0")), Trust::Opened);
    }

    /// Until the user opens the folder again. Without a place, it is not trusted.
    #[test]
    fn the_first_real_path_of_a_folder_is_kept() {
        let mut known = known();
        let notes = path("notes");
        let trust = |known: &KnownFolders| known.trust("a.b.c", &notes);
        known.set_real_path(&notes, &path("other"));
        assert_eq!(known.real_path(&notes), Some(&*path("real")));
        assert_eq!(trust(&known), Trust::Opened);
        known.add_opened(&notes);
        assert_eq!(known.real_path(&notes), None);
        assert_eq!(trust(&known), Trust::Unknown);
        known.set_real_path(&notes, &path("other"));
        assert_eq!(known.real_path(&notes), Some(&*path("other")));
        // Only the user can add a folder.
        known.set_real_path(&path("new"), &path("new"));
        assert_eq!(known.trust("a.b.c", &path("new")), Trust::Unknown);
    }

    #[test]
    fn the_folders_come_back_from_their_text() {
        let mut known = known();
        known.add_opened(&path("pending"));
        assert_eq!(KnownFolders::parse(&known.to_text()), Ok(known));
        let none = KnownFolders::default();
        assert_eq!(KnownFolders::parse(&none.to_text()), Ok(none));
    }

    /// The text that the first version writes: later ones have to read it. It does
    /// not say where a folder was, so the user has to open it again.
    #[test]
    fn the_first_version_of_the_format_is_read() {
        let [notes, shared] = ["notes", "shared"].map(|name| path(name).display().to_string());
        let text = format!(
            "version = 1\nlater = 1\n[[opened]]\npath = '{notes}'\n[[shown]]\nprovider = \"a.b.c\"\npath = '{shared}'\n"
        );
        let mut known = known();
        known.add_opened(&path("notes"));
        assert_eq!(known.trust("a.b.c", &path("notes")), Trust::Unknown);
        assert_eq!(KnownFolders::parse(&text), Ok(known));
    }

    #[test]
    fn a_file_that_is_wrong_is_not_used() {
        let parse = KnownFolders::parse;
        assert_eq!(parse("version = 2"), Err(Unusable::Version));
        for text in [
            "",
            "version = ",
            "version = 1\nopened = 1",
            "version = 1\n[[opened]]\npath = \"notes\"",
            "version = 1\n[[opened]]\nname = \"notes\"",
            "version = 1\n[[opened]]\npath = \"/notes\"\nreal = \"notes\"",
            "version = 1\n[[shown]]\npath = \"/shared\"",
        ] {
            assert_eq!(parse(text), Err(Unusable::Broken), "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_utf_8_comes_back() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let mut known = known();
        let folder = OsStr::from_bytes(b"/\xfe").as_ref();
        known.add_opened(folder);
        known.set_real_path(folder, folder);
        let text = known.to_text();
        assert!(text.contains("path_bytes = \"2ffe\""), "{text}");
        assert!(text.contains("real_bytes = \"2ffe\""), "{text}");
        assert_eq!(KnownFolders::parse(&text), Ok(known));
    }
}

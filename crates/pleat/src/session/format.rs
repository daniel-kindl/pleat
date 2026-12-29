//! The text of `data/session.toml` (R-029): plain data, without a window.
//! `docs/plan.md` 12i describes the format, which later versions of Pleat have
//! to read.

use std::path::{Path, PathBuf};

use toml::{Table, Value};

const VERSION: i64 = 1;

/// The largest place and size of a window that Pleat takes from the file, in
/// logical pixels, and the least size.
pub const FARTHEST: i64 = 100_000;
pub const LEAST: i64 = 50;

/// The windows in the order of their use, the one used last at the end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub windows: Vec<WindowState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// The left and the top edge, the width and the height, in logical pixels:
    /// of the window when it is neither maximized nor in fullscreen mode.
    pub bounds: [i64; 4],
    pub mode: Mode,
    /// The document list is open.
    pub list: bool,
    /// The pane with the focus.
    pub focus: usize,
    /// None for a window with an untitled document alone.
    pub panes: Vec<PaneState>,
    pub folders: Vec<FolderState>,
    /// The workspace that the folders are of.
    pub workspace: Option<WorkspaceState>,
}

/// A workspace of a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceState {
    /// By its identifier.
    pub provider: String,
    /// The name that the provider gave it.
    pub id: String,
    /// What the user sees.
    pub title: String,
}

/// A folder of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderState {
    pub path: PathBuf,
    /// The user opened it. Else a provider of workspaces named it and the user
    /// let Pleat show it, which gives no plugin its files.
    pub opened: bool,
    /// Where it was without a link on the way when the user opened it. None until
    /// Pleat has looked.
    pub real: Option<PathBuf>,
}

impl FolderState {
    /// Whether `other` is the same folder of a window, wherever it is.
    pub fn is_same(&self, other: &Self) -> bool {
        (&self.path, self.opened) == (&other.path, other.opened)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneState {
    /// The tab that it shows.
    pub shown: usize,
    /// Never empty.
    pub tabs: Vec<TabState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabState {
    pub path: PathBuf,
    pub place: Place,
}

/// Where the user was in a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Both in bytes of the text.
    pub caret: usize,
    pub anchor: usize,
    /// The first line that shows.
    pub line: usize,
}

/// Why Pleat does not use a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// Another version of Pleat wrote it.
    Version,
    Broken,
}

impl Mode {
    const ALL: [(Self, &str); 3] = [
        (Self::Normal, "normal"),
        (Self::Maximized, "maximized"),
        (Self::Fullscreen, "fullscreen"),
    ];
}

impl Session {
    /// Reads the text of the file. A key that it does not know changes nothing.
    pub fn parse(text: &str) -> Result<Self, Unusable> {
        let table = read_version(text, VERSION)?;
        let windows = read_each(&table, "windows", read_window);
        windows
            .map(|windows| Self { windows })
            .ok_or(Unusable::Broken)
    }

    pub fn to_text(&self) -> String {
        let windows = self.windows.iter().map(write_window).collect();
        let table = [
            ("version", Value::Integer(VERSION)),
            ("windows", Value::Array(windows)),
        ];
        to_table(table).to_string()
    }
}

/// The keys of a file that has to have this version.
pub(super) fn read_version(text: &str, version: i64) -> Result<Table, Unusable> {
    let table: Table = text.parse().map_err(|_| Unusable::Broken)?;
    match table.get("version").and_then(Value::as_integer) {
        Some(known) if known == version => Ok(table),
        Some(_) => Err(Unusable::Version),
        None => Err(Unusable::Broken),
    }
}

/// The tables of the list `key`; none if there is no such list. None at all if
/// one of them is wrong.
pub(super) fn read_each<T>(
    table: &Table,
    key: &str,
    read: fn(&Table) -> Option<T>,
) -> Option<Vec<T>> {
    let Some(list) = table.get(key) else {
        return Some(Vec::new());
    };
    let list = list.as_array()?.iter();
    list.map(|value| read(value.as_table()?)).collect()
}

/// The number at `key`, or 0.
fn read_number(table: &Table, key: &str) -> Option<usize> {
    let Some(value) = table.get(key) else {
        return Some(0);
    };
    usize::try_from(value.as_integer()?).ok()
}

fn read_window(table: &Table) -> Option<WindowState> {
    let bounds = table.get("bounds")?.as_array()?.iter();
    let bounds: Option<Vec<i64>> = bounds.map(Value::as_integer).collect();
    let bounds: [i64; 4] = bounds?.try_into().ok()?;
    let [left, top, width, height] = bounds;
    let is_place = |edge| (-FARTHEST..=FARTHEST).contains(&edge);
    let is_size = |size| (LEAST..=FARTHEST).contains(&size);
    if !(is_place(left) && is_place(top) && is_size(width) && is_size(height)) {
        return None;
    }
    let mode = match table.get("state") {
        None => Mode::Normal,
        Some(state) => {
            let state = state.as_str()?;
            Mode::ALL.iter().find(|(_, name)| *name == state)?.0
        }
    };
    let list = match table.get("list") {
        None => false,
        Some(list) => list.as_bool()?,
    };
    let panes = read_each(table, "panes", read_pane)?;
    let focus = read_number(table, "focus")?;
    Some(WindowState {
        bounds,
        mode,
        list,
        focus: focus.min(panes.len().saturating_sub(1)),
        panes,
        folders: read_each(table, "folders", read_folder)?,
        workspace: match table.get("workspace") {
            None => None,
            Some(workspace) => Some(read_workspace(workspace.as_table()?)?),
        },
    })
}

fn read_workspace(table: &Table) -> Option<WorkspaceState> {
    let text = |key| table.get(key)?.as_str().map(str::to_owned);
    Some(WorkspaceState {
        provider: text("provider")?,
        id: text("id")?,
        title: text("title")?,
    })
}

fn read_folder(table: &Table) -> Option<FolderState> {
    let opened = match table.get("opened") {
        None => false,
        Some(opened) => opened.as_bool()?,
    };
    Some(FolderState {
        path: read_path(table)?,
        opened,
        real: read_real(table).ok()?,
    })
}

/// The real path beside the one of a folder, if there is one.
pub(super) fn read_real(table: &Table) -> Result<Option<PathBuf>, Unusable> {
    let mut real = Table::new();
    for key in ["path", "path_bytes"] {
        if let Some(value) = table.get(real_key(key)) {
            real.insert(key.to_owned(), value.clone());
        }
    }
    if real.is_empty() {
        return Ok(None);
    }
    read_path(&real).map(Some).ok_or(Unusable::Broken)
}

/// Puts the real path beside the one of a folder.
pub(super) fn write_real(table: &mut Table, real: Option<&Path>) {
    if let Some((key, real)) = real.and_then(path_entry) {
        table.insert(real_key(key).to_owned(), Value::String(real));
    }
}

/// The key of the real path, as [`path_entry`] names the one of the path.
fn real_key(key: &str) -> &'static str {
    if key == "path" { "real" } else { "real_bytes" }
}

/// The width of a pane is not read: all panes of a window have the same one.
fn read_pane(table: &Table) -> Option<PaneState> {
    let tabs = read_each(table, "tabs", read_tab)?;
    let shown = read_number(table, "shown")?;
    Some(PaneState {
        shown: shown.min(tabs.len().checked_sub(1)?),
        tabs,
    })
}

pub(super) fn read_path(table: &Table) -> Option<PathBuf> {
    let path = match table.get("path") {
        Some(path) => PathBuf::from(path.as_str()?),
        None => path_of_bytes(table.get("path_bytes")?.as_str()?)?,
    };
    // Any other one would depend on the folder that Pleat starts in.
    path.is_absolute().then_some(path)
}

fn read_tab(table: &Table) -> Option<TabState> {
    Some(TabState {
        path: read_path(table)?,
        place: Place {
            caret: read_number(table, "caret")?,
            anchor: read_number(table, "anchor")?,
            line: read_number(table, "line")?,
        },
    })
}

pub(super) fn to_table<const N: usize>(entries: [(&str, Value); N]) -> Table {
    let entries = entries.into_iter();
    entries
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

fn number(value: usize) -> Value {
    Value::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

fn write_window(window: &WindowState) -> Value {
    let mut modes = Mode::ALL.iter();
    let mode = modes.find(|(mode, _)| *mode == window.mode);
    let bounds = window.bounds.iter().copied().map(Value::Integer).collect();
    let panes = window.panes.iter();
    #[expect(clippy::cast_precision_loss, reason = "a window has few panes")]
    let width = 1. / window.panes.len().max(1) as f64;
    let panes = panes.map(|pane| write_pane(pane, width)).collect();
    let mut table = to_table([
        ("bounds", Value::Array(bounds)),
        (
            "state",
            Value::String(mode.map_or_default(|(_, name)| (*name).to_owned())),
        ),
        ("list", Value::Boolean(window.list)),
        ("focus", number(window.focus)),
        ("panes", Value::Array(panes)),
    ]);
    if !window.folders.is_empty() {
        let folders = window.folders.iter().filter_map(write_folder).collect();
        table.insert("folders".to_owned(), Value::Array(folders));
    }
    if let Some(workspace) = &window.workspace {
        let WorkspaceState {
            provider,
            id,
            title,
        } = workspace;
        let texts = [("provider", provider), ("id", id), ("title", title)];
        let texts = texts.map(|(key, text)| (key, Value::String(text.clone())));
        table.insert("workspace".to_owned(), Value::Table(to_table(texts)));
    }
    Value::Table(table)
}

fn write_folder(folder: &FolderState) -> Option<Value> {
    let (key, path) = path_entry(&folder.path)?;
    let mut table = to_table([
        (key, Value::String(path)),
        ("opened", Value::Boolean(folder.opened)),
    ]);
    write_real(&mut table, folder.real.as_deref());
    Some(Value::Table(table))
}

fn write_pane(pane: &PaneState, width: f64) -> Value {
    let tabs = pane.tabs.iter().filter_map(write_tab).collect();
    Value::Table(to_table([
        ("width", Value::Float(width)),
        ("shown", number(pane.shown)),
        ("tabs", Value::Array(tabs)),
    ]))
}

fn write_tab(tab: &TabState) -> Option<Value> {
    let (key, path) = path_entry(&tab.path)?;
    Some(Value::Table(to_table([
        (key, Value::String(path)),
        ("caret", number(tab.place.caret)),
        ("anchor", number(tab.place.anchor)),
        ("line", number(tab.place.line)),
    ])))
}

/// Whether the file can name `path`: not one of Windows that is no Unicode.
pub fn can_name(path: &Path) -> bool {
    path.is_absolute() && path_entry(path).is_some()
}

pub(super) fn path_entry(path: &Path) -> Option<(&'static str, String)> {
    if let Some(path) = path.to_str() {
        return Some(("path", path.to_owned()));
    }
    bytes_of_path(path).map(|bytes| ("path_bytes", bytes))
}

#[cfg(unix)]
fn bytes_of_path(path: &Path) -> Option<String> {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;

    let mut digits = String::new();
    for byte in path.as_os_str().as_bytes() {
        write!(digits, "{byte:02x}").ok()?;
    }
    Some(digits)
}

#[cfg(unix)]
fn path_of_bytes(digits: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let digit = |digit: u8| char::from(digit).to_digit(16);
    let pairs = digits.as_bytes().chunks(2).map(|pair| match pair {
        [high, low] => u8::try_from(digit(*high)? * 16 + digit(*low)?).ok(),
        _ => None,
    });
    pairs
        .collect::<Option<Vec<u8>>>()
        .map(|bytes| OsString::from_vec(bytes).into())
}

#[cfg(not(unix))]
const fn bytes_of_path(_: &Path) -> Option<String> {
    None
}

#[cfg(not(unix))]
const fn path_of_bytes(_: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pleat_fixtures::Damage;

    use super::{
        FolderState, Mode, PaneState, Place, Session, TabState, Unusable, WindowState,
        WorkspaceState,
    };

    /// An absolute path on each system.
    fn path(name: &str) -> PathBuf {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        PathBuf::from(root).join(name)
    }

    fn tab(name: &str, caret: usize) -> TabState {
        let place = Place {
            caret,
            anchor: caret + 1,
            line: 14,
        };
        TabState {
            path: path(name),
            place,
        }
    }

    fn session() -> Session {
        let window = |mode, panes| WindowState {
            bounds: [-100, 80, 1200, 800],
            mode,
            list: true,
            focus: 1,
            panes,
            folders: Vec::new(),
            workspace: None,
        };
        let pane = |shown, tabs| PaneState { shown, tabs };
        let panes = vec![
            pane(1, vec![tab("a \"1\".txt", 0), tab("é.txt", 7)]),
            pane(0, vec![tab("c.txt", 120)]),
        ];
        let folder = |name, opened| FolderState {
            path: path(name),
            opened,
            real: opened.then(|| path("real")),
        };
        let empty = WindowState {
            focus: 0,
            folders: vec![folder("notes", true), folder("shared", false)],
            workspace: Some(WorkspaceState {
                provider: "a.b.c".to_owned(),
                id: "home \"1\"".to_owned(),
                title: "Home".to_owned(),
            }),
            ..window(Mode::Normal, Vec::new())
        };
        Session {
            windows: vec![empty, window(Mode::Maximized, panes)],
        }
    }

    #[test]
    fn a_session_comes_back_from_its_text() {
        let session = session();
        assert_eq!(Session::parse(&session.to_text()), Ok(session));
        let none = Session::default();
        assert_eq!(Session::parse(&none.to_text()), Ok(none));
    }

    /// The text that the first version writes: later ones have to read it.
    #[test]
    fn the_first_version_of_the_format_is_read() {
        let place = path("a.txt").display().to_string();
        let text = format!(
            r#"
version = 1
later = "a key of a later Pleat"

[[windows]]
bounds = [100, 80, 1200, 800]
state = "fullscreen"
list = true
focus = 0

[[windows.panes]]
width = 0.5
shown = 0

[[windows.panes.tabs]]
path = '{place}'
caret = 120
anchor = 100
line = 14
"#
        );
        let place = Place {
            caret: 120,
            anchor: 100,
            line: 14,
        };
        let tabs = vec![TabState {
            path: path("a.txt"),
            place,
        }];
        let window = WindowState {
            bounds: [100, 80, 1200, 800],
            mode: Mode::Fullscreen,
            list: true,
            focus: 0,
            panes: vec![PaneState { shown: 0, tabs }],
            folders: Vec::new(),
            workspace: None,
        };
        let expected = Session {
            windows: vec![window],
        };
        assert_eq!(Session::parse(&text), Ok(expected));
    }

    #[test]
    fn a_place_after_the_last_pane_or_tab_is_the_last_one() {
        let text = session().to_text();
        let text = text.replace("focus = 1", "focus = 9");
        let text = text.replace("shown = 1", "shown = 9");
        assert_eq!(Session::parse(&text), Ok(session()));
    }

    #[test]
    fn a_file_that_is_wrong_is_not_used() {
        assert_eq!(Session::parse("version = 2"), Err(Unusable::Version));
        let text = session().to_text();
        for (part, wrong) in [
            ("version = 1", ""),
            ("version = 1", "version = 1\nversion = 1"),
            ("1200", "0"),
            ("1200", "1e9"),
            ("-100", "900000"),
            (", 800]", "]"),
            ("\"maximized\"", "\"large\""),
            ("list = true", "list = 1"),
            ("caret = 7", "caret = -7"),
            ("caret = 7", "caret = \"7\""),
            ("opened = true", "opened = 1"),
            ("title = \"Home\"", "title = 1"),
            ("title = \"Home\"", ""),
        ] {
            assert!(text.contains(part), "{part} in {text}");
            let text = text.replacen(part, wrong, 1);
            assert_eq!(Session::parse(&text), Err(Unusable::Broken), "{wrong}");
        }
        let tab = "[[windows.panes.tabs]]\npath = \"a.txt\"";
        let folder = "[[windows.folders]]\npath = \"notes\"";
        for panes in [
            "[[windows.panes]]",
            &format!("[[windows.panes]]\n{tab}"),
            folder,
        ] {
            let text = format!("version = 1\n[[windows]]\nbounds = [0, 0, 900, 650]\n{panes}");
            assert_eq!(Session::parse(&text), Err(Unusable::Broken), "{panes}");
        }
    }

    /// AC-044: a damaged file is not used, or gives a session that Pleat can
    /// write and read again.
    #[test]
    fn a_damaged_session_is_not_used_or_comes_back() {
        let parts = [
            "[",
            "]",
            "[[windows]]\n",
            "{",
            "}",
            "=",
            ",",
            "\"",
            "'",
            "\n",
            "\\",
            "\0",
            "-",
            "9",
            "version = 2\n",
            "path_bytes = \"2f6\"\n",
            "\u{e9}",
        ];
        let text = session().to_text();
        let mut used = 0;
        for seed in 0..20_000 {
            let text = Damage::new(seed, &parts).text(&text);
            let Ok(session) = Session::parse(&text) else {
                continue;
            };
            used += 1;
            for window in &session.windows {
                assert!(window.focus < window.panes.len().max(1), "{text}");
                let panes = &mut window.panes.iter();
                assert!(panes.all(|pane| pane.shown < pane.tabs.len()), "{text}");
            }
            assert_eq!(Session::parse(&session.to_text()), Ok(session), "{text}");
        }
        assert!(used > 200, "{used} used");
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_utf_8_comes_back() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let path = PathBuf::from(OsString::from_vec(b"/a/\xff\x01.txt".to_vec()));
        let mut session = session();
        session.windows[1].panes[1].tabs[0].path = path;
        session.windows[0].folders[0].path = "/b".into();
        session.windows[0].folders[1].path = OsString::from_vec(b"/\xfe".to_vec()).into();
        let text = session.to_text();
        assert!(text.contains("path_bytes = \"2ffe\""), "{text}");
        assert!(
            text.contains("path_bytes = \"2f612fff012e747874\""),
            "{text}"
        );
        assert_eq!(Session::parse(&text), Ok(session));
        let odd = text.replace("747874", "74787");
        assert_eq!(Session::parse(&odd), Err(Unusable::Broken));
    }
}

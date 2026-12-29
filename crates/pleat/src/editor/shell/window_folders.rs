//! The folders of a window (plan increment 12n1, R-028): below the documents in
//! the document list, and with the window in the session.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{ClickEvent, Context, Div, SharedString, Stateful, Window, div, prelude::*, px};
use pleat_config::Token;
use pleat_plugins::{Folder as OpenFolder, Root};

use super::Shell;
use super::label::{Label, folders};
use crate::editor::{CloseFolder, file_picker};
use crate::log;
use crate::session::{self, FolderState, can_name};
use crate::strings;
use crate::theme::color;

/// A folder of the window.
pub(super) struct Folder {
    pub state: FolderState,
    /// None before the first look.
    found: Option<Look>,
    /// The number of that look, or of the last one before the window had it.
    look: u64,
    /// The look that began when the user opened it, until it ends. Only this one
    /// learns its place, since something else can be there at a later one.
    learns_at: Option<u64>,
}

/// What the window knows of a folder since the last look.
#[derive(Clone)]
struct Look {
    /// What the list says beside the name.
    problem: Option<&'static str>,
    /// For the plugins, if the user opened it.
    folder: Option<Arc<OpenFolder>>,
}

impl Look {
    fn is_same(&self, other: &Self) -> bool {
        let folder = |look: &Self| look.folder.as_ref().map(Arc::as_ptr);
        self.problem == other.problem && folder(self) == folder(other)
    }
}

/// What is at the path of a folder. Whether that is the folder that the user opened
/// is decided when the window takes it: another window can have learned the place of
/// the folder meanwhile.
enum Seen {
    Missing,
    /// It is there, but the user did not open it, or the system refuses it.
    Closed,
    Open {
        folder: Arc<OpenFolder>,
        /// Where that folder is, without a link on the way.
        real: Option<PathBuf>,
    },
}

impl Seen {
    /// Looks at the folder of `state`, which `before` was opened for.
    fn at(state: &FolderState, before: Option<Arc<OpenFolder>>) -> Self {
        if !state.opened {
            return match state.path.metadata() {
                Ok(metadata) if metadata.is_dir() => Self::Closed,
                Ok(_) => Self::Missing,
                Err(error) => Self::without(&error),
            };
        }
        // All that is said of an open folder comes from this one handle: something
        // else can have its name a moment later.
        let folder = match OpenFolder::open(&state.path) {
            Ok(folder) => folder,
            Err(error) => return Self::without(&error),
        };
        let real = folder.real_path().ok();
        let folder = match before {
            Some(before) if before.is_same(&folder) => before,
            _ => Arc::new(folder),
        };
        Self::Open { folder, real }
    }

    /// The system gives no folder.
    fn without(error: &io::Error) -> Self {
        match error.kind() {
            // Another thing can have its name.
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Missing,
            _ => Self::Closed,
        }
    }

    fn real(&self) -> Option<&Path> {
        match self {
            Self::Open { real, .. } => real.as_deref(),
            Self::Missing | Self::Closed => None,
        }
    }

    /// Gives the folder only if it is at the place where the user opened it.
    fn compare(self, state: &FolderState) -> Look {
        let is_there = self.real().is_some() && self.real() == state.real.as_deref();
        let is_known = self.real().is_some() && state.real.is_some();
        let (problem, folder) = match self {
            Self::Missing => (Some(strings::FOLDER_MISSING), None),
            Self::Closed => (state.opened.then_some(strings::FOLDER_UNCHECKED), None),
            Self::Open { folder, .. } if is_there => (None, Some(folder)),
            Self::Open { .. } if is_known => (Some(strings::FOLDER_ELSEWHERE), None),
            Self::Open { .. } => (Some(strings::FOLDER_UNCHECKED), None),
        };
        Look { problem, folder }
    }
}

impl Folder {
    /// A folder that the window gets after `looks` looks. None of these is news of
    /// it: the window may have had the same folder before.
    pub const fn new(state: FolderState, looks: u64) -> Self {
        Self {
            state,
            found: None,
            look: looks,
            learns_at: None,
        }
    }

    /// Takes what the look with a number saw, and says whether that is another
    /// thing than before. One that began earlier can end later, and says nothing
    /// new then. `known` is the place that Pleat keeps for the path now. Without it,
    /// the one of the window counts. Without both, the look that began when the user
    /// opened the folder learns it, and the others wait for it.
    fn take(&mut self, look: u64, seen: Seen, known: Option<PathBuf>) -> bool {
        let is_later = self.learns_at.is_some_and(|first| look > first);
        if look <= self.look || is_later {
            return false;
        }
        self.look = look;
        if self.state.opened {
            let real = known.or_else(|| self.state.real.take());
            let learned = seen.real().filter(|_| self.learns_at.is_some());
            self.state.real = real.or_else(|| learned.map(Path::to_path_buf));
        }
        self.learns_at = None;
        let found = seen.compare(&self.state);
        let is_same = self.found.as_ref().is_some_and(|old| old.is_same(&found));
        self.found = Some(found);
        !is_same
    }

    /// What the list says beside the name.
    fn problem(&self) -> Option<&'static str> {
        self.found.as_ref()?.problem
    }

    /// What the plugins may read. Nothing of a folder that only a provider of
    /// workspaces named.
    fn root(&self) -> Option<Root> {
        let found = self.found.as_ref().filter(|_| self.state.opened)?;
        Some(Root {
            path: self.state.path.clone(),
            folder: found.folder.clone(),
        })
    }
}

/// What the last look found for a folder of `folders` in this state. If the user has
/// opened it at another place since, that says nothing.
fn look_of(folders: &[Folder], state: &FolderState) -> Option<Look> {
    let folder = folders.iter().find(|folder| folder.state == *state)?;
    folder.found.clone()
}

/// What the list shows of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLabel {
    pub name: SharedString,
    /// The folder around it, if another one has the same name.
    pub around: Option<SharedString>,
    /// Why no plugin can read it.
    pub problem: Option<&'static str>,
}

impl Shell {
    /// What the list shows of each folder.
    pub fn folder_labels(&self) -> Vec<FolderLabel> {
        let labels = self.folders.iter();
        let labels: Vec<_> = labels.map(|f| Label::of_path(&f.state.path)).collect();
        let around = folders(&labels.iter().collect::<Vec<_>>());
        let labels = labels.into_iter().zip(around).zip(&self.folders);
        let labels = labels.map(|((label, around), folder)| FolderLabel {
            name: label.name,
            around,
            problem: folder.problem(),
        });
        labels.collect()
    }

    /// Asks for a folder, then adds it to the window.
    pub(super) fn open_folder(window: &Window, cx: &mut Context<Self>) {
        let chosen = file_picker::ask_for_folder(cx);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |shell, window, cx| match chosen {
                Ok(Some(path)) => shell.add_folder(path, window, cx),
                Ok(None) => {}
                Err(problem) => {
                    log::error("cannot show the open dialog", &[]);
                    shell.report(problem, cx);
                }
            })
        })
        .detach();
    }

    /// Adds the folder that the user chose, and shows it in the list. It has one
    /// line however often the user opens it.
    fn add_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !can_name(&path) {
            self.report(strings::cannot_open_folder(&path.display()), cx);
            return;
        }
        session::opened(&path, cx);
        let known = self.folders.iter().position(|f| f.state.path == path);
        let index = known.unwrap_or(self.folders.len());
        let state = FolderState {
            path,
            opened: true,
            real: None,
        };
        let mut folder = Folder::new(state, self.looks.get());
        // The one that begins below.
        folder.learns_at = Some(self.looks.get() + 1);
        if known.is_some() {
            self.folders[index] = folder;
        } else {
            self.folders.push(folder);
        }
        self.look_for_folders(window, cx);
        self.open_list(window, cx);
        self.select(self.tabs.len() + index, cx);
    }

    /// Closes the folder that the keyboard was on last in the list, or the only
    /// one.
    pub(super) fn close_folder(
        &mut self,
        _: &CloseFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let only = (self.folders.len() == 1).then_some(0);
        let chosen = self.selected().checked_sub(self.tabs.len());
        match chosen.or(only) {
            Some(index) => self.remove_folder(index, window, cx),
            None if self.folders.is_empty() => {
                self.report(strings::NO_FOLDER.to_owned(), cx);
            }
            None => {
                self.open_list(window, cx);
                self.select(self.tabs.len(), cx);
            }
        }
    }

    pub(super) fn remove_folder(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.selected();
        self.folders.remove(index);
        self.give_folders(window, cx);
        session::changed(cx);
        // The next line takes its place.
        if line > self.tabs.len() + index || line == self.lines() {
            self.select(line - 1, cx);
        } else {
            self.select(line, cx);
        }
    }

    /// Puts `folders` in place of the ones of the window.
    pub(super) fn set_folders(
        &mut self,
        mut folders: Vec<Folder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for folder in &mut folders {
            folder.found = look_of(&self.folders, &folder.state);
        }
        self.folders = folders;
        self.give_folders(window, cx);
        self.look_for_folders(window, cx);
    }

    /// Tells the plugins which folders they can read now.
    fn give_folders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let roots: Vec<_> = self.folders.iter().filter_map(Folder::root).collect();
        // For plugins that start later.
        self.tools
            .update(cx, |tools, _| tools.roots.clone_from(&roots));
        let editor = self.editor().clone();
        editor.update(cx, |editor, cx| {
            editor.in_host_or_say(|host, buffer| host.set_roots(roots, buffer), window, cx);
        });
    }

    /// Finds out which folders are there. A drive of the network can take long.
    pub(super) fn look_for_folders(&self, window: &Window, cx: &Context<Self>) {
        let folders = self.folders.iter().map(|folder| {
            let before = folder.found.as_ref().and_then(|look| look.folder.clone());
            (folder.state.clone(), before)
        });
        let folders: Vec<_> = folders.collect();
        if folders.is_empty() {
            return;
        }
        let number = self.looks.get() + 1;
        self.looks.set(number);
        let looks = cx.background_executor().spawn(async move {
            let looks = folders.into_iter().map(|(state, before)| {
                let seen = Seen::at(&state, before);
                (state, seen)
            });
            looks.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |shell, cx| {
            let looks = looks.await;
            shell.update_in(cx, |shell, window, cx| {
                let mut is_changed = false;
                for (state, seen) in looks {
                    let mut folders = shell.folders.iter_mut();
                    // The user can have changed them meanwhile.
                    let Some(folder) = folders.find(|folder| folder.state.is_same(&state)) else {
                        continue;
                    };
                    let known = session::real_path(&state.path, cx);
                    let learns = folder.learns_at.is_some() && known.is_none();
                    let before = folder.state.real.clone();
                    is_changed |= folder.take(number, seen, known);
                    if before == folder.state.real {
                        continue;
                    }
                    if let Some(real) = folder.state.real.as_ref().filter(|_| learns) {
                        session::set_real_path(&state.path, real, cx);
                    }
                    session::changed(cx);
                }
                if is_changed {
                    shell.give_folders(window, cx);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// The lines of the folders, below a line with their heading.
    pub(super) fn folder_lines(
        &self,
        focused: Option<usize>,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let labels = self.folder_labels();
        if labels.is_empty() {
            return Vec::new();
        }
        let heading = div()
            .id("folders")
            .flex_none()
            .h(px(28.))
            .mt(px(8.))
            .px(px(12.))
            .pt(px(4.))
            .border_t_1()
            .border_color(color(Token::Line, cx))
            .child(strings::FOLDERS);
        let lines = labels.into_iter().enumerate().map(|(index, label)| {
            let line = self.tabs.len() + index;
            self.folder_line(index, label, focused == Some(line), cx)
        });
        [heading].into_iter().chain(lines).collect()
    }

    fn folder_line(
        &self,
        index: usize,
        label: FolderLabel,
        is_selected: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let line = self.tabs.len() + index;
        let path = self.folders[index].state.path.clone();
        let accent = color(Token::Accent, cx);
        let choose = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            window.focus(&shell.list_focus, cx);
            shell.select(line, cx);
        });
        // The lines may have changed since the frame of the click.
        let close = cx.listener(move |shell, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let mut folders = shell.folders.iter();
            if let Some(index) = folders.position(|f| f.state.path == path) {
                shell.remove_folder(index, window, cx);
            }
        });
        let part = |text: SharedString| div().min_w_0().truncate().child(text);
        let problem = label.problem.map(|problem| {
            let part = div().flex_none().text_color(color(Token::Warning, cx));
            part.child(problem)
        });
        Self::list_line()
            .id(("folder", index))
            .when(is_selected, |line| line.border_color(accent))
            .on_click(choose)
            .child(part(label.name).flex_1())
            .children(label.around.map(part))
            .children(problem)
            .child(
                div()
                    .id(("close-folder", index))
                    .flex_none()
                    .w(px(16.))
                    .text_center()
                    .on_click(close)
                    .child("\u{d7}"),
            )
    }

    /// The folders for the session.
    pub(super) fn folder_states(&self) -> Vec<FolderState> {
        self.folders.iter().map(|f| f.state.clone()).collect()
    }
}

impl Label {
    fn of_path(path: &Path) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str());
        Self {
            name: name.to_string_lossy().into_owned().into(),
            folder: path.parent().map(Path::to_path_buf),
            edited: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use super::{Folder, OpenFolder, Seen, look_of};
    use crate::session::FolderState;
    use crate::strings;

    fn state(path: impl Into<PathBuf>) -> FolderState {
        FolderState {
            path: path.into(),
            opened: true,
            real: None,
        }
    }

    fn folder(path: &str) -> Folder {
        Folder::new(state(path), 1)
    }

    /// One that the user has just opened.
    fn opened(path: impl Into<PathBuf>) -> Folder {
        let mut folder = Folder::new(state(path), 0);
        folder.learns_at = Some(1);
        folder
    }

    #[test]
    fn an_older_look_that_ends_later_says_nothing() {
        let mut folder = folder("/a");
        let missing = |is_missing| {
            if is_missing {
                Seen::Missing
            } else {
                Seen::Closed
            }
        };
        let is_missing = |folder: &Folder| folder.problem() == Some(strings::FOLDER_MISSING);
        // It began before the window had the folder.
        assert!(!folder.take(1, missing(true), None) && !is_missing(&folder));
        assert!(folder.take(3, missing(true), None));
        assert!(!folder.take(2, missing(false), None) && is_missing(&folder));
        assert!(folder.take(4, missing(false), None) && !is_missing(&folder));
        // The same again.
        assert!(!folder.take(5, missing(false), None));
    }

    /// The plugins never get a folder that only a provider of workspaces named.
    #[test]
    fn a_plugin_reads_only_what_the_user_opened() {
        let path = std::env::temp_dir();
        for opened in [true, false] {
            let state = FolderState {
                opened,
                ..state(&*path)
            };
            let seen = Seen::at(&state, None);
            assert_eq!(matches!(seen, Seen::Closed), !opened);
            assert_eq!(matches!(seen, Seen::Open { .. }), opened);
            let mut shown = Folder::new(state, 0);
            shown.learns_at = Some(1);
            shown.take(1, seen, None);
            // Also if a look had opened it.
            if let Some(found) = &mut shown.found {
                assert_eq!((found.problem, found.folder.is_some()), (None, opened));
                found.folder = OpenFolder::open(&path).ok().map(Arc::new);
                assert!(found.folder.is_some());
            }
            assert_eq!(shown.root().is_some(), opened);
            assert_eq!(shown.state.real.is_some(), opened);
        }
    }

    /// A folder for the test `name`, without a link on the way.
    #[cfg(unix)]
    fn place(name: &str) -> std::io::Result<PathBuf> {
        let place = std::env::temp_dir().canonicalize()?;
        let place = place.join(format!("pleat-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&place)?;
        Ok(place)
    }

    /// Looks again, and says the problem and whether plugins can read the folder.
    #[cfg(unix)]
    fn look(folder: &mut Folder, known: Option<&Path>) -> (Option<&'static str>, bool) {
        let before = folder.found.as_ref().and_then(|look| look.folder.clone());
        let seen = Seen::at(&folder.state, before);
        folder.take(folder.look + 1, seen, known.map(Path::to_path_buf));
        let root = folder.root().and_then(|root| root.folder);
        (folder.problem(), root.is_some())
    }

    #[cfg(unix)]
    const FINE: (Option<&str>, bool) = (None, true);
    #[cfg(unix)]
    const MISSING: (Option<&str>, bool) = (Some(strings::FOLDER_MISSING), false);
    #[cfg(unix)]
    const ELSEWHERE: (Option<&str>, bool) = (Some(strings::FOLDER_ELSEWHERE), false);

    /// Neither at its own place nor at the one of a folder around it.
    #[cfg(unix)]
    #[test]
    fn a_link_that_took_the_place_of_a_folder_is_not_followed() -> std::io::Result<()> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let place = place("elsewhere")?;
        fs::create_dir_all(place.join("around/notes"))?;
        fs::create_dir_all(place.join("other/notes"))?;
        symlink(place.join("around"), place.join("chosen"))?;
        let open = |path: &str| opened(place.join(path));
        // The user can choose a link too.
        let (mut plain, mut chosen) = (open("around/notes"), open("chosen/notes"));
        for folder in [&mut plain, &mut chosen] {
            assert_eq!(look(folder, None), FINE);
            assert_eq!(folder.state.real, Some(place.join("around/notes")));
            assert_eq!(look(folder, None), FINE);
        }
        // The link of the user leads to another folder.
        fs::remove_file(place.join("chosen"))?;
        symlink(place.join("other"), place.join("chosen"))?;
        assert_eq!(look(&mut plain, None), FINE);
        assert_eq!(look(&mut chosen, None), ELSEWHERE);
        // A new folder in the place of the old one, as a new clone makes it.
        fs::remove_dir(place.join("around/notes"))?;
        assert_eq!(look(&mut plain, None), MISSING);
        fs::create_dir(place.join("around/notes"))?;
        assert_eq!(look(&mut plain, None), FINE);
        for at in ["around/notes", "around"] {
            fs::remove_dir(place.join(at))?;
            let to = at.replace("around", "other");
            symlink(place.join(to), place.join(at))?;
            assert_eq!(look(&mut plain, None), ELSEWHERE, "{at}");
            fs::remove_file(place.join(at))?;
        }
        fs::remove_dir_all(place)
    }

    /// A file with its name is no folder either.
    #[test]
    fn a_missing_folder_is_no_refused_one() -> std::io::Result<()> {
        let file = std::env::temp_dir().join(format!("pleat-no-folder-{}", std::process::id()));
        std::fs::write(&file, "")?;
        for path in [&file, &file.join("in"), &file.with_extension("gone")] {
            for opened in [true, false] {
                let state = FolderState {
                    opened,
                    ..state(path)
                };
                assert!(matches!(Seen::at(&state, None), Seen::Missing), "{state:?}");
            }
        }
        std::fs::remove_file(file)
    }

    /// The link can come during the look or after it.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_was_not_there_when_it_was_opened_is_closed() -> std::io::Result<()> {
        let place = place("late")?;
        let mut folder = opened(place.join("notes"));
        assert_eq!(look(&mut folder, None), MISSING);
        assert_eq!(folder.state.real, None);
        std::os::unix::fs::symlink(&place, place.join("notes"))?;
        let unchecked = (Some(strings::FOLDER_UNCHECKED), false);
        assert_eq!(look(&mut folder, None), unchecked);
        std::fs::remove_dir_all(place)
    }

    /// A look that began later can end first, and see a link.
    #[cfg(unix)]
    #[test]
    fn only_the_look_of_the_opening_learns_the_place() -> std::io::Result<()> {
        let place = place("overlap")?;
        std::fs::create_dir(place.join("notes"))?;
        let mut folder = opened(place.join("notes"));
        let first = Seen::at(&folder.state, None);
        std::fs::remove_dir(place.join("notes"))?;
        std::os::unix::fs::symlink(&place, place.join("notes"))?;
        let second = Seen::at(&folder.state, None);
        assert_eq!(second.real(), Some(&*place));
        assert!(!folder.take(2, second, None));
        assert!(folder.root().is_none() && folder.state.real.is_none());
        assert!(folder.take(1, first, None));
        assert_eq!(folder.state.real, Some(place.join("notes")));
        assert_eq!(look(&mut folder, None), ELSEWHERE);
        std::fs::remove_dir_all(place)
    }

    /// The place that Pleat keeps when the look ends counts, not the one of its start.
    #[cfg(unix)]
    #[test]
    fn another_window_can_learn_the_place_during_a_look() -> std::io::Result<()> {
        let place = place("windows")?;
        let mut folder = opened(&*place);
        let seen = Seen::at(&folder.state, None);
        assert!(folder.take(1, seen, Some("/elsewhere".into())));
        assert_eq!(folder.problem(), Some(strings::FOLDER_ELSEWHERE));
        assert!(folder.root().is_some_and(|root| root.folder.is_none()));
        // It stays when the list of known folders has dropped it.
        assert_eq!(folder.state.real.as_deref(), Some(Path::new("/elsewhere")));
        assert_eq!(look(&mut folder, None), ELSEWHERE);
        assert_eq!(look(&mut folder, Some(&*place)), FINE);
        std::fs::remove_dir_all(place)
    }

    /// Another window can have opened the path again, at another place.
    #[test]
    fn a_folder_that_was_opened_elsewhere_gets_no_old_look() {
        let mut folder = opened(std::env::temp_dir());
        let seen = Seen::at(&folder.state, None);
        assert!(folder.take(1, seen, None));
        let (state, folders) = (folder.state.clone(), [folder]);
        assert!(look_of(&folders, &state).is_some_and(|look| look.folder.is_some()));
        let elsewhere = FolderState {
            real: Some("/elsewhere".into()),
            ..state
        };
        assert!(look_of(&folders, &elsewhere).is_none());
    }

    /// Also not when a later look finds out where it is: another one can be there by
    /// then.
    #[test]
    fn a_folder_without_a_known_place_is_closed_until_the_user_opens_it() {
        let path = std::env::temp_dir();
        let unknown = |seen| match seen {
            Seen::Open { folder, .. } => Seen::Open { folder, real: None },
            seen => seen,
        };
        let check = |mut folder: Folder, first: fn(Seen) -> Seen| {
            for look in 1..3 {
                let seen = Seen::at(&folder.state, None);
                assert!(seen.real().is_some());
                folder.take(look, if look == 1 { first(seen) } else { seen }, None);
                assert_eq!(folder.problem(), Some(strings::FOLDER_UNCHECKED));
                assert!(folder.root().is_some_and(|root| root.folder.is_none()));
                assert_eq!(folder.state.real, None);
            }
        };
        check(opened(&*path), unknown);
        // The system refused it.
        check(opened(&*path), |_| {
            Seen::without(&ErrorKind::PermissionDenied.into())
        });
        // One from a session that does not say it.
        check(Folder::new(state(&*path), 0), |seen| seen);
    }

    /// Two spellings that name one place on every system are one folder of the window.
    #[test]
    fn a_folder_has_one_line_for_spellings_of_one_place() {
        for (other, is_same) in [("/a/./b", true), ("/a//b/", true), ("/a/c/../b", false)] {
            assert_eq!(
                folder("/a/b").state.path == Path::new(other),
                is_same,
                "{other}"
            );
        }
    }
}

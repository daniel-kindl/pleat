//! The folders of a window (plan increment 12n1, R-028): below the documents in
//! the document list, and with the window in the session.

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
}

/// What Pleat found at the path of a folder.
#[derive(Clone)]
struct Look {
    is_missing: bool,
    /// The user opened a folder that was elsewhere: a link took its place, or the
    /// place of a folder that it lies in. The user has to say that this is right.
    is_elsewhere: bool,
    /// For the plugins, if the user opened it.
    folder: Option<Arc<OpenFolder>>,
    /// Where the folder is, if Pleat did not know that yet.
    learned: Option<PathBuf>,
}

impl Look {
    /// Looks at the folder of `state`, which `before` was opened for. It was at
    /// `known`, without a link on the way, when the user opened it.
    fn at(state: &FolderState, before: Option<Arc<OpenFolder>>, known: Option<&Path>) -> Self {
        let is_missing = !state.path.is_dir();
        let open = || OpenFolder::open(&state.path).ok();
        let folder = state.opened.then(open).flatten();
        let real = folder.as_ref().and_then(|folder| folder.real_path().ok());
        let is_elsewhere = folder.is_some() && known.is_some() && real.as_deref() != known;
        let folder = folder.filter(|_| !is_elsewhere);
        let learned = real.filter(|_| known.is_none());
        // Another one can have its name now.
        let is_same = |folder: &OpenFolder| before.as_ref().is_some_and(|b| b.is_same(folder));
        let folder = match folder {
            Some(folder) if is_same(&folder) => before,
            folder => folder.map(Arc::new),
        };
        Self {
            is_missing,
            is_elsewhere,
            folder,
            learned,
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        let place = |look: &Self| look.folder.as_ref().map(Arc::as_ptr);
        let problem = |look: &Self| (look.is_missing, look.is_elsewhere);
        problem(self) == problem(other) && place(self) == place(other)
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
        }
    }

    /// Takes what the look with a number found, and says whether that is another
    /// thing than before. One that began earlier can end later, and says nothing
    /// new then.
    fn take(&mut self, look: u64, found: Look) -> bool {
        if look <= self.look {
            return false;
        }
        self.look = look;
        let is_same = self.found.as_ref().is_some_and(|old| old.is_same(&found));
        self.found = Some(found);
        !is_same
    }

    /// What the list says beside the name.
    fn problem(&self) -> Option<&'static str> {
        let look = self.found.as_ref()?;
        if look.is_missing {
            Some(strings::FOLDER_MISSING)
        } else {
            look.is_elsewhere.then_some(strings::FOLDER_ELSEWHERE)
        }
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
        let folder = Folder::new(FolderState { path, opened: true }, self.looks.get());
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
            let mut old = self.folders.iter();
            let old = old.find(|old| old.state == folder.state);
            folder.found = old.and_then(|old| old.found.clone());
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
            let known = session::real_path(&folder.state.path, cx);
            (folder.state.clone(), before, known)
        });
        let folders: Vec<_> = folders.collect();
        if folders.is_empty() {
            return;
        }
        let number = self.looks.get() + 1;
        self.looks.set(number);
        let looks = cx.background_executor().spawn(async move {
            let looks = folders.into_iter().map(|(state, before, known)| {
                let look = Look::at(&state, before, known.as_deref());
                (state, look)
            });
            looks.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |shell, cx| {
            let looks = looks.await;
            shell.update_in(cx, |shell, window, cx| {
                let mut is_changed = false;
                for (state, look) in looks {
                    let mut folders = shell.folders.iter_mut();
                    // The user can have changed them meanwhile.
                    let Some(folder) = folders.find(|folder| folder.state == state) else {
                        continue;
                    };
                    let learned = look.learned.clone().filter(|_| number > folder.look);
                    is_changed |= folder.take(number, look);
                    if let Some(real) = learned {
                        session::set_real_path(&state.path, &real, cx);
                    }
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
    use std::path::Path;
    use std::sync::Arc;

    use super::{Folder, Look, OpenFolder};
    use crate::session::FolderState;

    fn folder(path: &str) -> Folder {
        let path = path.into();
        Folder::new(FolderState { path, opened: true }, 1)
    }

    #[test]
    fn an_older_look_that_ends_later_says_nothing() {
        let mut folder = folder("/a");
        let missing = |is_missing| Look {
            is_missing,
            is_elsewhere: false,
            folder: None,
            learned: None,
        };
        let is_missing = |folder: &Folder| folder.problem().is_some();
        // It began before the window had the folder.
        assert!(!folder.take(1, missing(true)) && !is_missing(&folder));
        assert!(folder.take(3, missing(true)));
        assert!(!folder.take(2, missing(false)) && is_missing(&folder));
        assert!(folder.take(4, missing(false)) && !is_missing(&folder));
        // The same again.
        assert!(!folder.take(5, missing(false)));
    }

    /// The plugins never get a folder that only a provider of workspaces named.
    #[test]
    fn a_plugin_reads_only_what_the_user_opened() {
        let path = std::env::temp_dir();
        for opened in [true, false] {
            let state = FolderState {
                path: path.clone(),
                opened,
            };
            let look = Look::at(&state, None, None);
            assert_eq!((look.is_missing, look.folder.is_some()), (false, opened));
            // Also if a look had opened it.
            let folder = OpenFolder::open(&path).ok().map(Arc::new);
            assert!(folder.is_some());
            let mut shown = Folder::new(state, 0);
            shown.take(1, Look { folder, ..look });
            assert_eq!(shown.root().is_some(), opened);
        }
    }

    /// Neither at its own place nor at the one of a folder around it.
    #[cfg(unix)]
    #[test]
    fn a_link_that_took_the_place_of_a_folder_is_not_followed() -> std::io::Result<()> {
        use std::fs;
        use std::os::unix::fs::symlink;

        let place = std::env::temp_dir().canonicalize()?;
        let place = place.join(format!("pleat-elsewhere-{}", std::process::id()));
        fs::create_dir_all(place.join("around/notes"))?;
        fs::create_dir_all(place.join("other/notes"))?;
        symlink(place.join("around"), place.join("chosen"))?;
        let state = |path: &str| FolderState {
            path: place.join(path),
            opened: true,
        };
        let first = Look::at(&state("around/notes"), None, None);
        let real = first.learned.clone();
        assert_eq!(real, Some(place.join("around/notes")));
        // The user can choose a link too.
        let chosen = Look::at(&state("chosen/notes"), None, None);
        assert_eq!(chosen.learned, real);
        let look = |path| {
            let look = Look::at(&state(path), first.folder.clone(), real.as_deref());
            assert_eq!(look.learned, None);
            (look.is_missing, look.is_elsewhere, look.folder.is_some())
        };
        let (fine, elsewhere) = ((false, false, true), (false, true, false));
        assert_eq!((look("around/notes"), look("chosen/notes")), (fine, fine));
        // The link of the user leads to another folder.
        fs::remove_file(place.join("chosen"))?;
        symlink(place.join("other"), place.join("chosen"))?;
        assert_eq!(
            (look("around/notes"), look("chosen/notes")),
            (fine, elsewhere)
        );
        // A new folder in the place of the old one, as a new clone makes it.
        fs::remove_dir(place.join("around/notes"))?;
        assert_eq!(look("around/notes"), (true, false, false));
        fs::create_dir(place.join("around/notes"))?;
        assert_eq!(look("around/notes"), fine);
        for at in ["around/notes", "around"] {
            fs::remove_dir(place.join(at))?;
            let to = at.replace("around", "other");
            symlink(place.join(to), place.join(at))?;
            assert_eq!(look("around/notes"), elsewhere, "{at}");
            fs::remove_file(place.join(at))?;
        }
        fs::remove_dir_all(place)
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

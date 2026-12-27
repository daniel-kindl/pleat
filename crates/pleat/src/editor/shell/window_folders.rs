//! The folders of a window (plan increment 12n1, R-028): below the documents in
//! the document list, and with the window in the session.

use std::path::{Path, PathBuf};

use gpui::{ClickEvent, Context, Div, SharedString, Stateful, Window, div, prelude::*, px};
use pleat_config::Token;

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
    /// It was not there at the last look.
    is_missing: bool,
    /// The number of that look, or of the last one before the window had it.
    look: u64,
}

impl Folder {
    /// A folder that the window gets after `looks` looks. None of these is news of
    /// it: the window may have had the same folder before.
    pub const fn new(state: FolderState, looks: u64) -> Self {
        Self {
            state,
            is_missing: false,
            look: looks,
        }
    }

    /// Takes what a look found. One that began earlier can end later, and says
    /// nothing new then.
    const fn take(&mut self, look: u64, is_missing: bool) {
        if look > self.look {
            self.look = look;
            self.is_missing = is_missing;
        }
    }
}

/// What the list shows of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLabel {
    pub name: SharedString,
    /// The folder around it, if another one has the same name.
    pub around: Option<SharedString>,
    pub is_missing: bool,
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
            is_missing: folder.is_missing,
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
        self.look_for_folders(cx);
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
            Some(index) => self.remove_folder(index, cx),
            None if self.folders.is_empty() => {
                self.report(strings::NO_FOLDER.to_owned(), cx);
            }
            None => {
                self.open_list(window, cx);
                self.select(self.tabs.len(), cx);
            }
        }
    }

    pub(super) fn remove_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        let line = self.selected();
        self.folders.remove(index);
        session::changed(cx);
        // The next line takes its place.
        if line > self.tabs.len() + index || line == self.lines() {
            self.select(line - 1, cx);
        } else {
            self.select(line, cx);
        }
    }

    /// Finds out which folders are there. A drive of the network can take long.
    pub(super) fn look_for_folders(&self, cx: &Context<Self>) {
        let paths = self.folders.iter().map(|f| f.state.path.clone());
        let paths: Vec<_> = paths.collect();
        if paths.is_empty() {
            return;
        }
        let number = self.looks.get() + 1;
        self.looks.set(number);
        let look = cx.background_executor().spawn(async move {
            let looked = paths.into_iter().map(|path| {
                let is_missing = !path.is_dir();
                (path, is_missing)
            });
            looked.collect::<Vec<_>>()
        });
        cx.spawn(async move |shell, cx| {
            let looked = look.await;
            shell.update(cx, |shell, cx| {
                for (path, is_missing) in looked {
                    let mut folders = shell.folders.iter_mut();
                    if let Some(folder) = folders.find(|f| f.state.path == path) {
                        folder.take(number, is_missing);
                    }
                }
                cx.notify();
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
        let close = cx.listener(move |shell, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            let mut folders = shell.folders.iter();
            if let Some(index) = folders.position(|f| f.state.path == path) {
                shell.remove_folder(index, cx);
            }
        });
        let part = |text: SharedString| div().min_w_0().truncate().child(text);
        let missing = label.is_missing.then(|| {
            let part = div().flex_none().text_color(color(Token::Warning, cx));
            part.child(strings::FOLDER_MISSING)
        });
        Self::list_line()
            .id(("folder", index))
            .when(is_selected, |line| line.border_color(accent))
            .on_click(choose)
            .child(part(label.name).flex_1())
            .children(label.around.map(part))
            .children(missing)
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

    use super::Folder;
    use crate::session::FolderState;

    fn folder(path: &str) -> Folder {
        let path = path.into();
        Folder::new(FolderState { path, opened: true }, 1)
    }

    #[test]
    fn an_older_look_that_ends_later_says_nothing() {
        let mut folder = folder("/a");
        // It began before the window had the folder.
        folder.take(1, true);
        assert!(!folder.is_missing);
        folder.take(3, true);
        folder.take(2, false);
        assert!(folder.is_missing);
        folder.take(4, false);
        assert!(!folder.is_missing);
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

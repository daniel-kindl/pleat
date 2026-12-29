//! The workspace of a window (plan increment 12n2, R-016 and R-028): a provider
//! names it, and its folders take the place of the ones of the window.
//!
//! A provider may name any folder, also one that a file from somebody else
//! names. Until the user knows it, it is only a text: Pleat does not look at it.

use std::path::PathBuf;

use gpui::{Context, SharedString, Window};
use pleat_plugins::{PluginError, Status};

use super::Shell;
use super::window_folders::Folder;
use crate::editor::workspaces::Chosen;
use crate::editor::{OpenWorkspace, SaveWorkspace};
use crate::session::{self, FolderState, Trust, WorkspaceState};
use crate::strings;

/// A workspace that the user chose.
pub(super) struct Opened {
    state: WorkspaceState,
    /// In the order of the provider.
    folders: Vec<PathBuf>,
}

impl Opened {
    /// The folders that the user does not know yet.
    fn unknown(&self, cx: &gpui::App) -> Vec<PathBuf> {
        let folders = self.folders.iter();
        let is_unknown =
            |path: &&PathBuf| session::trust(&self.state.provider, path, cx) == Trust::Unknown;
        folders.filter(is_unknown).cloned().collect()
    }
}

/// Paths for a dialog, each with its number. What the user could not see, or what
/// could change the order of the other characters, stands as its code.
pub(super) fn listed(paths: &[PathBuf]) -> Vec<SharedString> {
    let hides = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    let lines = paths.iter().enumerate().map(|(index, path)| {
        let mut line = format!("{}. ", index + 1);
        for c in path.to_string_lossy().chars() {
            if hides(c) {
                line.extend(c.escape_unicode());
            } else {
                line.push(c);
            }
        }
        line.into()
    });
    lines.collect()
}

/// Whether nobody has the workspace any more.
fn is_gone(error: &PluginError) -> bool {
    matches!(error, PluginError::UnknownWorkspaceProvider(_))
        || error.status() == Some(Status::NotFound as i32)
}

impl Shell {
    pub(super) fn show_workspaces(
        &mut self,
        _: &OpenWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor().clone();
        editor.update(cx, |editor, cx| editor.show_workspaces(window, cx));
    }

    /// Saves the folders of the window: as its workspace, or as a new one with a
    /// title that the user gives.
    pub(super) fn save_workspace(
        &mut self,
        _: &SaveWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(workspace) = self.workspace.clone() {
            self.write_workspace(
                &workspace.provider,
                Some(&workspace.id),
                &workspace.title,
                window,
                cx,
            );
        } else if self.folders.is_empty() {
            self.report(strings::NO_FOLDER.to_owned(), cx);
        } else {
            let editor = self.editor().clone();
            editor.update(cx, |editor, cx| editor.ask_for_workspace(window, cx));
        }
    }

    /// Does what the user chose in the palette.
    pub(super) fn follow_choice(
        &mut self,
        chosen: &Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match chosen {
            Chosen::Open { provider, id } => self.open_workspace(provider, id, window, cx),
            Chosen::Save { provider, title } => {
                self.write_workspace(provider, None, title, window, cx);
            }
        }
    }

    fn write_workspace(
        &mut self,
        provider: &str,
        id: Option<&str>,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let roots = self.folders.iter().map(|f| f.state.path.clone());
        let roots: Vec<_> = roots.collect();
        let editor = self.editor().clone();
        let saved = editor.update(cx, |editor, cx| {
            editor.write_workspace((provider, id), title, &roots, window, cx)
        });
        match saved {
            Ok(id) => {
                self.workspace = Some(WorkspaceState {
                    provider: provider.to_owned(),
                    id,
                    title: title.to_owned(),
                });
                self.report(strings::saved_workspace(&title), cx);
            }
            // It is gone, or its provider: the next time, the user can save a new one.
            Err(Some(error)) if is_gone(&error) => {
                self.workspace = None;
            }
            Err(_) => return,
        }
        session::changed(cx);
    }

    fn open_workspace(
        &mut self,
        provider: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor().clone();
        let content = editor.update(cx, |editor, cx| {
            editor.read_workspace(provider, id, window, cx)
        });
        let Some(content) = content else {
            return;
        };
        let folders = distinct(content.roots);
        let state = WorkspaceState {
            provider: provider.to_owned(),
            id: id.to_owned(),
            title: content.title,
        };
        let opened = Opened { state, folders };
        let unknown = opened.unknown(cx);
        if unknown.is_empty() {
            self.take_workspace(opened, false, window, cx);
        } else {
            let plugin = editor.read(cx).plugin_of(provider, cx);
            self.ask_for_folders(opened, &plugin, listed(&unknown), window, cx);
        }
    }

    /// The user lets Pleat show all folders of the workspace.
    pub(super) fn show_folders(
        &mut self,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unknown = opened.unknown(cx);
        session::shown(&opened.state.provider, &unknown, cx);
        // The list of the known folders has an end, but the answer is for all.
        self.take_workspace(opened, true, window, cx);
    }

    /// Shows the known folders of the workspace, or `shows_all`, in place of the ones
    /// of the window. If it leaves one out, the window does not have this workspace: to
    /// save it would drop the folder.
    pub(super) fn take_workspace(
        &mut self,
        opened: Opened,
        shows_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Opened { state, folders } = opened;
        let (count, looks) = (folders.len(), self.looks.get());
        let folders = folders.into_iter().filter_map(|path| {
            let opened = match session::trust(&state.provider, &path, cx) {
                Trust::Opened => true,
                Trust::Shown => false,
                Trust::Unknown if shows_all => false,
                Trust::Unknown => return None,
            };
            let real = session::real_path(&path, cx);
            Some(Folder::new(FolderState { path, opened, real }, looks))
        });
        let folders = folders.collect();
        self.set_folders(folders, window, cx);
        self.workspace = (self.folders.len() == count).then_some(state);
        self.open_list(window, cx);
        if !self.folders.is_empty() {
            self.select(self.tabs.len(), cx);
        }
        session::changed(cx);
    }
}

/// The folders of a workspace, each once: a window has one line for the spellings of
/// one place.
fn distinct(roots: Vec<String>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    for root in roots.into_iter().map(PathBuf::from) {
        if !folders.contains(&root) {
            folders.push(root);
        }
    }
    folders
}

#[cfg(test)]
mod tests {
    use pleat_plugins::PluginError;

    use super::{distinct, is_gone, listed};

    #[test]
    fn a_workspace_has_a_folder_once() {
        let roots = ["/w/a", "/w/a/", "/w/b", "/w//a", "/w/a"].map(str::to_owned);
        let folders = distinct(roots.into());
        let folders: Vec<_> = folders.iter().map(|path| path.to_str()).collect();
        assert_eq!(folders, [Some("/w/a"), Some("/w/b")]);
    }

    #[test]
    fn a_workspace_is_gone_with_its_provider() {
        let provider = "a.b.c".to_owned();
        assert!(is_gone(&PluginError::UnknownWorkspaceProvider(provider)));
        assert!(!is_gone(&PluginError::Busy));
    }

    #[test]
    fn a_dialog_shows_what_a_path_hides() {
        let paths = ["/a b/é", "/a\u{202e}txt", "/a\n2. /b", "/\u{200b}"].map(Into::into);
        let expected = [
            "1. /a b/é",
            "2. /a\\u{202e}txt",
            "3. /a\\u{a}2. /b",
            "4. /\\u{200b}",
        ];
        assert_eq!(listed(&paths), expected);
    }
}

//! External changes in the editor (plan increment 8e, spec R-011): the
//! watch on the open file, what a change does to the document, and the
//! choices a conflict offers.
//!
//! A clean document whose file changed reloads it; a document with edits
//! keeps them and offers Compare, Reload, Save As and Overwrite; a deleted
//! file leaves the document open, with edits to save. A save over a file
//! that changed happens only through one of those choices.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Context, EventEmitter, Window, WindowBounds, WindowOptions, px, size,
};
use pleat_config::Reload;
use pleat_files::external::{Change, FileWatch, Known};

use super::banner::{self, Banner};
use super::document::read_file_as;
use super::{CompareWithDisk, Editor, Overwrite, ReloadFromDisk, Shell};
use crate::log::{self, Field};

/// Hints of the watcher that arrive this close together are looked at once:
/// a save by another program is often several writes.
const SETTLE: Duration = Duration::from_millis(100);

/// The document has edits that a reload would lose: the window has to ask.
pub(super) struct AskToReload;

impl EventEmitter<AskToReload> for Editor {}

/// How the document stands to its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Standing {
    /// As far as anyone knows, the file holds what the document last read
    /// or saved.
    #[default]
    InStep,
    /// The file changed and the document has no edits: Alt+R reloads it.
    Changed,
    /// The file changed and the document has edits: the conflict choices.
    Conflict,
    /// The file is gone; the document holds its text, to save again.
    Deleted,
}

/// What a look at the file does to the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reaction {
    Nothing,
    Reload,
    OfferReload,
    Conflict,
    Deleted,
}

/// What `change` does to a document that is `clean` (its text is what it
/// read or saved last); `prompt` offers the reload of a clean document in
/// place of doing it.
fn react(change: Change, clean: bool, prompt: bool) -> Reaction {
    match change {
        Change::None => Reaction::Nothing,
        Change::Deleted => Reaction::Deleted,
        Change::Changed if !clean => Reaction::Conflict,
        Change::Changed if prompt => Reaction::OfferReload,
        Change::Changed => Reaction::Reload,
    }
}

/// The standing after an edit, if it changes: a changed file whose
/// document now has edits is a conflict.
fn after_edit(standing: Standing, clean: bool) -> Option<Standing> {
    (standing == Standing::Changed && !clean).then_some(Standing::Conflict)
}

/// The external-change state of the editor's document.
#[derive(Default)]
pub struct External {
    /// The watch on the file, the path it watches, and the file that path
    /// named then: a link pointed elsewhere needs a new watch.
    watch: Option<(PathBuf, Option<PathBuf>, FileWatch)>,
    standing: Standing,
    /// Whether the file went since the document was last in step with it:
    /// a file that comes back and goes again is deleted still.
    deleted: bool,
    /// Whether a clean document offers the reload of its changed file on Alt+R
    /// in place of reloading at once (R-011).
    prompt: bool,
}

impl External {
    /// The state of a new editor; the watch starts with [`Editor::watch`].
    pub fn new(reload: Reload) -> Self {
        Self {
            prompt: reload == Reload::Prompt,
            ..Self::default()
        }
    }

    /// From the next change of the file on.
    pub fn set_reload(&mut self, reload: Reload) {
        self.prompt = reload == Reload::Prompt;
    }
}

impl Editor {
    /// Watches the document's file, unless it is watched already. Each hint
    /// of the watcher looks at the file again.
    pub(super) fn watch_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.target.path().map(Path::to_path_buf) else {
            self.external.watch = None;
            return;
        };
        let resolved = pleat_files::external::watched_file(&path);
        if self
            .external
            .watch
            .as_ref()
            .is_some_and(|(watched, file, _)| *watched == path && *file == resolved)
        {
            return;
        }
        self.external.watch = None;
        let (sender, hints) = async_channel::bounded::<()>(1);
        let watch = match FileWatch::new(&path, move || {
            // Full: a look is due already.
            sender.try_send(()).ok();
        }) {
            Ok(watch) => watch,
            Err(error) => {
                // Without the watch, the check before each save and on
                // window activation still sees a change.
                eprintln!("pleat: cannot watch {}: {error}", path.display());
                log::warning(
                    "cannot watch a file",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                return;
            }
        };
        self.external.watch = Some((path, resolved, watch));
        cx.spawn_in(window, async move |this, cx| {
            // Ends when the watch is dropped, with its sender.
            while hints.recv().await.is_ok() {
                cx.background_executor().timer(SETTLE).await;
                while hints.try_recv().is_ok() {}
                if this.update_in(cx, Editor::check_file).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Looks at the file and reacts to a change.
    pub(super) fn check_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A link pointed elsewhere, or a file that came back: watch where
        // the path leads now.
        self.watch_file(window, cx);
        let change = match self.target.file_change() {
            Ok(Some(change)) => change,
            Ok(None) => return,
            Err(error) => {
                eprintln!("pleat: cannot look at {}: {error}", self.path_display());
                log::warning(
                    "cannot look at a file",
                    &[
                        (
                            "file",
                            Field::Path(self.target.path().unwrap_or(Path::new(""))),
                        ),
                        ("error", Field::Io(&error)),
                    ],
                );
                return;
            }
        };
        let clean = self.buffer.revision() == self.saved_revision;
        match react(change, clean, self.external.prompt) {
            Reaction::Nothing => {
                // Back as it was, as when a change was undone on disk, or
                // gone again after a deleted file came back.
                if matches!(
                    self.external.standing,
                    Standing::Changed | Standing::Conflict
                ) {
                    let back = if self.external.deleted {
                        Standing::Deleted
                    } else {
                        Standing::InStep
                    };
                    self.set_standing(back, cx);
                    // An autosave skipped during the conflict is due again.
                    self.schedule_autosave(window, cx);
                }
            }
            Reaction::Reload => {
                let name = self.document_name();
                if self.reload(window, cx) {
                    self.reloaded(format!("Reloaded {name}: it changed on disk"));
                }
            }
            Reaction::OfferReload => self.set_standing(Standing::Changed, cx),
            Reaction::Conflict => self.set_standing(Standing::Conflict, cx),
            Reaction::Deleted => self.file_deleted(cx),
        }
    }

    /// Whether, as far as anyone knows, the file is as the document last
    /// read or saved it: no choice is open.
    pub(super) fn is_in_step(&self) -> bool {
        self.external.standing == Standing::InStep
    }

    fn set_standing(&mut self, standing: Standing, cx: &mut Context<Self>) {
        if self.external.standing != standing {
            self.external.standing = standing;
            cx.notify();
        }
    }

    /// The file is gone: the document keeps its text, counts as edited so
    /// it is checkpointed and saved, and a save writes the file again.
    fn file_deleted(&mut self, cx: &mut Context<Self>) {
        if self.external.standing == Standing::Deleted {
            return;
        }
        self.target.set_known(Known::Absent);
        // Never the buffer's revision: the text is not on disk.
        self.saved_revision = u64::MAX;
        self.set_standing(Standing::Deleted, cx);
        self.external.deleted = true;
        self.protect_deleted(cx);
    }

    /// A save failed because the file changed on disk.
    pub(super) fn save_conflicted(&mut self, cx: &mut Context<Self>) {
        self.set_standing(Standing::Conflict, cx);
        self.report(
            format!("Not saved: {} changed on disk", self.document_name()),
            cx,
        );
    }

    /// The document was saved, opened or reloaded: it is in step with its
    /// file, which may be another one now.
    pub(super) fn in_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.external.deleted = false;
        self.save_failure = None;
        self.set_standing(Standing::InStep, cx);
        self.watch_file(window, cx);
    }

    /// The text changed: a file that changed while the document was clean is
    /// now a conflict, since a reload would discard the edit. An autosave is
    /// due after a while.
    pub(super) fn text_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_autosave(window, cx);
        self.mark_panels(cx);
        self.mark_view(cx);
        let clean = self.buffer.revision() == self.saved_revision;
        if let Some(standing) = after_edit(self.external.standing, clean) {
            self.set_standing(standing, cx);
        }
    }

    /// Reads the file again in the document's encoding, in place of the
    /// text. Returns whether it did.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.target.path().map(Path::to_path_buf) else {
            return false;
        };
        match read_file_as(&path, Some(self.target.format().encoding)) {
            Ok(document) => {
                self.show_document(document, path, window, cx);
                true
            }
            Err(error) => {
                log::error(
                    "cannot reload a file",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                self.report(format!("Cannot reload {}: {error}", path.display()), cx);
                false
            }
        }
    }

    /// Says that the file was reloaded, and keeps the warning of a text
    /// that reads as read-only.
    fn reloaded(&mut self, message: String) {
        self.status = if self.read_only.is_some() {
            format!("{message}. {}", self.status)
        } else {
            message
        }
        .into();
    }

    /// Alt+R: reloads a changed file. With edits, the window asks first.
    pub(super) fn reload_from_disk(
        &mut self,
        _: &ReloadFromDisk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.document_name();
        // Edits made since the file changed are lost by a reload too.
        let clean = self.buffer.revision() == self.saved_revision;
        if let Some(standing) = after_edit(self.external.standing, clean) {
            self.set_standing(standing, cx);
        }
        match self.external.standing {
            Standing::InStep | Standing::Deleted => {
                self.report(format!("{name} did not change on disk"), cx);
            }
            Standing::Conflict => cx.emit(AskToReload),
            Standing::Changed => self.reload_now(window, cx),
        }
    }

    /// Reads the changed file in place of the text, also if that has edits.
    pub(super) fn reload_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.document_name();
        if self.reload(window, cx) {
            self.reloaded(format!("Reloaded {name}"));
        }
    }

    /// Alt+O: saves over the file that changed on disk.
    pub(super) fn overwrite(&mut self, _: &Overwrite, window: &mut Window, cx: &mut Context<Self>) {
        if self.external.standing != Standing::Conflict {
            self.report(
                "Alt+O overwrites a file that changed on disk: there is none".to_owned(),
                cx,
            );
            return;
        }
        if let Some(path) = self.target.path().map(Path::to_path_buf) {
            self.write_to(path, self.target.format(), true, window, cx);
        }
    }

    /// Alt+C: shows the file as it is on disk now, read-only, in another
    /// window.
    pub(super) fn compare_with_disk(
        &mut self,
        _: &CompareWithDisk,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.external.standing,
            Standing::Changed | Standing::Conflict
        ) {
            self.report(
                "Alt+C compares with a file that changed on disk: there is none".to_owned(),
                cx,
            );
            return;
        }
        let Some(path) = self.target.path().map(Path::to_path_buf) else {
            return;
        };
        match read_file_as(&path, Some(self.target.format().encoding)) {
            Ok(document) => open_comparison(document, path, cx),
            Err(error) => {
                log::error(
                    "cannot read a file",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                self.report(format!("Cannot read {}: {error}", path.display()), cx);
            }
        }
    }

    /// What the user has to decide after a change on disk.
    pub(super) fn external_banner(&self) -> Option<Banner> {
        let (what, choices) = match self.external.standing {
            Standing::InStep => return None,
            Standing::Changed => ("changed on disk", banner::CHANGED),
            Standing::Conflict => ("changed on disk", banner::CONFLICT),
            Standing::Deleted => ("was deleted on disk", banner::DELETED),
        };
        let text = format!("{} {what}", self.name());
        Some(Banner { text, choices })
    }
}

/// Opens a window that shows `document`, the file at `path` as it is on
/// disk, read-only.
fn open_comparison(document: super::Document, path: PathBuf, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(900.), px(650.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            Shell::new(window, cx, |tools, cx| {
                Editor::comparison(document, path, tools, cx)
            })
        })
    });
    cx.spawn(async move |_| {
        if let Err(error) = opened.await {
            eprintln!("pleat: cannot open the comparison window: {error:#}");
            log::error("cannot open the comparison window", &[]);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use pleat_files::external::Change;

    use super::{Reaction, Standing, after_edit, react};

    #[test]
    fn an_edit_turns_a_changed_file_into_a_conflict() {
        assert_eq!(
            after_edit(Standing::Changed, false),
            Some(Standing::Conflict)
        );
        assert_eq!(after_edit(Standing::Changed, true), None);
        assert_eq!(after_edit(Standing::InStep, false), None);
        assert_eq!(after_edit(Standing::Conflict, false), None);
        assert_eq!(after_edit(Standing::Deleted, false), None);
    }

    #[test]
    fn a_change_reloads_a_clean_document_and_conflicts_with_edits() {
        assert_eq!(react(Change::None, true, false), Reaction::Nothing);
        assert_eq!(react(Change::None, false, false), Reaction::Nothing);
        assert_eq!(react(Change::Changed, true, false), Reaction::Reload);
        assert_eq!(react(Change::Changed, true, true), Reaction::OfferReload);
        assert_eq!(react(Change::Changed, false, false), Reaction::Conflict);
        assert_eq!(react(Change::Changed, false, true), Reaction::Conflict);
        assert_eq!(react(Change::Deleted, true, false), Reaction::Deleted);
        assert_eq!(react(Change::Deleted, false, true), Reaction::Deleted);
    }
}

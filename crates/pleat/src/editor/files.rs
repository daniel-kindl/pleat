//! Opens and saves the document of the window (R-008, R-011).

use std::path::{Path, PathBuf};

use gpui::{Context, PathPromptOptions, Window, px};
use pleat_files::{FileFormat, ReadOnlyReason, TextEncoding};
use pleat_kernel::Buffer;

use super::document::{differs_from_file, format_name, read_file_as, read_only_warning};
use super::{Document, Editor, ReopenWithNextEncoding, Save, SaveAs, SaveAsUtf8, read_file};
use crate::config::Config;
use crate::save_target::SaveError;

impl Editor {
    /// The file the text is saved to, if any.
    pub fn path(&self) -> Option<&Path> {
        self.target.path()
    }

    /// Whether the buffer changed since it was opened or last saved, for the
    /// smoke driver.
    pub fn is_modified(&self) -> bool {
        self.buffer.revision() != self.saved_revision
    }

    /// Whether the text differs from the file as last opened or saved. A
    /// revision equal to the saved one means no; otherwise, since undo also
    /// counts as a revision, the file is read again and compared.
    fn has_unsaved_edits(&self, path: &Path) -> bool {
        self.buffer.revision() != self.saved_revision
            && !read_file_as(path, Some(self.target.format().encoding))
                .is_ok_and(|file| file.buffer.text() == self.buffer.text())
    }

    /// Whether showing other text would lose edits: text that differs from
    /// the file, or any text in an untitled document.
    pub(super) fn has_edits_to_lose(&self) -> bool {
        if !self.is_modified() {
            return false;
        }
        let file = self.target.path().map(|path| {
            read_file_as(path, Some(self.target.format().encoding)).map(|file| file.buffer.text())
        });
        differs_from_file(&self.buffer.text(), file)
    }

    /// Asks for a file in the platform's open dialog, then opens it in place
    /// of the current one. Unsaved changes are discarded (the prototype has
    /// no prompt; R-048 leaves it open).
    pub(super) fn open(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |editor, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        editor.open_path(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    editor.report(format!("Cannot show the open dialog: {error:#}"), cx);
                }
                Err(_) => editor.report("The open dialog closed without an answer".to_owned(), cx),
            })
        })
        .detach();
    }

    /// Opens the file at `path` in place of the current one, or shows the
    /// other window that has it open.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(other) = Self::other_window_showing(&path, window, cx) {
            other
                .update(cx, |_, window, _| window.activate_window())
                .ok();
            self.report(format!("{} is open in another window", path.display()), cx);
            return;
        }
        match read_file(&path) {
            Ok(document) => self.show_document(document, path, window, cx),
            Err(error) => self.report(format!("Cannot open {}: {error}", path.display()), cx),
        }
    }

    /// Reads the file again in the encoding after the current one in
    /// [`TextEncoding::ALL`]. Refused while there are unsaved edits, which
    /// the reread would discard.
    pub(super) fn reopen_with_next_encoding(
        &mut self,
        _: &ReopenWithNextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.target.path().map(Path::to_path_buf) else {
            self.report("Save the file before reopening it".to_owned(), cx);
            return;
        };
        if self.has_unsaved_edits(&path) {
            self.report(
                "Save or undo the edits before reopening with another encoding".to_owned(),
                cx,
            );
            return;
        }
        let next = TextEncoding::ALL
            .iter()
            .position(|&encoding| encoding == self.target.format().encoding)
            .map_or(TextEncoding::Utf8, |index| {
                TextEncoding::ALL[(index + 1) % TextEncoding::ALL.len()]
            });
        match read_file_as(&path, Some(next)) {
            Ok(document) => self.show_document(document, path, window, cx),
            Err(error) => self.report(format!("Cannot open {}: {error}", path.display()), cx),
        }
    }

    /// Shows `document`, read from `path`, in place of the current one.
    pub fn show_document(
        &mut self,
        document: Document,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_recovery_document(cx);
        self.saved_revision = document.buffer.revision();
        self.target.opened(path, document.format, document.known);
        self.show_buffer(document.buffer, document.read_only, window, cx);
        self.in_step(window, cx);
        self.status = match self.read_only {
            Some(reason) => read_only_warning(reason, self.target.format()),
            None => format!("Opened {}", self.path_display()),
        }
        .into();
    }

    /// Shows `buffer` in place of the current text, from the top.
    pub(super) fn show_buffer(
        &mut self,
        buffer: Buffer,
        read_only: Option<ReadOnlyReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer = buffer;
        let settings = Config::settings(cx);
        self.buffer.set_undo_budget(settings.undo_budget);
        // The new buffer starts at revision 0 again, so a plugin must not take
        // it for the old one.
        if let Some(host) = &mut self.plugins {
            host.close_document();
        }
        self.sync_panel(window, cx);
        self.read_only = read_only;
        self.scroll_lines = 0.;
        self.scroll_x = px(0.);
        self.layout = None;
        window.set_window_title(&self.title());
        self.text_changed(window, cx);
    }

    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        let format = self.target.format();
        match self.target.path().map(Path::to_path_buf) {
            Some(path) => self.write_to(path, format, false, window, cx),
            None => self.prompt_save(format, window, cx),
        }
    }

    pub(super) fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_save(self.target.format(), window, cx);
    }

    /// Asks for a file name in the platform's save dialog, then saves there
    /// in `format`. The answer is dropped if another document was opened
    /// while the dialog was up.
    fn prompt_save(&mut self, format: FileFormat, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_read_only(cx) {
            return;
        }
        let document = self.target.document();
        let directory = self.target.path().and_then(Path::parent).map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            Path::to_path_buf,
        );
        let name = self
            .target
            .path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        let chosen = cx.prompt_for_new_path(&directory, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |editor, window, cx| match chosen {
                Ok(Ok(Some(_))) if !editor.target.is_current(document) => {
                    editor.report(
                        "Not saved: another document was opened during Save As".to_owned(),
                        cx,
                    );
                }
                // Picked in the dialog: an explicit choice, also over a
                // file that changed on disk.
                Ok(Ok(Some(path))) => editor.write_to(path, format, true, window, cx),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    editor.report(format!("Cannot show the save dialog: {error:#}"), cx);
                }
                Err(_) => editor.report("The save dialog closed without an answer".to_owned(), cx),
            })
        })
        .detach();
    }

    /// Answers the offer of a save that the file's encoding could not
    /// represent: saves as UTF-8 without a BOM where that save went. Without
    /// a visible offer it writes nothing, so F8 never converts a file the
    /// user did not just try to save.
    pub(super) fn save_as_utf8(
        &mut self,
        _: &SaveAsUtf8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.target.utf8_destination() {
            Some(path) => {
                // An Alt+O refused for its encoding stays an overwrite.
                let overwrite = self.target.utf8_overwrite();
                self.write_to(path, FileFormat::default(), overwrite, window, cx);
            }
            None => self.report(
                "F8 answers a save that was refused: save first".to_owned(),
                cx,
            ),
        }
    }

    /// Writes the text to `path` in `format`, and on success makes them the
    /// document's path and format. When the format cannot represent the
    /// text, nothing is written and the status line offers Save as UTF-8.
    /// Over the document's file that changed on disk it writes only when
    /// `overwrite`, an explicit choice (R-011), and never over a file that
    /// another window has open (R-047).
    pub(super) fn write_to(
        &mut self,
        path: PathBuf,
        format: FileFormat,
        overwrite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        if self.refuse_open_elsewhere(&path, window, cx) {
            return;
        }
        let shown = path.display().to_string();
        match self
            .target
            .save(path.clone(), format, &self.buffer.text(), overwrite)
        {
            Ok(()) => {
                let message = format!("Saved {shown} as {}", format_name(format));
                self.saved(message, window, cx);
            }
            Err(SaveError::Conflict) => self.save_conflicted(cx),
            Err(SaveError::Unrepresentable(error)) => {
                self.report(format!("{error}. F8: save as UTF-8, Esc: cancel"), cx);
                // After the report, which withdraws any earlier offer.
                self.target.refused(path, overwrite);
            }
            Err(SaveError::Write(error)) => {
                // The text stays unsaved, so nothing is lost: R-011.
                self.report(
                    format!("Cannot save {shown}: {error}. Ctrl+Shift+S: save as"),
                    cx,
                );
            }
        }
    }

    /// The text is in its file now: nothing waits to be saved or recovered,
    /// and the status line says so with `message`.
    pub(super) fn saved(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_revision = self.buffer.revision();
        self.forget_checkpoints(self.saved_revision, cx);
        self.cancel_autosave();
        self.in_step(window, cx);
        self.status = message.into();
        window.set_window_title(&self.title());
        cx.notify();
    }

    /// Says why the document cannot change, if it is read-only.
    pub(super) fn refuse_read_only(&mut self, cx: &mut Context<Self>) -> bool {
        if self.comparison {
            self.report(
                "Read-only: this window shows the file as it is on disk".to_owned(),
                cx,
            );
            return true;
        }
        let Some(reason) = self.read_only else {
            return false;
        };
        self.report(read_only_warning(reason, self.target.format()), cx);
        true
    }
}

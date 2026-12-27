//! Opens and saves the document of the window (R-008, R-011).

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{Context, Task, Window, px};
use pleat_files::{FileFormat, ReadOnlyReason, TextEncoding};
use pleat_kernel::Buffer;
use pleat_plugins::TextPlace;

use super::document::{differs_from_file, format_name, read_file_as, read_only_warning};
use super::{Document, Editor, ReopenWithNextEncoding, Save, SaveAs, SaveAsUtf8, file_picker};
use crate::config::Config;
use crate::log::{self, Field};
use crate::save_target::SaveError;
use crate::session::Place;
use crate::strings;

/// Whether the text is in its file after a save.
pub(super) enum Saving {
    Done(bool),
    /// Once the user has chosen a file or none.
    Asks(Task<SavedAs>),
}

/// How a question for the file ends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SavedAs {
    Yes,
    /// The status line says why.
    No,
    /// By the user, so nothing says it.
    Canceled,
}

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

    /// Whether it is an untitled document that nobody has typed in: a file can
    /// take its place.
    pub(super) fn is_untouched(&self) -> bool {
        self.path().is_none() && !self.is_modified() && !self.comparison
    }

    /// Whether to ask before the document closes.
    pub(super) fn loses_edits_at_close(&self) -> bool {
        !self.comparison && self.has_edits_to_lose()
    }

    /// Whether nothing may change the text, as [`Self::refuse_read_only`] says to
    /// the user.
    pub(super) const fn is_read_only(&self) -> bool {
        self.read_only.is_some() || self.comparison || self.waiting.is_some()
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
            self.report(strings::SAVE_BEFORE_REOPENING.to_owned(), cx);
            return;
        };
        if self.has_unsaved_edits(&path) {
            self.report(strings::SAVE_OR_UNDO_BEFORE_REOPENING.to_owned(), cx);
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
            Err(error) => {
                log::error(
                    "cannot open a file",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                self.report(strings::cannot_open(&path.display(), &error), cx);
            }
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
        self.say_opened();
    }

    /// Selects what is at `place` in a text that can be another one than the
    /// plugin knew, and shows it with some lines above it.
    pub(super) fn select_place(
        &mut self,
        place: Option<TextPlace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = place else {
            return;
        };
        let line = place.line.min(self.buffer.line_count().saturating_sub(1));
        let text = self.buffer.line_range(line).unwrap_or_default();
        let anchor = text.start.saturating_add(place.column).min(text.end);
        self.select_range(anchor..anchor.saturating_add(place.length), window, cx);
    }

    /// Selects `range`, as far as the text has it, and shows it with some lines
    /// above it.
    pub(super) fn select_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const LINES_ABOVE: usize = 4;
        let start = range.start.min(self.buffer.len());
        // The start can be in a character, which has fewer than four parts before it.
        let mut before = (start.saturating_sub(3)..=start).rev();
        let line = before.find_map(|offset| self.buffer.line_of(offset).ok());
        let line = line.unwrap_or_default();
        self.go_to(Place {
            anchor: start,
            caret: range.end,
            line: line.saturating_sub(LINES_ABOVE),
        });
        self.follow_caret_x = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// Says which file it is, or why it cannot change.
    pub(super) fn say_opened(&mut self) {
        self.status = match self.read_only {
            Some(reason) => read_only_warning(reason, self.target.format()),
            None => strings::opened(&self.path_display()),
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
        // They know only the document that the window shows.
        let shown = cx.entity_id();
        self.tools.update(cx, |tools, _| {
            if tools.shows(shown) {
                tools.close_document();
            }
        });
        self.sync_panels(window, cx);
        self.read_only = read_only;
        self.scroll_lines = 0.;
        self.scroll_x = px(0.);
        self.layout = None;
        self.text_changed(window, cx);
        if self.waiting.take().is_some() {
            // The settings can be other ones than when the tab was made.
            self.configure(window, cx);
            self.watch(window, cx);
        }
    }

    pub(super) fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Saving::Asks(saved) = self.save_now(window, cx) {
            saved.detach();
        }
    }

    /// Saves, after a question for the name if the document has none.
    pub(super) fn save_now(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Saving {
        if self.refuse_read_only(cx) {
            return Saving::Done(false);
        }
        let format = self.target.format();
        match self.target.path().map(Path::to_path_buf) {
            Some(path) => Saving::Done(self.write_to(path, format, false, window, cx)),
            None => Saving::Asks(self.prompt_save(format, window, cx)),
        }
    }

    pub(super) fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_save(self.target.format(), window, cx).detach();
    }

    /// Asks for a file name in the platform's save dialog, then saves there
    /// in `format`. The answer is dropped if another document was opened
    /// while the dialog was up.
    fn prompt_save(
        &mut self,
        format: FileFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<SavedAs> {
        if self.refuse_read_only(cx) {
            return Task::ready(SavedAs::No);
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
        let chosen = file_picker::ask(&directory, name.as_deref(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let saved = this.update_in(cx, |editor, window, cx| {
                let problem = match chosen {
                    Ok(Some(_)) if !editor.target.is_current(document) => {
                        strings::NOT_SAVED_OTHER_DOCUMENT.to_owned()
                    }
                    // Picked in the dialog: an explicit choice, also over a
                    // file that changed on disk.
                    Ok(Some(path)) => {
                        let saved = editor.write_to(path, format, true, window, cx);
                        return if saved { SavedAs::Yes } else { SavedAs::No };
                    }
                    Ok(None) => return SavedAs::Canceled,
                    Err(problem) => {
                        log::error("cannot show the save dialog", &[]);
                        problem
                    }
                };
                editor.report(problem, cx);
                SavedAs::No
            });
            saved.unwrap_or(SavedAs::No)
        })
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
            None => self.report(strings::NOTHING_TO_SAVE_AS_UTF_8.to_owned(), cx),
        }
    }

    /// Writes the text to `path` in `format`, and on success makes them the
    /// document's path and format. When the format cannot represent the
    /// text, nothing is written and a banner offers Save as UTF-8.
    /// Over the document's file that changed on disk it writes only when
    /// `overwrite`, an explicit choice (R-011), and never over a file that
    /// another window has open (R-047). Gives whether it saved.
    pub(super) fn write_to(
        &mut self,
        path: PathBuf,
        format: FileFormat,
        overwrite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.refuse_read_only(cx) || self.refuse_open_elsewhere(&path, window, cx) {
            return false;
        }
        let shown = path.display().to_string();
        match self
            .target
            .save(path.clone(), format, &self.buffer.text(), overwrite)
        {
            Ok(()) => {
                let message = strings::saved(&shown, &format_name(format));
                self.saved(message, window, cx);
                // The document can be in another folder now, with other images.
                self.sync_view(window, cx);
                self.sync_panels(window, cx);
                return true;
            }
            Err(SaveError::Conflict) => {
                // The banner of the conflict says what is left to do.
                self.target.withdraw_offer();
                self.save_failure = None;
                self.save_conflicted(cx);
            }
            Err(SaveError::Unrepresentable(error)) => {
                // The error has a part of the text.
                log::error(
                    "cannot save a file in its encoding",
                    &[("file", Field::Path(&path))],
                );
                self.save_failed(error.to_string(), cx);
                self.target.refused(path, overwrite);
            }
            Err(SaveError::Write(error)) => {
                log::error(
                    "cannot save a file",
                    &[
                        ("file", Field::Path(Path::new(&shown))),
                        ("error", Field::Io(&error)),
                    ],
                );
                // The text stays unsaved, so nothing is lost: R-011.
                self.target.withdraw_offer();
                self.save_failed(strings::cannot_save(&shown, &error), cx);
            }
        }
        false
    }

    /// The text is in its file now: nothing waits to be saved or recovered,
    /// and the status line says so with `message`.
    pub(super) fn saved(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_revision = self.buffer.revision();
        self.forget_checkpoints(self.saved_revision, cx);
        self.cancel_autosave();
        self.in_step(window, cx);
        self.status = message.into();
        cx.notify();
    }

    /// Says why the document cannot change, if it is read-only.
    pub(super) fn refuse_read_only(&mut self, cx: &mut Context<Self>) -> bool {
        if self.comparison {
            self.report(strings::COMPARISON_IS_READ_ONLY.to_owned(), cx);
            return true;
        }
        if self.waiting.is_some() {
            self.report(self.missing().unwrap_or_default().to_string(), cx);
            return true;
        }
        let Some(reason) = self.read_only else {
            return false;
        };
        self.report(read_only_warning(reason, self.target.format()), cx);
        true
    }
}

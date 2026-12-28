//! A tab of the last session whose file was not read yet (plan increment 12i,
//! R-029). It reads the file when it shows. A file that is not there leaves a
//! placeholder, and the tab tries again each time it shows.

use std::io;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, Entity, SharedString, Window, div, prelude::*, px};
use pleat_config::Token;
use pleat_kernel::Selection;

use super::document::read_file;
use super::text::line_to_f32;
use super::window_tools::WindowTools;
use super::{Document, Editor, Recovery};
use crate::log::{self, Field};
use crate::session::{Place, TabState, can_name};
use crate::strings;
use crate::theme::color;

/// See the module.
#[derive(Default)]
pub(super) struct Waiting {
    place: Place,
    /// Why the file could not be read, once the tab has tried.
    problem: Option<SharedString>,
    /// What the file holds, if it was read before the tab.
    read: Option<Document>,
}

impl Editor {
    /// A document of the last session, whose file is read later.
    pub(super) fn waiting(
        tab: TabState,
        tools: Entity<WindowTools>,
        cx: &mut Context<Self>,
    ) -> Self {
        let place = tab.place;
        // The store of the checkpoints opens with the file.
        let recovery = Recovery::none();
        Self {
            waiting: Some(Waiting {
                place,
                ..Waiting::default()
            }),
            ..Self::new(Document::default(), Some(tab.path), recovery, tools, cx)
        }
    }

    /// Gives the document what its file holds, so that nobody reads it again.
    pub(super) fn wait_with(&mut self, read: Document) {
        if let Some(waiting) = &mut self.waiting {
            waiting.read = Some(read);
        }
    }

    /// Reads the file, if the document still waits for it.
    pub(super) fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(path), Some(waiting)) = (self.path().map(Path::to_path_buf), &mut self.waiting)
        else {
            return;
        };
        let place = waiting.place;
        let read = waiting.read.take();
        self.open_recovery(cx);
        match read.map_or_else(|| read_file(&path), Ok) {
            Ok(document) => {
                self.show_document(document, path, window, cx);
                if self.read_only.is_none() {
                    self.status = SharedString::default();
                }
                self.go_to(place);
            }
            Err(error) => {
                let problem = if error.kind() == io::ErrorKind::NotFound {
                    strings::file_not_there(&path.display())
                } else {
                    strings::cannot_open(&path.display(), &error)
                };
                log::warning(
                    "cannot open a file of the last session",
                    &[("file", Field::Path(&path)), ("error", Field::Io(&error))],
                );
                self.waiting = Some(Waiting {
                    place,
                    problem: Some(problem.into()),
                    read: None,
                });
            }
        }
        cx.notify();
    }

    /// Goes to a place in a text that can be another one than it was.
    pub(super) fn go_to(&mut self, place: Place) {
        let buffer = &self.buffer;
        let nearest = |offset: usize| {
            let offset = offset.min(buffer.len());
            // The parts of a character are fewer than four.
            let mut before = (offset.saturating_sub(3)..=offset).rev();
            before.find(|offset| buffer.line_of(*offset).is_ok())
        };
        let anchor = nearest(place.anchor).unwrap_or_default();
        let caret = nearest(place.caret).unwrap_or_default();
        self.set_selection(Selection::new(anchor, caret));
        let last = self.buffer.line_count().saturating_sub(1);
        self.scroll_to(line_to_f32(place.line.min(last)));
        self.follow_caret_x = false;
    }

    /// The file and the place of the document for the session. None if no file
    /// ever had its text.
    pub(super) fn tab_state(&self) -> Option<TabState> {
        let path = self.path().filter(|path| can_name(path));
        let path: PathBuf = path?.to_path_buf();
        let place = self.waiting.as_ref().map(|waiting| waiting.place);
        let is_new = self.target.is_absent() && !self.external.is_deleted();
        if place.is_none() && is_new {
            return None;
        }
        let selection = self.buffer.selection();
        let place = place.unwrap_or_else(|| Place {
            caret: selection.head(),
            anchor: selection.anchor(),
            line: self.top_line(),
        });
        Some(TabState { path, place })
    }

    /// Why the document has no text, if it could not be read.
    pub fn missing(&self) -> Option<SharedString> {
        self.waiting.as_ref()?.problem.clone()
    }

    /// Stands in the place of the text, with the keys of the commands.
    pub(super) fn placeholder(&self, problem: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let area = div().flex_1().min_h_0().w_full().flex();
        let area = area
            .items_center()
            .justify_center()
            .p(px(16.))
            .text_color(color(Token::Muted, cx))
            .text_size(px(13.))
            .line_height(px(20.))
            .key_context("Preview")
            .track_focus(&self.focus_handle);
        let text = div().min_w_0().child(problem);
        Self::with_commands(area, cx).child(text).into_any_element()
    }
}

//! Text input from the platform, also through an input method.

use std::ops::Range;

use gpui::{
    Bounds, Context, EntityInputHandler, Pixels, Point, SharedString, UTF16Selection, Window, point,
};
use pleat_kernel::Selection;

use super::Editor;
use crate::log;

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        self.buffer.slice(range).ok()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.buffer.selection();
        Some(UTF16Selection {
            range: self.range_to_utf16(&selection.range()),
            reversed: selection.head() < selection.anchor(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range_utf16);
        self.set_selection(Selection::new(range.start, range.end));
        self.selection_changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.buffer.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.buffer.selection().range());
        self.replace(range, text);
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        // Typed text comes this way, not through text_changed.
        self.schedule_checkpoint(cx);
        self.text_edited(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_read_only(cx) {
            return;
        }
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.buffer.selection().range());
        self.replace(range.clone(), text);
        self.marked_range = (!text.is_empty()).then(|| range.start..range.start + text.len());
        if let Some(selected) = new_selected_range_utf16 {
            // The selection is relative to the inserted text.
            let start_utf16 = self.buffer.offset_to_utf16(range.start).unwrap_or(0);
            let text_utf16 = text.encode_utf16().count();
            let selected = start_utf16 + selected.start.min(text_utf16)
                ..start_utf16 + selected.end.min(text_utf16);
            let selected = self.range_from_utf16(&selected);
            self.set_selection(Selection::new(selected.start, selected.end));
        }
        window.notify_text_input_changed(&self.focus_handle);
        self.schedule_checkpoint(cx);
        self.text_edited(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let line = layout
            .lines
            .iter()
            .find(|line| line.range.start <= range.start && range.start <= line.range.end)?;
        let start = range.start - line.range.start;
        let end = range.end.min(line.range.end) - line.range.start;
        let pieces = line.geometry.selection_pieces(start..end);
        let (left, right) = if let (Some(first), Some(last)) = (pieces.first(), pieces.last()) {
            (first.start, last.end)
        } else {
            let x = line.geometry.caret_x(start);
            (x, x)
        };
        Some(Bounds::from_corners(
            point(line.origin.x + left, line.origin.y),
            point(line.origin.x + right, line.origin.y + layout.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_for_position(point)?;
        self.buffer.offset_to_utf16(offset).ok()
    }
}

impl Editor {
    /// The range that an input method addresses in UTF-16 code units, as
    /// byte offsets.
    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.buffer.utf16_to_offset(range.start);
        let end = self.buffer.utf16_to_offset(range.end);
        start.min(end)..end.max(start)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let convert = |offset| self.buffer.offset_to_utf16(offset).unwrap_or(0);
        convert(range.start)..convert(range.end)
    }

    /// Replaces `range` and keeps the caret's line in view.
    fn replace(&mut self, range: Range<usize>, text: &str) {
        if let Err(error) = self.buffer.replace(range, text) {
            eprintln!("pleat: rejected edit: {error}");
            log::error("rejected an edit", &[]);
        }
        self.status = SharedString::default();
        self.withdraw_utf8_offer();
        self.scroll_to_caret();
    }
}

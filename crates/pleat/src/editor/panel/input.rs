//! The input lines of a panel (plan increment 13e, `docs/abi/v1.md`, section
//! 11.13). The panel has the keyboard, and what the user types goes to the line that
//! the keyboard is on.

use std::ops::Range;

use gpui::{
    Bounds, Context, Div, ElementInputHandler, EntityInputHandler, MouseButton, MouseDownEvent,
    Pixels, Point, Rgba, UTF16Selection, Window, canvas, div, prelude::*, px,
};
use pleat_config::Token;
use pleat_kernel::{Buffer, Clipboard};
use pleat_plugins::Did;

use super::Panel;
use crate::editor::AppClipboard;
use crate::editor::text_line::TextLine;
use crate::theme::color;

impl Panel {
    /// The input line with this action number. `style` is the color of its text,
    /// and `border` the one of its border while the keyboard is elsewhere.
    pub(super) fn input(
        &self,
        action: u16,
        (style, border): (Option<Rgba>, Rgba),
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(line) = self.controls.line(action) else {
            return div();
        };
        let is_chosen = self.has_keyboard(window) && self.controls.is_on(Did::Submit(action));
        let accent = color(Token::Accent, cx);
        let shown = self.controls.shown();
        let click = cx.listener(move |panel, _: &MouseDownEvent, window, cx| {
            // Another tree may have come since the frame that the user saw.
            if panel.controls.shown() == shown {
                panel.leave_line(window);
                panel.controls.choose(Did::Submit(action));
                cx.notify();
            }
        });
        let takes_input = is_chosen.then(|| {
            let (panel, focus) = (cx.entity(), self.focus().clone());
            let place = canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, panel), cx);
                },
            );
            place.absolute().top_0().left_0().size_full()
        });
        let follows = is_chosen.then(|| self.kept_in_view(cx));
        let text = self.noted(line.draw(is_chosen.then_some(accent)), line.text().into());
        div()
            .relative()
            .flex_none()
            .w_full()
            .min_w_0()
            .h(px(28.))
            .px(px(4.))
            .flex()
            .flex_col()
            .justify_center()
            .bg(color(Token::Surface, cx))
            .border_2()
            .border_color(if is_chosen { accent } else { border })
            .when_some(style, gpui::Styled::text_color)
            .on_mouse_down(MouseButton::Left, click)
            .child(text.min_w_0())
            .children(takes_input)
            .children(follows)
    }

    /// Whether the keyboard is on an input line.
    pub(in crate::editor) fn is_on_line(&self) -> bool {
        self.controls.chosen_line().is_some()
    }

    /// The keyboard leaves the line that it is on, if it is on one: the input method
    /// is done there.
    pub(super) fn leave_line(&mut self, window: &mut Window) {
        if let Some(line) = self.controls.chosen_line_mut() {
            line.unmark();
            window.notify_text_input_changed(&self.controls.focus);
        }
    }

    /// Changes the line that the keyboard is on.
    pub(in crate::editor) fn change_line(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TextLine),
    ) {
        if let Some(line) = self.controls.chosen_line_mut() {
            change(line);
            window.notify_text_input_changed(&self.controls.focus);
            cx.notify();
        }
    }

    /// Puts the clipboard in that line.
    pub(in crate::editor) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = AppClipboard(cx).read_text().unwrap_or_default();
        self.change_line(window, cx, |line| line.replace(None, &text));
    }

    /// Moves the caret in that line.
    pub(in crate::editor) fn move_in_line(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        movement: impl FnOnce(&mut Buffer),
    ) {
        if let Some(line) = self.controls.chosen_line_mut() {
            line.move_caret(movement);
            window.notify_text_selection_changed(&self.controls.focus);
            cx.notify();
        }
    }
}

impl EntityInputHandler for Panel {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (text, place) = self.controls.chosen_line()?.part(range);
        actual.replace(place);
        text
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.controls.chosen_line().map(TextLine::selected)
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(line) = self.controls.chosen_line_mut() {
            line.select(range);
            window.notify_text_selection_changed(&self.controls.focus);
            cx.notify();
        }
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        self.controls.chosen_line().map(TextLine::len_utf16)
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.controls.chosen_line()?.marked()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_line(window, cx, TextLine::unmark);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_line(window, cx, |line| line.replace(range, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_line(window, cx, |line| line.compose(range, text));
    }

    /// The window of the input method opens below the line.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

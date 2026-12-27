//! The document list (plan increment 12f3): a panel on the left with all
//! documents of the window, which collapses.

use gpui::{
    App, ClickEvent, Context, Div, ElementId, Focusable, Hsla, Pixels, Stateful, Window, div,
    prelude::*, px,
};
use pleat_config::Token;

use super::{Line, Shell, Tab};
use crate::editor::commands::{CLOSE, DOCUMENT_LIST};
use crate::editor::shortcuts::Press;
use crate::editor::{Dismiss, Down, End, Home, Newline, ShowDocumentList, Up};
use crate::session;
use crate::theme::color;

/// Its width in logical pixels.
const WIDTH: Pixels = px(224.);

/// The most of the window's width that it takes, so the text stays visible.
const MOST_OF_WINDOW: f32 = 0.5;

/// Its width in a window that is `window` wide.
pub fn width(window: Pixels) -> Pixels {
    WIDTH.min(window * MOST_OF_WINDOW)
}

impl Shell {
    /// Whether the window shows the list.
    pub fn has_list(&self, cx: &App) -> bool {
        self.tools.read(cx).has_list
    }

    /// The place of the line that the keyboard is on, if it is in the list.
    pub fn focused_line(&self, window: &Window) -> Option<usize> {
        let has_focus = self.list_focus.is_focused(window);
        has_focus.then(|| self.selected())
    }

    /// Whether the last frame showed the whole line at `index`, for the smoke
    /// driver.
    pub fn is_in_view(&self, index: usize) -> bool {
        let view = self.list_scroll.bounds();
        let line = self.drawn_line(index);
        line.is_some_and(|line| line.top() >= view.top() && line.bottom() <= view.bottom())
    }

    /// The place of the line that the keyboard was on last.
    pub fn selected(&self) -> usize {
        let index = match &self.selected {
            Line::Document(document) => self.index_of(*document),
            Line::Folder(path) => {
                let mut folders = self.folders.iter();
                let index = folders.position(|folder| folder.state.path == *path);
                index.map(|index| self.tabs.len() + index)
            }
        };
        index.unwrap_or_else(|| self.layout.active())
    }

    /// How many lines the list has: the documents and then the folders.
    pub(super) const fn lines(&self) -> usize {
        self.tabs.len() + self.folders.len()
    }

    /// The place of a line among the parts of the list: the folders have a
    /// heading.
    pub(super) fn part_of(&self, line: usize) -> usize {
        line + usize::from(line >= self.tabs.len())
    }

    /// Shows the list, with the keyboard in it, or hides it.
    pub(super) fn toggle_list(
        &mut self,
        _: &ShowDocumentList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_list(cx) {
            self.tools.update(cx, |tools, _| tools.has_list = false);
            session::changed(cx);
            self.focus_text(window, cx);
            cx.notify();
        } else {
            self.open_list(window, cx);
        }
    }

    /// Shows the list, with the keyboard in it.
    pub(super) fn open_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
        self.tools.update(cx, |tools, _| tools.has_list = true);
        session::changed(cx);
        window.focus(&self.list_focus, cx);
        self.select(self.layout.active(), cx);
    }

    fn focus_text(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle(cx), cx);
    }

    pub(super) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let index = index.min(self.lines() - 1);
        self.selected = match self.tabs.get(index) {
            Some(tab) => Line::Document(tab.editor.entity_id()),
            None => Line::Folder(self.folders[index - self.tabs.len()].state.path.clone()),
        };
        self.list_scroll.scroll_to_item(self.part_of(index));
        cx.notify();
    }

    /// Runs the command of a shortcut while the keyboard is in the list.
    fn press_in_list(&mut self, press: &Press, window: &mut Window, cx: &mut Context<Self>) {
        match self.editor().read(cx).command_of(press, cx) {
            // Another binding of the key, such as one that moves in the list.
            None => cx.propagate(),
            Some("") => {}
            Some(CLOSE) => match self.selected().checked_sub(self.tabs.len()) {
                Some(folder) => self.remove_folder(folder, cx),
                None => self.close(self.tabs[self.selected()].editor.entity_id(), window, cx),
            },
            Some(DOCUMENT_LIST) => self.toggle_list(&ShowDocumentList, window, cx),
            // The others are for the text.
            Some(_) => {
                self.focus_text(window, cx);
                let editor = self.editor().clone();
                editor.update(cx, |editor, cx| editor.press(press, window, cx));
            }
        }
    }

    /// The button that shows and hides the list.
    pub(super) fn list_button(cx: &Context<Self>) -> Stateful<Div> {
        let line = color(Token::Muted, cx);
        div()
            .id("document-list-button")
            .flex_none()
            .size(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.toggle_list(&ShowDocumentList, window, cx);
            }))
            // A window with a panel on its left.
            .child(
                div()
                    .w(px(16.))
                    .h(px(12.))
                    .rounded(px(2.))
                    .border_1()
                    .border_color(line)
                    .child(div().w(px(5.)).h_full().border_r_1().border_color(line)),
            )
    }

    /// The button of `pane` for the tabs that do not fit, with their number.
    pub(super) fn more_button(pane: usize, hidden: usize, cx: &Context<Self>) -> Stateful<Div> {
        div()
            // Two with one name share the state of a click.
            .id(("more-tabs", pane))
            .flex_none()
            .w(super::MORE_WIDTH)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.open_list(window, cx);
            }))
            .child(format!("+{hidden}"))
    }

    pub(super) fn document_list(
        &self,
        folders: &[Option<gpui::SharedString>],
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let focused = self.focused_line(window);
        let last = self.lines() - 1;
        self.drawn.borrow_mut().line_parts = vec![Vec::new(); self.tabs.len()];
        let lines = self.tabs.iter().zip(folders).enumerate();
        let lines = lines.map(|(index, (tab, folder))| {
            self.line(index, tab, folder.clone(), focused == Some(index), cx)
        });
        let drawn = self.drawn.clone();
        div()
            .track_focus(&self.list_focus)
            .flex_none()
            .w(width(window.viewport_size().width))
            .h_full()
            .flex()
            .flex_col()
            .bg(color(Token::Surface, cx))
            .border_r_1()
            .border_color(color(Token::Line, cx))
            .text_color(color(Token::Muted, cx))
            .text_size(px(13.))
            .line_height(px(20.))
            .on_action(cx.listener(Self::press_in_list))
            .on_action(cx.listener(|shell, _: &Up, _, cx| {
                shell.select(shell.selected().saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|shell, _: &Down, _, cx| shell.select(shell.selected() + 1, cx)))
            .on_action(cx.listener(|shell, _: &Home, _, cx| shell.select(0, cx)))
            .on_action(cx.listener(move |shell, _: &End, _, cx| shell.select(last, cx)))
            .on_action(cx.listener(|shell, _: &Newline, window, cx| {
                // A folder has nothing to show.
                if shell.selected() < shell.tabs.len() {
                    shell.show(shell.selected(), window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &Dismiss, window, cx| {
                shell.focus_text(window, cx);
            }))
            .on_children_prepainted(move |bounds, _, _| {
                drawn.borrow_mut().button = bounds.first().copied();
            })
            .child(Self::list_button(cx))
            .child(
                div()
                    .id("documents")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .children(lines)
                    .children(self.folder_lines(focused, cx)),
            )
    }

    /// A line without its content.
    pub(super) fn list_line(id: impl Into<ElementId>) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .h(px(28.))
            .px(px(10.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .border_2()
            .border_color(Hsla::transparent_black())
    }

    /// The line of a document.
    fn line(
        &self,
        index: usize,
        tab: &Tab,
        folder: Option<gpui::SharedString>,
        is_selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let document = tab.editor.entity_id();
        let accent = color(Token::Accent, cx);
        let drawn = self.drawn.clone();
        Self::list_line(("document", index))
            .on_children_prepainted(move |bounds, _, _| {
                drawn.borrow_mut().line_parts[index] = bounds;
            })
            .when(index == self.layout.active(), |line| {
                line.bg(color(Token::Selection, cx))
                    .text_color(color(Token::Text, cx))
            })
            .when(is_selected, |line| line.border_color(accent))
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.show_document(document, window, cx);
            }))
            .children(tab.parts(folder, cx))
    }
}

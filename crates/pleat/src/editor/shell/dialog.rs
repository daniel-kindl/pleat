//! The dialog for edits that a close or a reload would lose (plan increment 12h,
//! R-011).
//!
//! Pleat draws it itself: a dialog of the system blocks the window on Windows.
//! The view of the window puts it beside everything else, so no command of the
//! window or of its documents runs while the keyboard is in it.

use std::rc::Rc;

use gpui::{
    App, Bounds, ClickEvent, Context, EntityId, Focusable, IntoElement, Pixels, ScrollHandle,
    SharedString, Window, black, div, prelude::*, px,
};
use pleat_config::Token;

use super::Shell;
use super::window_workspace::Opened;
use crate::editor::files::{SavedAs, Saving};
use crate::editor::{Dismiss, Down, Left, Newline, PageDown, PageUp, Right, Up};
use crate::session;
use crate::strings::{self, button};
use crate::theme::color;

const WIDTH: Pixels = px(440.);

/// The answers in the order of the buttons. The last one is a cancel.
const CLOSE: &[(Answer, &str)] = &[
    (Answer::Save, button::SAVE),
    (Answer::GiveUp, button::DO_NOT_SAVE),
    (Answer::Cancel, button::CANCEL),
];
const RELOAD: &[(Answer, &str)] = &[
    (Answer::Reload, button::DISCARD_AND_RELOAD),
    (Answer::Cancel, button::CANCEL),
];
const FOLDERS: &[(Answer, &str)] = &[
    (Answer::Show, button::SHOW_FOLDERS),
    (Answer::LeaveOut, button::LEAVE_OUT),
    (Answer::Cancel, button::CANCEL),
];

/// The most that the paths of a question take of the height.
const PATHS_HEIGHT: Pixels = px(240.);
/// How far a key moves them.
const PATHS_STEP: Pixels = px(200.);

/// More than any question has.
const MOST_ANSWERS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Save,
    /// The edits are lost.
    GiveUp,
    /// The edits are lost.
    Reload,
    /// The unknown folders are shown from now on.
    Show,
    LeaveOut,
    Cancel,
}

/// The documents whose edits the user gives up when the window closes, each at
/// this revision. A cancel keeps them all.
type GivenUp = Vec<(EntityId, u64)>;

/// What goes on after the answer.
enum Then {
    CloseTab,
    CloseWindow(GivenUp),
    Reload,
    OpenWorkspace(Opened),
}

impl Then {
    const fn answers(&self) -> &'static [(Answer, &'static str)] {
        match self {
            Self::CloseTab | Self::CloseWindow(_) => CLOSE,
            Self::Reload => RELOAD,
            Self::OpenWorkspace(_) => FOLDERS,
        }
    }
}

/// Asks about the edits of the shown document, or about folders.
pub struct Question {
    /// The number of this question in the window: see [`Shell::asked`].
    number: usize,
    document: EntityId,
    text: SharedString,
    /// Each path that it is about, on a line of its own.
    paths: Vec<SharedString>,
    scroll: ScrollHandle,
    then: Then,
    /// The answer that the keyboard is on.
    selected: usize,
}

impl Shell {
    /// Asks before the tab of `document` closes, if it has edits to lose.
    pub(super) fn may_close_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let loses = self.tabs[index].editor.read(cx).loses_edits_at_close();
        if loses {
            self.ask(index, Then::CloseTab, window, cx);
        }
        !loses
    }

    /// Whether the window can close now. Else it asks about the first document
    /// with edits to lose, and closes the window after the last answer.
    pub fn may_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ask_for_each(Vec::new(), window, cx)
    }

    fn ask_for_each(
        &mut self,
        given_up: GivenUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let loses = self.tabs.iter().position(|tab| {
            let editor = tab.editor.read(cx);
            let given_up = given_up.contains(&(tab.editor.entity_id(), editor.buffer.revision()));
            !given_up && editor.loses_edits_at_close()
        });
        if let Some(index) = loses {
            self.ask(index, Then::CloseWindow(given_up), window, cx);
        } else {
            session::window_closes(self.state(cx), cx);
        }
        loses.is_none()
    }

    /// Asks before `document` is read from its file again.
    pub(super) fn ask_to_reload(
        &mut self,
        document: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.index_of(document) {
            self.ask(index, Then::Reload, window, cx);
        }
    }

    /// Shows the document that the question is about.
    fn ask(&mut self, index: usize, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        self.show(index, window, cx);
        let name = self.editor().read(cx).name();
        let text = match then {
            Then::Reload => strings::discard_edits_and_reload(&name),
            _ => strings::save_edits(&name),
        };
        self.put_question(text, Vec::new(), then, window, cx);
    }

    /// Asks whether Pleat may show the folders in `paths`, which `plugin` names.
    pub(super) fn ask_for_folders(
        &mut self,
        opened: Opened,
        plugin: &str,
        paths: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(self.layout.active(), window, cx);
        let text = strings::show_folders(&plugin);
        self.put_question(text, paths, Then::OpenWorkspace(opened), window, cx);
    }

    fn put_question(
        &mut self,
        text: String,
        paths: Vec<SharedString>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The keyboard starts on the answer that loses nothing.
        let selected = match then {
            Then::CloseTab | Then::CloseWindow(_) => 0,
            Then::Reload | Then::OpenWorkspace(_) => 1,
        };
        self.question = Some(Question {
            number: self.asked,
            document: self.editor().entity_id(),
            text: text.into(),
            paths,
            scroll: ScrollHandle::new(),
            then,
            selected,
        });
        window.focus(&self.question_focus, cx);
    }

    /// Moves the paths of the question by a part of what shows of them.
    fn scroll_paths(&self, step: Pixels, cx: &mut Context<Self>) {
        if let Some(question) = &self.question {
            let scroll = &question.scroll;
            let mut offset = scroll.offset();
            offset.y = (offset.y + step).clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(offset);
            cx.notify();
        }
    }

    /// Answers question `number`. A click goes to what the last frame drew, which
    /// may be the question before. GPUI draws a frame before a key, if one is due.
    fn answer(
        &mut self,
        number: usize,
        answer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut question) = self.question.take_if(|question| question.number == number) else {
            return;
        };
        cx.notify();
        let editor = self.editor().clone();
        window.focus(&editor.focus_handle(cx), cx);
        match question.then.answers()[answer].0 {
            Answer::Cancel => {}
            Answer::Show => {
                if let Then::OpenWorkspace(opened) = question.then {
                    self.show_folders(opened, window, cx);
                }
            }
            Answer::LeaveOut => {
                if let Then::OpenWorkspace(opened) = question.then {
                    self.take_workspace(opened, false, window, cx);
                }
            }
            Answer::Reload => editor.update(cx, |editor, cx| editor.reload_now(window, cx)),
            Answer::GiveUp => {
                if let Then::CloseWindow(given_up) = &mut question.then {
                    given_up.push((question.document, editor.read(cx).buffer.revision()));
                    self.go_on(question, window, cx);
                } else if let Some(index) = self.index_of(question.document) {
                    self.remove(index, window, cx);
                }
            }
            Answer::Save => match editor.update(cx, |editor, cx| editor.save_now(window, cx)) {
                Saving::Done(true) => self.go_on(question, window, cx),
                Saving::Done(false) => {}
                Saving::Asks(saved) => cx
                    .spawn_in(window, async move |shell, cx| {
                        let saved = saved.await;
                        shell
                            .update_in(cx, |shell, window, cx| {
                                shell.saved_as(saved, question, window, cx);
                            })
                            .ok();
                    })
                    .detach(),
            },
        }
    }

    /// Goes on after the user has chosen a file or none for the document. The
    /// window works meanwhile: what showed another document ended the close.
    fn saved_as(
        &mut self,
        saved: SavedAs,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asked != question.number {
            return;
        }
        match saved {
            SavedAs::Yes => self.go_on(question, window, cx),
            SavedAs::No => {}
            SavedAs::Canceled => {
                let name = self.editor().read(cx).name();
                self.report(strings::not_closed(&name), cx);
            }
        }
    }

    /// Closes what the question was about, unless there are other edits to ask
    /// for, such as the ones made while a file name was chosen.
    fn go_on(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        match question.then {
            Then::CloseTab => self.close(question.document, window, cx),
            Then::Reload | Then::OpenWorkspace(_) => {}
            Then::CloseWindow(given_up) => {
                if self.ask_for_each(given_up, window, cx) {
                    window.remove_window();
                }
            }
        }
    }

    fn select_answer(&mut self, step: usize, cx: &mut Context<Self>) {
        if let Some(question) = &mut self.question {
            let count = question.then.answers().len();
            question.selected = (question.selected + step) % count;
            cx.notify();
        }
    }

    /// The question and its answers, with brackets around the selected one, for
    /// the smoke driver. None if the last frame has no dialog.
    pub fn dialog(&self) -> Option<String> {
        let question = self.question.as_ref()?;
        let answers = question.then.answers();
        let drawn = self.drawn.borrow().answers.len() == answers.len();
        let answers = answers.iter().enumerate().map(|(index, (_, name))| {
            if index == question.selected {
                format!("[{name}]")
            } else {
                (*name).to_owned()
            }
        });
        let answers: Vec<_> = answers.collect();
        let text = [&question.text].into_iter().chain(&question.paths);
        let text: Vec<_> = text.map(SharedString::as_ref).collect();
        drawn.then(|| format!("{} | {}", text.join(" "), answers.join(" | ")))
    }

    /// Where the last frame drew the answer at `index`.
    pub fn drawn_answer(&self, index: usize) -> Option<Bounds<Pixels>> {
        self.drawn.borrow().answers.get(index).copied()
    }

    pub(super) fn dialog_element(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.drawn.borrow_mut().answers.clear();
        let question = self.question.as_ref()?;
        let number = question.number;
        let last = question.then.answers().len() - 1;
        let next = |shell: &mut Self, cx: &mut Context<Self>| shell.select_answer(1, cx);
        let previous = move |shell: &mut Self, cx: &mut Context<Self>| {
            shell.select_answer(last, cx);
        };
        let dialog = div()
            .key_context("Dialog")
            .track_focus(&self.question_focus)
            .on_action(cx.listener(move |shell, _: &Right, _, cx| next(shell, cx)))
            .on_action(cx.listener(move |shell, _: &Down, _, cx| next(shell, cx)))
            .on_action(cx.listener(move |shell, _: &Left, _, cx| previous(shell, cx)))
            .on_action(cx.listener(move |shell, _: &Up, _, cx| previous(shell, cx)))
            .on_action(cx.listener(move |shell, _: &Newline, window, cx| {
                // A key before this one may have moved it since the last frame.
                let selected = shell.question.as_ref().map(|question| question.selected);
                if let Some(selected) = selected {
                    shell.answer(number, selected, window, cx);
                }
            }))
            .on_action(cx.listener(move |shell, _: &Dismiss, window, cx| {
                shell.answer(number, last, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &PageDown, _, cx| {
                shell.scroll_paths(-PATHS_STEP, cx);
            }))
            .on_action(cx.listener(|shell, _: &PageUp, _, cx| {
                shell.scroll_paths(PATHS_STEP, cx);
            }))
            .w_full()
            .max_w(WIDTH)
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .bg(color(Token::Surface, cx))
            .text_color(color(Token::Text, cx))
            .text_size(px(13.))
            .line_height(px(20.))
            .border_1()
            .border_color(color(Token::Line, cx))
            .rounded(px(8.))
            .shadow_lg()
            .child(question.text.clone())
            .when(!question.paths.is_empty(), |dialog| {
                let paths = div()
                    .id("paths")
                    .max_h(PATHS_HEIGHT)
                    .overflow_y_scroll()
                    .track_scroll(&question.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(4.));
                let lines = question.paths.iter().cloned();
                dialog.child(paths.children(lines.map(|line| div().flex_none().child(line))))
            })
            .child(self.answers(question, cx));
        Some(
            div()
                .absolute()
                .inset_0()
                // Nothing behind it gets the mouse.
                .occlude()
                .bg(black().opacity(0.4))
                .p(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .child(dialog),
        )
    }

    fn answers(&self, question: &Question, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (number, selected) = (question.number, question.selected);
        let drawn = Rc::clone(&self.drawn);
        let answers = question.then.answers().iter().enumerate();
        let answers = answers.map(|(index, (_, name))| {
            let edge = if index == selected {
                Token::Accent
            } else {
                Token::Line
            };
            div()
                // A press on an earlier question is none on this one.
                .id(("answer", number * MOST_ANSWERS + index))
                .px(px(12.))
                .py(px(4.))
                .bg(color(Token::Background, cx))
                .border_2()
                .border_color(color(edge, cx))
                .rounded(px(4.))
                .child(*name)
                .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                    shell.answer(number, index, window, cx);
                }))
        });
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_end()
            .gap(px(8.))
            .on_children_prepainted(move |bounds, _: &mut Window, _: &mut App| {
                drawn.borrow_mut().answers = bounds;
            })
            .children(answers.collect::<Vec<_>>())
    }
}

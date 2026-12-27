//! The banners of a document (plan increment 12h2, R-011): what the user has to
//! decide about it, between its tabs and its text. A banner stays until its
//! cause is gone, also in a pane without the focus. The ones of the window
//! (`window_banner.rs`) look the same.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{App, Bounds, ClickEvent, Context, Div, Pixels, Window, div, prelude::*, px};
use pleat_config::{Shortcut, Token};

use super::{
    CompareWithDisk, DiscardRecovery, Dismiss, Editor, Overwrite, Recover, ReloadFromDisk, Save,
    SaveAs, SaveAsUtf8,
};
use crate::theme::color;

/// The least width of the text beside its choices, in logical pixels.
const TEXT_LEAST: f32 = 160.;

pub(super) struct Banner {
    pub text: String,
    pub choices: &'static [Choice],
}

/// A button. It does what its command does, for the document of the banner.
pub(super) struct Choice {
    title: &'static str,
    /// None for the key that is no command, `Esc`.
    command: Option<&'static str>,
    run: fn(&mut Editor, &mut Window, &mut Context<Editor>),
}

const COMPARE: Choice = Choice {
    title: "Compare",
    command: Some("pleat.compare-with-disk"),
    run: |editor, window, cx| editor.compare_with_disk(&CompareWithDisk, window, cx),
};
const RELOAD: Choice = Choice {
    title: "Reload",
    command: Some("pleat.reload-from-disk"),
    run: |editor, window, cx| editor.reload_from_disk(&ReloadFromDisk, window, cx),
};
const SAVE_AS: Choice = Choice {
    title: "Save as",
    command: Some("pleat.save-as"),
    run: |editor, window, cx| editor.save_as(&SaveAs, window, cx),
};
const OVERWRITE: Choice = Choice {
    title: "Overwrite",
    command: Some("pleat.overwrite"),
    run: |editor, window, cx| editor.overwrite(&Overwrite, window, cx),
};
const SAVE: Choice = Choice {
    title: "Save",
    command: Some("pleat.save"),
    run: |editor, window, cx| editor.save(&Save, window, cx),
};
const TRY_AGAIN: Choice = Choice {
    title: "Try again",
    ..SAVE
};

pub(super) const CHANGED: &[Choice] = &[COMPARE, RELOAD];
pub(super) const CONFLICT: &[Choice] = &[COMPARE, RELOAD, SAVE_AS, OVERWRITE];
pub(super) const DELETED: &[Choice] = &[SAVE, SAVE_AS];
const NOT_SAVED: &[Choice] = &[TRY_AGAIN, SAVE_AS];
const NOT_ENCODED: &[Choice] = &[
    Choice {
        title: "Save as UTF-8",
        command: Some("pleat.save-as-utf-8"),
        run: |editor, window, cx| editor.save_as_utf8(&SaveAsUtf8, window, cx),
    },
    Choice {
        title: "Cancel",
        command: None,
        run: |editor, window, cx| editor.dismiss(&Dismiss, window, cx),
    },
];
pub(super) const RECOVERY: &[Choice] = &[
    Choice {
        title: "Recover",
        command: Some("pleat.recover"),
        run: |editor, window, cx| editor.recover(&Recover, window, cx),
    },
    Choice {
        title: "Discard",
        command: Some("pleat.discard-recovery"),
        run: |editor, window, cx| editor.discard_recovery(&DiscardRecovery, window, cx),
    },
];

/// Where the last frame drew the banners, and the buttons of each.
#[derive(Default)]
pub(super) struct Drawn {
    banners: Vec<Bounds<Pixels>>,
    choices: Vec<Vec<Bounds<Pixels>>>,
    /// Whether a button of that frame was pressed: a second press would be for
    /// what the first one has left there, which the user has not seen.
    pressed: bool,
}

pub(super) type SharedDrawn = Rc<RefCell<Drawn>>;

impl Drawn {
    /// Whether this is the first press since the frame.
    pub(super) fn press(&mut self) -> bool {
        !std::mem::replace(&mut self.pressed, true)
    }

    /// The next frame draws so many banners.
    pub(super) fn expect(&mut self, banners: usize) {
        *self = Self {
            banners: Vec::new(),
            choices: vec![Vec::new(); banners],
            pressed: false,
        };
    }

    /// Notes where the banners are, which are the first of `children`.
    pub(super) fn note(&mut self, mut children: Vec<Bounds<Pixels>>) {
        children.truncate(self.choices.len());
        self.banners = children;
    }

    /// The banners as the smoke driver reads them: the text, then each choice
    /// with its shortcut. An error if the last frame did not draw them so.
    pub(super) fn describe(&self, banners: &[Described]) -> Result<String, String> {
        if self.banners.len() != banners.len() {
            return Err("the last frame has other banners".to_owned());
        }
        let mut lines = Vec::new();
        for (index, (text, choices)) in banners.iter().enumerate() {
            let place = self.banners[index];
            let buttons = &self.choices[index];
            let inside = |button: &Bounds<Pixels>| {
                button.left() >= place.left()
                    && button.right() <= place.right()
                    && button.top() >= place.top()
                    && button.bottom() <= place.bottom()
            };
            if buttons.len() != choices.len() || !buttons.iter().all(inside) {
                return Err(format!("a button of {text:?} is not in its banner"));
            }
            let choices = choices.iter();
            let choices =
                choices.map(|(title, keys)| format!("{title} {keys}").trim_end().to_owned());
            let parts: Vec<_> = [text.clone()].into_iter().chain(choices).collect();
            lines.push(parts.join(" | "));
        }
        Ok(lines.join(" || "))
    }

    /// Where the first button with this title is; `titles` are those of each
    /// banner.
    pub(super) fn button(&self, titles: &[Vec<&str>], title: &str) -> Option<Bounds<Pixels>> {
        let mut found = titles.iter().enumerate().filter_map(|(index, titles)| {
            let place = titles.iter().position(|other| *other == title)?;
            self.choices.get(index)?.get(place).copied()
        });
        found.next()
    }
}

/// The text of a banner, and the title and the shortcut of each choice.
pub(super) type Described = (String, Vec<(&'static str, String)>);

type Press = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(super) struct Button {
    pub title: &'static str,
    /// Empty without a shortcut.
    pub keys: String,
    pub press: Press,
}

/// The banner at `index`, which notes where its buttons are.
pub(super) fn element(
    index: usize,
    text: &str,
    buttons: Vec<Button>,
    drawn: &SharedDrawn,
    cx: &App,
) -> Div {
    let buttons = buttons.into_iter().enumerate().map(|(place, button)| {
        let muted = color(Token::Muted, cx);
        let keys = (!button.keys.is_empty()).then(|| div().text_color(muted).child(button.keys));
        div()
            .id(("choice", index * 8 + place))
            .flex()
            .flex_none()
            .gap(px(8.))
            .px(px(8.))
            .bg(color(Token::Background, cx))
            .border_1()
            .border_color(color(Token::Line, cx))
            .rounded(px(4.))
            .child(button.title)
            .children(keys)
            .on_click(button.press)
    });
    let drawn = Rc::clone(drawn);
    div()
        .flex_none()
        .w_full()
        .px(px(12.))
        .py(px(4.))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(4.))
        .bg(color(Token::Surface, cx))
        .border_l_4()
        .border_color(color(Token::Warning, cx))
        .text_color(color(Token::Text, cx))
        .text_size(px(13.))
        .line_height(px(20.))
        .child(div().flex_1().min_w(px(TEXT_LEAST)).child(text.to_owned()))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.))
                .on_children_prepainted(move |bounds, _, _| {
                    drawn.borrow_mut().choices[index] = bounds;
                })
                .children(buttons.collect::<Vec<_>>()),
        )
}

impl Editor {
    /// From the top.
    fn banners(&self) -> Vec<Banner> {
        // The offer to save as UTF-8 goes with an edit, and its banner with it.
        let choices = if self.target.utf8_destination().is_some() {
            NOT_ENCODED
        } else {
            NOT_SAVED
        };
        let failure = self.save_failure.clone();
        let failure = failure.map(|text| Banner { text, choices });
        let banners = [self.external_banner(), failure, self.recovery_banner()];
        banners.into_iter().flatten().collect()
    }

    /// Says in a banner why the text is not saved.
    pub(super) fn save_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.report(message.clone(), cx);
        // The banner says it.
        self.status = super::SharedString::default();
        self.save_failure = Some(message);
    }

    /// The offer to save as UTF-8 was for the text as it was.
    pub(super) fn withdraw_utf8_offer(&mut self) {
        if self.target.utf8_destination().is_some() {
            self.target.withdraw_offer();
            self.save_failure = None;
        }
    }

    fn choice_keys(&self, choice: &Choice, cx: &App) -> String {
        let shortcuts = &self.tools.read(cx).shortcuts;
        choice.command.map_or_else(
            || "Esc".to_owned(),
            |command| shortcuts.of(command).map_or_default(Shortcut::label),
        )
    }

    pub(super) fn banner_elements(&self, cx: &Context<Self>) -> Vec<Div> {
        let banners = self.banners();
        self.drawn_banners.borrow_mut().expect(banners.len());
        let banners = banners.into_iter().enumerate();
        let banners = banners.map(|(index, banner)| self.banner_element(index, &banner, cx));
        banners.collect()
    }

    fn banner_element(&self, index: usize, banner: &Banner, cx: &Context<Self>) -> Div {
        let buttons = banner.choices.iter().map(|choice| {
            let (text, run) = (banner.text.clone(), choice.run);
            let press = cx.listener(move |editor, _: &ClickEvent, window, cx| {
                let first = editor.drawn_banners.borrow_mut().press();
                // The next frame takes presses again.
                cx.notify();
                // Another question may be there since that frame.
                let now = editor.banners().into_iter().nth(index);
                if first && now.is_some_and(|now| now.text == text) {
                    run(editor, window, cx);
                }
            });
            Button {
                title: choice.title,
                keys: self.choice_keys(choice, cx),
                press: Box::new(press),
            }
        });
        element(
            index,
            &banner.text,
            buttons.collect(),
            &self.drawn_banners,
            cx,
        )
    }

    /// How high the text and the banners over it are: as high as the panel of a
    /// plugin beside them.
    pub(super) fn drawn_height(&self) -> Option<Pixels> {
        let text = self.text_bounds()?;
        let drawn = self.drawn_banners.borrow();
        Some(height_with(text, drawn.banners.first()))
    }

    /// The banners as the smoke driver reads them: the text, then each choice with
    /// its shortcut. An error if the last frame did not draw them in their place.
    pub fn drawn_banner_text(&self, cx: &App) -> Result<String, String> {
        let drawn = self.drawn_banners.borrow();
        let text = self.text_bounds().ok_or("the text is not laid out yet")?;
        let banners = &drawn.banners;
        if banners.iter().any(|banner| banner.bottom() > text.top()) {
            return Err("a banner is over the text".to_owned());
        }
        let banners = self.banners().into_iter().map(|banner| {
            let choices = banner.choices.iter();
            let choices = choices.map(|choice| (choice.title, self.choice_keys(choice, cx)));
            (banner.text, choices.collect())
        });
        drawn.describe(&banners.collect::<Vec<_>>())
    }

    /// Where the last frame drew the first button with this title.
    pub fn drawn_choice(&self, title: &str) -> Option<Bounds<Pixels>> {
        let titles = self.banners().into_iter();
        let titles = titles.map(|banner| banner.choices.iter().map(|c| c.title).collect());
        let drawn = self.drawn_banners.borrow();
        drawn.button(&titles.collect::<Vec<_>>(), title)
    }
}

/// The height from the first banner, if there is one, to the end of the text.
fn height_with(text: Bounds<Pixels>, first: Option<&Bounds<Pixels>>) -> Pixels {
    text.bottom() - first.map_or(text.top(), Bounds::top)
}

#[cfg(test)]
mod tests {
    use gpui::{bounds, point, px, size};

    use super::{CHANGED, CONFLICT, DELETED, NOT_ENCODED, NOT_SAVED, RECOVERY, height_with};
    use crate::editor::commands::COMMANDS;

    #[test]
    fn a_banner_takes_no_height_from_a_panel() {
        let whole = bounds(point(px(8.), px(36.)), size(px(600.), px(500.)));
        assert_eq!(height_with(whole, None), px(500.));
        let banner = bounds(point(px(0.), px(36.)), size(px(616.), px(28.)));
        let below = bounds(point(px(8.), px(64.)), size(px(600.), px(472.)));
        assert_eq!(height_with(below, Some(&banner)), px(500.));
    }

    #[test]
    fn each_choice_names_a_command_of_pleat() {
        let all = [CHANGED, CONFLICT, DELETED, NOT_ENCODED, NOT_SAVED, RECOVERY];
        for choice in all.into_iter().flatten() {
            let known = |id| COMMANDS.iter().any(|command| command.id == id);
            assert!(choice.command.is_none_or(known), "{}", choice.title);
        }
    }
}

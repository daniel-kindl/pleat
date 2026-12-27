//! The banners of a window (plan increment 12h3, R-022), over all its panes:
//! what belongs to no document. They are about the plugins that are off.

use gpui::{App, Bounds, Context, Div, Pixels};
use pleat_config::Shortcut;
use pleat_plugins::PluginHost;

use super::Shell;
use crate::editor::banner::{Button, element};
use crate::editor::quarantine;
use crate::editor::safe_mode::{self, Plugins};
use crate::strings::{self, button};

struct Banner {
    text: String,
    choices: Vec<Choice>,
}

struct Choice {
    title: &'static str,
    /// The command that does the same, if there is one.
    command: Option<&'static str>,
    act: Act,
}

#[derive(Clone)]
enum Act {
    Choose(Plugins),
    Enable {
        id: String,
        name: String,
    },
    Close(String),
    /// Closes the banner of [`quarantine::unsaved`].
    Read,
}

impl Act {
    fn run(self, cx: &mut App) {
        match self {
            Self::Choose(plugins) => safe_mode::choose(plugins, cx),
            Self::Enable { id, name } => quarantine::enable(&id, &name, cx),
            Self::Close(id) => quarantine::close(id, cx),
            Self::Read => quarantine::read_unsaved(cx),
        }
    }
}

/// The offer after two failed starts.
fn offer() -> Banner {
    let choice = |title, command, plugins| Choice {
        title,
        command: Some(command),
        act: Act::Choose(plugins),
    };
    Banner {
        text: strings::FAILED_TO_START_TWICE.to_owned(),
        choices: vec![
            choice(
                button::USE_SAFE_MODE,
                "pleat.keep-plugins-off",
                Plugins::Off,
            ),
            choice(
                button::TURN_PLUGINS_ON,
                "pleat.turn-plugins-on",
                Plugins::On,
            ),
        ],
    }
}

fn disabled(id: &str, name: &str) -> Banner {
    let choice = |title, act| Choice {
        title,
        command: None,
        act,
    };
    let (id, name) = (id.to_owned(), name.to_owned());
    Banner {
        text: strings::off_because_it_failed(&name),
        choices: vec![
            choice(
                button::ENABLE,
                Act::Enable {
                    id: id.clone(),
                    name,
                },
            ),
            choice(button::CLOSE, Act::Close(id)),
        ],
    }
}

fn unsaved(text: String) -> Banner {
    Banner {
        text,
        choices: vec![Choice {
            title: button::CLOSE,
            command: None,
            act: Act::Read,
        }],
    }
}

impl Shell {
    /// From the top.
    fn banners(&self, cx: &App) -> Vec<Banner> {
        if Plugins::now(cx) == Plugins::Offered {
            return vec![offer()];
        }
        let tools = self.tools.read(cx);
        let plugins = tools.plugins.as_ref();
        let plugins = plugins.map_or_default(PluginHost::quarantined).into_iter();
        let plugins = plugins.filter(|(id, _)| !quarantine::is_closed(id, cx));
        let failure = quarantine::unsaved(cx).map(unsaved);
        failure
            .into_iter()
            .chain(plugins.map(|(id, name)| disabled(id, name)))
            .collect()
    }

    /// Does what the first button Close does.
    pub(super) fn close_banner(&self, cx: &mut Context<Self>) {
        let mut choices = self.banners(cx).into_iter().flat_map(|b| b.choices);
        match choices.find(|choice| matches!(choice.act, Act::Close(_) | Act::Read)) {
            Some(choice) => choice.act.run(cx),
            None => self.report(strings::NO_BANNER_TO_CLOSE.to_owned(), cx),
        }
    }

    fn keys_of(&self, choice: &Choice, cx: &App) -> String {
        let shortcuts = &self.tools.read(cx).shortcuts;
        let shortcut = choice.command.and_then(|command| shortcuts.of(command));
        shortcut.map_or_default(Shortcut::label)
    }

    pub(super) fn banner_elements(&self, cx: &Context<Self>) -> Vec<Div> {
        let banners = self.banners(cx);
        self.drawn_banners.borrow_mut().expect(banners.len());
        let banners = banners.into_iter().enumerate().map(|(index, banner)| {
            let buttons = banner.choices.iter().map(|choice| {
                let (text, act) = (banner.text.clone(), choice.act.clone());
                let press = cx.listener(move |shell, _, _, cx| {
                    let first = shell.drawn_banners.borrow_mut().press();
                    // The next frame takes presses again.
                    cx.notify();
                    // Another one may be there since that frame.
                    let now = shell.banners(cx).into_iter().nth(index);
                    if first && now.is_some_and(|now| now.text == text) {
                        act.clone().run(cx);
                    }
                });
                Button {
                    title: choice.title,
                    keys: self.keys_of(choice, cx),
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
        });
        banners.collect()
    }

    /// The banners as the smoke driver reads them. An error if the last frame
    /// did not draw them so.
    pub fn drawn_banner_text(&self, cx: &App) -> Result<String, String> {
        let banners = self.banners(cx).into_iter().map(|banner| {
            let choices = banner.choices.iter();
            let choices = choices.map(|choice| (choice.title, self.keys_of(choice, cx)));
            let choices = choices.collect();
            (banner.text, choices)
        });
        let banners: Vec<_> = banners.collect();
        self.drawn_banners.borrow().describe(&banners)
    }

    /// Where the last frame drew the first button with this title.
    pub fn drawn_choice(&self, title: &str, cx: &App) -> Option<Bounds<Pixels>> {
        let titles = self.banners(cx).into_iter();
        let titles = titles.map(|banner| banner.choices.iter().map(|c| c.title).collect());
        let titles: Vec<_> = titles.collect();
        self.drawn_banners.borrow().button(&titles, title)
    }
}

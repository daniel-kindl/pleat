//! Which command a shortcut runs (R-030, plan increment 12d2).
//!
//! The window decides it, not the keymap of GPUI, which all windows share: the
//! plugins of two windows need not have the same commands. The keymap only
//! turns each shortcut that some window uses into [`Press`].

use std::collections::{BTreeMap, BTreeSet};

use gpui::{Action, App, Context, Global, KeyBinding, Window};
use pleat_config::{Settings, Shortcut};
use pleat_plugins::PluginHost;

use super::Editor;
use super::commands::{COMMANDS, PALETTE};
use crate::config::Config;
use crate::strings;

/// Where a shortcut holds. The later one is inside the earlier one, and is the
/// more specific one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// Everywhere in the window, also in the palette.
    Window,
    /// Where the text has the focus.
    Text,
}

/// Who wants it. A later one wins over an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Plugin,
    Pleat,
    User,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Binding {
    shortcut: Shortcut,
    place: Place,
    source: Source,
    /// Empty if the user wants no command there, as in the file.
    command: String,
}

/// A shortcut that some commands of plugins propose.
type Tie = (Shortcut, Vec<String>);
/// The command of each shortcut in each place, or an empty text for none.
type Winners = BTreeMap<(Shortcut, Place), String>;

/// The shortcuts of a window.
#[derive(Debug, Default)]
pub struct Shortcuts {
    bindings: Vec<Binding>,
    winners: Winners,
    /// What the plugins of the window propose: a command, and its shortcut.
    proposals: Vec<(String, String)>,
    /// What a window says about them.
    pub notice: Option<String>,
}

/// The winner for each shortcut in each place. If only plugins want it, and
/// more than one command, none gets it.
fn resolve(bindings: &[Binding]) -> (Winners, Vec<Tie>) {
    let mut wanted: BTreeMap<(Shortcut, Place), Vec<&Binding>> = BTreeMap::new();
    for binding in bindings {
        let key = (binding.shortcut.clone(), binding.place);
        wanted.entry(key).or_default().push(binding);
    }
    let mut winners = BTreeMap::new();
    let mut ties = Vec::new();
    for (key, wanting) in wanted {
        let best = wanting.iter().map(|binding| binding.source).max();
        let mut best = wanting.iter().filter(|b| Some(b.source) == best);
        let Some(winner) = best.next() else {
            continue;
        };
        let others: Vec<_> = best.collect();
        if others.is_empty() {
            winners.insert(key, winner.command.clone());
        } else {
            let commands = [winner].into_iter().chain(others);
            let commands = commands.map(|binding| binding.command.clone());
            ties.push((key.0, commands.collect()));
        }
    }
    (winners, ties)
}

/// Where the command `id` works, or a shortcut without one.
fn places(id: &str) -> &'static [Place] {
    if id.is_empty() || id == PALETTE {
        &[Place::Text, Place::Window]
    } else {
        &[Place::Text]
    }
}

impl Shortcuts {
    /// Those of `settings`, of Pleat and of `proposals`.
    pub fn new(settings: &Settings, proposals: Vec<(String, String)>) -> Self {
        let user = settings.keys.iter().flat_map(|(shortcut, command)| {
            // Wherever the command works: there, the user wins over the others.
            let command = command.clone().unwrap_or_default();
            let places = places(&command).to_vec().into_iter();
            places.map(move |place| Binding {
                shortcut: shortcut.clone(),
                place,
                source: Source::User,
                command: command.clone(),
            })
        });
        let own = COMMANDS.iter().flat_map(|command| {
            let place = match command.id {
                PALETTE => Place::Window,
                _ => Place::Text,
            };
            // A test parses each of them.
            let shortcuts = command.keys.iter().filter_map(|keys| keys.parse().ok());
            shortcuts.map(move |shortcut| Binding {
                shortcut,
                place,
                source: Source::Pleat,
                command: command.id.to_owned(),
            })
        });
        let mut bindings: Vec<_> = user.chain(own).collect();
        let mut problems = Vec::new();
        for (command, proposal) in &proposals {
            match proposal.parse() {
                Ok(shortcut) => bindings.push(Binding {
                    shortcut,
                    place: Place::Text,
                    source: Source::Plugin,
                    command: command.clone(),
                }),
                Err(expected) => {
                    problems.push(strings::not_a_shortcut(
                        command,
                        &format!("{proposal:?}"),
                        &expected,
                    ));
                }
            }
        }
        let (winners, ties) = resolve(&bindings);
        problems.extend(ties.iter().map(|(shortcut, commands)| {
            let (keys, commands) = (shortcut.label(), commands.join(strings::AND));
            strings::shortcut_of_several(&keys, &commands)
        }));
        Self {
            bindings,
            winners,
            proposals,
            notice: (!problems.is_empty()).then(|| strings::warning(&problems.join("; "))),
        }
    }

    /// The command of `shortcut` in `place`, if somebody wants it. It is empty
    /// if the user wants the shortcut to do nothing.
    fn command(&self, shortcut: &Shortcut, place: Place) -> Option<&str> {
        let places = [Place::Text, Place::Window].into_iter();
        let mut places = places.filter(|outer| *outer <= place);
        let winner = places.find_map(|place| self.winners.get(&(shortcut.clone(), place)));
        winner.map(String::as_str)
    }

    /// The shortcut that the palette shows for the command `id`: one of the
    /// user before the others.
    pub fn of(&self, id: &str) -> Option<&Shortcut> {
        let mut shortcuts = self.bindings.iter().filter(|binding| {
            binding.command == id && self.command(&binding.shortcut, Place::Text) == Some(id)
        });
        shortcuts.next().map(|binding| &binding.shortcut)
    }
}

/// The user pressed a shortcut that some window uses.
#[derive(Clone, Debug, PartialEq, Eq, Action)]
#[action(namespace = editor, no_json)]
pub struct Press(Shortcut);

/// The shortcuts in the keymap. One stays when no window uses it any more:
/// [`Editor::press`] then lets the key pass.
#[derive(Default)]
struct Bound(BTreeSet<Shortcut>);

impl Global for Bound {}

impl Editor {
    /// Follows the configuration, and what the plugins propose.
    pub(super) fn sync_shortcuts(&mut self, cx: &mut Context<Self>) {
        let shortcuts = Shortcuts::new(&Config::settings(cx), self.proposals(cx));
        let bound = &mut cx.default_global::<Bound>().0;
        let used = shortcuts.bindings.iter();
        let used = used.map(|binding| &binding.shortcut);
        let new: Vec<_> = used.filter(|s| bound.insert((*s).clone())).collect();
        let new = new.into_iter().filter_map(|shortcut| {
            let press = Box::new(Press(shortcut.clone()));
            let binding = KeyBinding::load(&shortcut.keystroke(), press, None, false, None, cx);
            // Only one that no keyboard has.
            binding.ok()
        });
        let new: Vec<_> = new.collect();
        cx.bind_keys(new);
        self.tools
            .update(cx, |tools, _| tools.shortcuts = shortcuts);
        self.sync_palette(cx);
        cx.notify();
    }

    /// Follows the plugins after a call of their host, which can come with each
    /// key press.
    pub(super) fn sync_proposals(&mut self, cx: &mut Context<Self>) {
        if self.proposals(cx) == self.tools.read(cx).shortcuts.proposals {
            self.sync_palette(cx);
        } else {
            self.sync_shortcuts(cx);
        }
    }

    fn proposals(&self, cx: &App) -> Vec<(String, String)> {
        let host = self.tools.read(cx).plugins.as_ref();
        let commands = host.map_or_default(PluginHost::commands);
        let proposals = commands.into_iter().filter_map(|command| {
            let shortcut = command.shortcut.as_ref()?;
            Some((command.id.clone(), shortcut.clone()))
        });
        let panels = host.map_or_default(PluginHost::surfaces);
        let panels = panels.into_iter().filter_map(|panel| {
            let shortcut = panel.shortcut.as_ref()?;
            Some((panel.id.clone(), shortcut.clone()))
        });
        proposals.chain(panels).collect()
    }

    /// The command of a shortcut where the text has the focus, or an empty text
    /// if it does nothing. None if nobody wants the shortcut.
    pub(super) fn command_of<'a>(&self, press: &Press, cx: &'a App) -> Option<&'a str> {
        let shortcuts = &self.tools.read(cx).shortcuts;
        shortcuts.command(&press.0, Place::Text)
    }

    /// Runs the command of a shortcut.
    pub(super) fn press(&mut self, press: &Press, window: &mut Window, cx: &mut Context<Self>) {
        let place = if self.palette().is_some() {
            Place::Window
        } else {
            Place::Text
        };
        let shortcuts = &self.tools.read(cx).shortcuts;
        let command = shortcuts.command(&press.0, place);
        match command.map(str::to_owned) {
            // Another binding of the key, such as one that moves the caret.
            None => cx.propagate(),
            Some(id) if id.is_empty() => {}
            Some(id) => self.run_by_id(&id, window, cx),
        }
    }

    /// Whether a plugin has the text transform `id`.
    pub(super) fn has_transform(&self, id: &str, cx: &App) -> bool {
        let host = self.tools.read(cx).plugins.as_ref();
        let transforms = host.map_or_default(PluginHost::transforms);
        transforms.iter().any(|transform| transform.id == id)
    }

    fn run_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = COMMANDS.iter().find(|command| command.id == id) {
            window.dispatch_action((command.action)(), cx);
            return;
        }
        if self.has_transform(id, cx) {
            self.run_transform(id, window, cx);
        } else if self.has_surface(id, cx) {
            self.toggle_panel(id, window, cx);
        } else {
            self.run_command(id, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pleat_config::{Settings, Shortcut};

    use super::{Binding, Place, Shortcuts, Source, resolve};

    fn shortcut(text: &str) -> Shortcut {
        text.parse().unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn binding(place: Place, source: Source, command: &str) -> Binding {
        Binding {
            shortcut: shortcut("ctrl+u"),
            place,
            source,
            command: command.to_owned(),
        }
    }

    /// The command of Ctrl+U where the text has the focus, and in the palette.
    fn winners(bindings: Vec<Binding>) -> [Option<String>; 2] {
        let (winners, _) = resolve(&bindings);
        let shortcuts = Shortcuts {
            bindings,
            winners,
            ..Shortcuts::default()
        };
        [Place::Text, Place::Window].map(|place| {
            let command = shortcuts.command(&shortcut("ctrl+u"), place);
            command.map(str::to_owned)
        })
    }

    /// Those of the user and of plugins over those of Pleat.
    fn shortcuts(user: &[(&str, &str)], plugins: &[(&str, &str)]) -> Shortcuts {
        let keys = user.iter().map(|(keys, command)| {
            let command = (!command.is_empty()).then(|| (*command).to_owned());
            (shortcut(keys), command)
        });
        let settings = Settings {
            keys: keys.collect::<BTreeMap<_, _>>(),
            ..Settings::default()
        };
        let plugins = plugins.iter();
        let plugins = plugins.map(|(id, keys)| ((*id).to_owned(), (*keys).to_owned()));
        Shortcuts::new(&settings, plugins.collect())
    }

    #[test]
    fn a_more_specific_place_wins_over_each_source() {
        let sources = [Source::Plugin, Source::Pleat, Source::User];
        for inner in sources {
            for outer in sources {
                let inner = binding(Place::Text, inner, "inner");
                let outer = binding(Place::Window, outer, "outer");
                let expected = [Some("inner".to_owned()), Some("outer".to_owned())];
                assert_eq!(winners(vec![inner.clone(), outer.clone()]), expected);
                assert_eq!(winners(vec![outer, inner]), expected);
            }
        }
    }

    #[test]
    fn in_one_place_the_user_wins_over_pleat_and_pleat_over_a_plugin() {
        let user = binding(Place::Text, Source::User, "user");
        let pleat = binding(Place::Text, Source::Pleat, "pleat");
        let plugin = binding(Place::Text, Source::Plugin, "plugin");
        for (bindings, expected) in [
            (vec![plugin.clone(), user.clone(), pleat.clone()], "user"),
            (vec![user, plugin.clone()], "user"),
            (vec![plugin.clone(), pleat], "pleat"),
            (vec![plugin], "plugin"),
        ] {
            assert_eq!(winners(bindings), [Some(expected.to_owned()), None]);
        }
    }

    #[test]
    fn two_plugins_with_one_shortcut_both_lose_it_and_are_named() {
        let both = [("a.b.run", "ctrl+u"), ("c.d.run", "Ctrl+U")];
        let tied = shortcuts(&[], &both);
        assert_eq!(tied.command(&shortcut("ctrl+u"), Place::Text), None);
        assert_eq!((tied.of("a.b.run"), tied.of("c.d.run")), (None, None));
        assert_eq!(
            tied.notice.as_deref(),
            Some(
                "Warning: Ctrl+U does nothing, because a.b.run and c.d.run want it: \
                 choose in [keys] of pleat.toml"
            )
        );
        // The user decides, and so does Pleat.
        let chosen = shortcuts(&[("ctrl+u", "c.d.run")], &both);
        let command = chosen.command(&shortcut("ctrl+u"), Place::Text);
        assert_eq!((command, chosen.notice.as_ref()), (Some("c.d.run"), None));
        let taken = shortcuts(&[], &[("a.b.run", "ctrl+s"), ("c.d.run", "ctrl+s")]);
        let command = taken.command(&shortcut("ctrl+s"), Place::Text);
        assert_eq!((command, taken.notice.as_ref()), (Some("pleat.save"), None));
    }

    #[test]
    fn the_user_can_move_a_command_and_take_a_shortcut_away() {
        let own = shortcuts(&[], &[]);
        assert_eq!(own.of("pleat.redo"), Some(&shortcut("ctrl+shift+z")));
        let user = [
            ("ctrl+r", "pleat.redo"),
            ("ctrl+s", ""),
            ("f1", "pleat.palette"),
        ];
        let moved = shortcuts(&user, &[]);
        assert_eq!(moved.of("pleat.redo"), Some(&shortcut("ctrl+r")));
        assert_eq!(moved.of("pleat.save"), None);
        // Nobody else gets the key then.
        assert_eq!(moved.command(&shortcut("ctrl+s"), Place::Text), Some(""));
        // Also in the palette, where the others do nothing.
        for (keys, expected) in [
            ("f1", Some("pleat.palette")),
            ("ctrl+shift+p", Some("pleat.palette")),
            ("ctrl+r", None),
        ] {
            assert_eq!(
                moved.command(&shortcut(keys), Place::Window),
                expected,
                "{keys}"
            );
        }
    }

    #[test]
    fn a_proposal_that_is_no_shortcut_is_named() {
        let wrong = shortcuts(&[], &[("a.b.run", "u")]);
        assert_eq!(wrong.of("a.b.run"), None);
        let notice = wrong.notice.unwrap_or_default();
        assert!(
            notice.starts_with("Warning: a.b.run: \"u\" is not a shortcut"),
            "{notice}"
        );
    }
}

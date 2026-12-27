//! The colors of all windows (plan increment 12e, spec R-004 and R-031): the
//! theme that `ui.theme` names, which is one of Pleat, a file or one of a plugin.

use std::collections::BTreeMap;
use std::io;

use gpui::{App, EntityId, Global, Rgba, Task};
use pleat_config::{Theme, ThemeReading, Token, read_theme};
use pleat_plugins::Color;

use crate::config::{Config, Held, more, read_file};
use crate::strings;

/// The folder of the theme files, next to `pleat.toml`.
const FOLDER: &str = "themes";

/// The same in all windows.
#[derive(Default)]
struct Current {
    /// The one that the user wants.
    name: String,
    /// Its colors, or the ones before it if it is wrong.
    theme: Theme,
    /// What its file held when it was last read.
    held: Option<Held>,
    notice: Option<String>,
    /// Follows its file.
    following: Option<Task<()>>,
    /// The themes of the plugins that run in each window, by their identifiers.
    offers: BTreeMap<EntityId, Vec<(String, Theme)>>,
    /// Whether the colors are those of a plugin.
    is_offer: bool,
}

impl Global for Current {}

struct Read {
    held: Held,
    result: Result<ThemeReading, Vec<String>>,
}

fn read(bytes: io::Result<Vec<u8>>) -> Read {
    let result = match &bytes {
        Ok(bytes) => {
            read_theme(bytes).map_err(|problems| problems.iter().map(ToString::to_string).collect())
        }
        Err(error) => Err(vec![strings::cannot_read_it(&error)]),
    };
    Read {
        held: bytes.into(),
        result,
    }
}

impl Current {
    /// Takes what the file of the theme holds, and says whether it is news.
    fn take(&mut self, read: Read) -> bool {
        if self.held.as_ref() == Some(&read.held) {
            return false;
        }
        self.held = Some(read.held);
        if self.held == Some(Held::Missing) {
            self.take_offer();
            return true;
        }
        let (problems, consequence) = match read.result {
            Ok(ThemeReading { theme, warnings }) => {
                self.theme = theme;
                self.is_offer = false;
                (
                    warnings.iter().map(ToString::to_string).collect(),
                    String::new(),
                )
            }
            Err(problems) => (problems, format!("; {}", strings::COLORS_BEFORE_HOLD)),
        };
        let file = format!("{FOLDER}/{}.toml", self.name);
        for problem in &problems {
            eprintln!("pleat: {file}, {problem}");
        }
        if !problems.is_empty() {
            crate::config::log_problems(file.as_ref(), problems.len());
        }
        self.notice = problems.first().map(|first| {
            let more = more(problems.len());
            strings::warning(&format!("{file}, {first}{more}{consequence}"))
        });
        true
    }

    /// Takes the theme of a plugin, as there is no file. Those of Pleat come
    /// back when its plugin does not run any more.
    fn take_offer(&mut self) {
        let mut offers = self.offers.values().flatten();
        let offer = offers.find(|(id, _)| *id == self.name);
        if let Some((_, theme)) = offer {
            self.theme = theme.clone();
            self.is_offer = true;
            self.notice = None;
            return;
        }
        if std::mem::take(&mut self.is_offer) {
            self.theme = Theme::default();
        }
        let name = &self.name;
        self.notice = Some(strings::warning(&strings::no_theme(&FOLDER, name)));
    }

    /// Takes the themes that the plugins of `window` have now, and says
    /// whether they are news.
    fn offer(&mut self, window: EntityId, themes: Vec<(String, Theme)>) -> bool {
        let before = self.offers.get(&window);
        if before.map_or(themes.is_empty(), |before| *before == themes) {
            return false;
        }
        if themes.is_empty() {
            self.offers.remove(&window);
        } else {
            self.offers.insert(window, themes);
        }
        if self.held != Some(Held::Missing) {
            return false;
        }
        self.take_offer();
        true
    }
}

/// Follows the configuration and the file of the theme, as long as the app
/// runs. The first window has its colors.
pub fn start(cx: &mut App) {
    cx.set_global(Current::default());
    select(cx);
    cx.observe_global::<Config>(select).detach();
}

fn select(cx: &mut App) {
    let name = Config::settings(cx).theme;
    if cx.global::<Current>().name == name {
        return;
    }
    let folder = Config::folder(cx);
    let current = cx.global_mut::<Current>();
    current.name.clone_from(&name);
    current.held = None;
    current.notice = None;
    current.following = None;
    current.is_offer = false;
    if let Some(theme) = Theme::named(&name) {
        current.theme = theme;
    } else if let Some(folder) = folder {
        let path = folder.join(FOLDER).join(format!("{name}.toml"));
        // Now: a window must not change its colors right after it opened.
        current.take(read(read_file(&path)));
        let tell = |read, cx: &mut App| {
            if cx.global_mut::<Current>().take(read) {
                cx.refresh_windows();
            }
        };
        let look = {
            let path = path.clone();
            move || read(read_file(&path))
        };
        let following = crate::follow::follow(vec![path], folder, look, tell, cx);
        cx.global_mut::<Current>().following = Some(following);
    } else {
        current.take(read(Err(io::ErrorKind::NotFound.into())));
    }
    cx.refresh_windows();
}

/// Says which themes the plugins of `window` have now: none when it closes.
pub fn offer(window: EntityId, themes: &[pleat_plugins::Theme], cx: &mut App) {
    let themes = themes.iter().map(|theme| (theme.id.clone(), theme.into()));
    let themes = themes.collect();
    // Without the global in a test of a window.
    if cx.has_global::<Current>() && cx.global_mut::<Current>().offer(window, themes) {
        cx.refresh_windows();
    }
}

/// What every window shows about the theme.
pub fn notice(cx: &App) -> Option<String> {
    cx.try_global::<Current>()?.notice.clone()
}

/// The color of the token `name`, if the theme has one.
pub fn named(name: &str, cx: &App) -> Option<Rgba> {
    cx.try_global::<Current>()?.theme.get(name).map(rgba)
}

/// The color of `token`.
pub fn color(token: Token, cx: &App) -> Rgba {
    let current = cx.try_global::<Current>();
    rgba(current.map_or_else(
        || Theme::default().color(token),
        |current| current.theme.color(token),
    ))
}

fn rgba(color: Color) -> Rgba {
    let Color {
        red,
        green,
        blue,
        alpha,
    } = color;
    gpui::rgba(u32::from_be_bytes([red, green, blue, alpha]))
}

#[cfg(test)]
mod tests {
    use std::io;

    use gpui::EntityId;
    use pleat_config::Theme;

    use super::{Current, read};

    #[test]
    fn the_theme_of_a_plugin_holds_without_a_file_and_while_the_plugin_runs() {
        let (one, other) = (EntityId::from(1), EntityId::from(2));
        let light = Theme::named("pleat-light").unwrap_or_default();
        let offer = || vec![("example.dusk".to_owned(), light.clone())];
        let missing = || read(Err(io::ErrorKind::NotFound.into()));
        let mut current = Current {
            name: "example.dusk".to_owned(),
            ..Current::default()
        };
        assert!(current.take(missing()));
        let notice = current.notice.clone().unwrap_or_default();
        assert!(notice.contains("no plugin that runs has"), "{notice}");
        assert_eq!(current.theme, Theme::default());

        assert!(current.offer(one, offer()) && !current.offer(one, offer()));
        assert_eq!((&current.theme, &current.notice), (&light, &None));
        // It stays while one window has the plugin.
        current.offer(other, offer());
        current.offer(one, Vec::new());
        assert_eq!(current.theme, light);
        current.offer(other, Vec::new());
        assert_eq!(current.theme, Theme::default());
        assert!(current.notice.is_some());

        // The file of the user wins, also when it comes later.
        current.offer(one, offer());
        assert!(current.take(read(Ok(b"appearance = \"dark\"".to_vec()))));
        assert_eq!(current.theme, Theme::default());
        assert!(!current.offer(other, offer()));
        assert!(current.take(missing()));
        assert_eq!((&current.theme, &current.notice), (&light, &None));

        // A broken file keeps the colors, which are still those of the plugin.
        assert!(current.take(read(Ok(b"a = 1".to_vec()))));
        assert_eq!(current.theme, light);
        current.offer(one, Vec::new());
        current.offer(other, Vec::new());
        assert!(current.take(missing()));
        assert_eq!(current.theme, Theme::default());
    }

    #[test]
    fn a_wrong_file_keeps_the_colors_and_a_good_one_ends_the_notice() {
        let light = || read(Ok(b"appearance = \"light\"".to_vec()));
        let mut current = Current {
            name: "dusk".to_owned(),
            ..Current::default()
        };
        assert!(current.take(light()) && !current.take(light()));
        let colors = Theme::named("pleat-light").unwrap_or_default();
        assert_eq!((&current.theme, &current.notice), (&colors, &None));
        for (bytes, reason) in [
            (Ok(b"a = 1".to_vec()), "line 1: there is no `appearance`"),
            (Err(io::Error::other("denied")), "cannot read it: denied"),
        ] {
            assert!(current.take(read(bytes)));
            assert_eq!(current.theme, colors);
            let notice = current.notice.clone().unwrap_or_default();
            let start = format!("Warning: themes/dusk.toml, {reason}");
            assert!(notice.starts_with(&start), "{notice}");
            assert!(notice.ends_with("; the colors before it hold"), "{notice}");
        }
        assert!(current.take(light()) && current.notice.is_none());
        // A key that Pleat does not know changes nothing else.
        assert!(current.take(read(Ok(b"appearance = \"dark\"\nb = 1".to_vec()))));
        assert_eq!(current.theme, Theme::default());
        assert_eq!(
            current.notice.as_deref(),
            Some("Warning: themes/dusk.toml, line 2: unknown key `b`")
        );
    }
}

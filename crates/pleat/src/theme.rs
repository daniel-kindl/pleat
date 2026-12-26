//! The colors of all windows (plan increment 12e, spec R-004 and R-031): the
//! theme that `ui.theme` names, which is one of Pleat or a file.

use std::io;

use gpui::{App, Global, Rgba, Task};
use pleat_config::{Theme, ThemeReading, Token, read_theme};
use pleat_plugins::Color;

use crate::config::{Config, Held, more, read_file};

/// The folder of the theme files, next to `pleat.toml`.
const FOLDER: &str = "config/themes";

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
        Err(error) => Err(vec![format!("cannot read it: {error}")]),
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
        let (problems, consequence) = match read.result {
            Ok(ThemeReading { theme, warnings }) => {
                self.theme = theme;
                (warnings.iter().map(ToString::to_string).collect(), "")
            }
            Err(problems) => (problems, "; the colors before it hold"),
        };
        let file = format!("{FOLDER}/{}.toml", self.name);
        for problem in &problems {
            eprintln!("pleat: {file}, {problem}");
        }
        self.notice = problems.first().map(|first| {
            let more = more(problems.len());
            format!("Warning: {file}, {first}{more}{consequence}")
        });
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
    }
    cx.refresh_windows();
}

/// What every window shows about the theme.
pub fn notice(cx: &App) -> Option<String> {
    cx.try_global::<Current>()?.notice.clone()
}

/// The color of the token `name`, if the theme has one.
pub fn named(name: &str, cx: &App) -> Option<Color> {
    cx.try_global::<Current>()?.theme.get(name)
}

/// The color of `token`.
pub fn color(token: Token, cx: &App) -> Rgba {
    let current = cx.try_global::<Current>();
    let color = current.map_or_else(
        || Theme::default().color(token),
        |current| current.theme.color(token),
    );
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

    use pleat_config::Theme;

    use super::{Current, read};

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
            (Err(io::ErrorKind::NotFound.into()), "cannot read it: "),
        ] {
            assert!(current.take(read(bytes)));
            assert_eq!(current.theme, colors);
            let notice = current.notice.clone().unwrap_or_default();
            let start = format!("Warning: config/themes/dusk.toml, {reason}");
            assert!(notice.starts_with(&start), "{notice}");
            assert!(notice.ends_with("; the colors before it hold"), "{notice}");
        }
        assert!(current.take(light()) && current.notice.is_none());
        // A key that Pleat does not know changes nothing else.
        assert!(current.take(read(Ok(b"appearance = \"dark\"\nb = 1".to_vec()))));
        assert_eq!(current.theme, Theme::default());
        assert_eq!(
            current.notice.as_deref(),
            Some("Warning: config/themes/dusk.toml, line 2: unknown key `b`")
        );
    }
}

//! The colors of a window (R-004, R-031; plan increment 12e): the two themes of
//! Pleat, and the ones that a user writes. `DESIGN.md` has the reasons.

use std::collections::BTreeMap;

use pleat_plugins::{Appearance, Color, is_identifier};
use toml::Spanned;
use toml::de::{DeString, DeValue};

use crate::{Problem, Reader, not, parse, quoted, unknown};

/// The name of the theme of a fresh start.
pub(crate) const DARK: &str = "pleat-dark";
const LIGHT: &str = "pleat-light";

/// What a color of Pleat is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Token {
    /// Behind the text of a document.
    Background,
    /// Behind all that is around it, such as the status line.
    Surface,
    /// Behind selected text, and behind the selected line of a list.
    Selection,
    /// Between two parts of the window.
    Line,
    /// Text.
    Text,
    /// Text that says less, such as a shortcut.
    Muted,
    /// The caret, and what has the focus or is active.
    Accent,
    /// Text on the accent color.
    OnAccent,
    /// What the user has to look at.
    Warning,
    /// The name of a type in source code.
    SyntaxType,
    /// A string in source code.
    SyntaxString,
}

/// The name of each token, and its color in the dark and in the light theme.
const TOKENS: [(Token, &str, u32, u32); 11] = [
    (Token::Background, "background", 0x0015_171a, 0x00ff_ffff),
    (Token::Surface, "surface", 0x001d_2024, 0x00f3_f4f5),
    (Token::Selection, "selection", 0x0033_383f, 0x00e2_e5e8),
    (Token::Line, "line", 0x0036_3b42, 0x00cf_d3d8),
    (Token::Text, "text", 0x00d9_dce1, 0x001f_2328),
    (Token::Muted, "muted", 0x009b_a1ab, 0x0059_606a),
    (Token::Accent, "accent", 0x00e0_a458, 0x008a_5200),
    (Token::OnAccent, "on-accent", 0x0015_171a, 0x00ff_ffff),
    (Token::Warning, "warning", 0x00e0_a458, 0x008a_5200),
    (Token::SyntaxType, "syntax-type", 0x008f_b8de, 0x001c_5a91),
    (
        Token::SyntaxString,
        "syntax-string",
        0x00a3_c08a,
        0x003f_6620,
    ),
];

const fn opaque(rgb: u32) -> Color {
    let [_, red, green, blue] = rgb.to_be_bytes();
    Color {
        red,
        green,
        blue,
        alpha: u8::MAX,
    }
}

/// The colors of the tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    own: BTreeMap<Token, Color>,
    /// Those of tokens that Pleat does not know: they can belong to a plugin.
    others: BTreeMap<String, Color>,
}

impl Default for Theme {
    /// `pleat-dark`.
    fn default() -> Self {
        Self::of(Appearance::Dark)
    }
}

impl Theme {
    /// Pleat's own theme of this kind.
    #[must_use]
    pub fn of(appearance: Appearance) -> Self {
        let own = TOKENS.iter().map(|(token, _, dark, light)| {
            let color = match appearance {
                Appearance::Dark => dark,
                Appearance::Light => light,
            };
            (*token, opaque(*color))
        });
        Self {
            own: own.collect(),
            others: BTreeMap::new(),
        }
    }

    /// Pleat's own theme with this name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            DARK => Some(Self::of(Appearance::Dark)),
            LIGHT => Some(Self::of(Appearance::Light)),
            _ => None,
        }
    }

    /// The color of `token`.
    #[must_use]
    pub fn color(&self, token: Token) -> Color {
        // Each theme starts with all of them.
        self.own.get(&token).copied().unwrap_or(opaque(0))
    }

    /// The color of the token `name`, if the theme has one.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Color> {
        let own = TOKENS.iter().find(|(_, own, ..)| *own == name);
        own.map_or_else(
            || self.others.get(name).copied(),
            |(token, ..)| Some(self.color(*token)),
        )
    }

    /// Gives the token `name` this color.
    pub fn set(&mut self, name: &str, color: Color) {
        if let Some((token, ..)) = TOKENS.iter().find(|(_, own, ..)| *own == name) {
            self.own.insert(*token, color);
        } else {
            self.others.insert(name.to_owned(), color);
        }
    }
}

impl From<&pleat_plugins::Theme> for Theme {
    fn from(theme: &pleat_plugins::Theme) -> Self {
        let mut colors = Self::of(theme.appearance);
        for (name, color) in &theme.tokens {
            colors.set(name, *color);
        }
        colors
    }
}

/// What [`read_theme`] found in a text without errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeReading {
    /// A token that is not there has the color of Pleat's own theme.
    pub theme: Theme,
    /// The keys that Pleat does not know.
    pub warnings: Vec<Problem>,
}

/// Reads the bytes of a theme file.
///
/// # Errors
///
/// Everything that is wrong, in the order of the text; the first error only
/// if it is no TOML.
pub fn read_theme(bytes: &[u8]) -> Result<ThemeReading, Vec<Problem>> {
    let table = parse(bytes).map_err(|problem| vec![problem])?;
    let mut reader = Reader {
        bytes,
        warnings: Vec::new(),
        errors: Vec::new(),
    };
    let mut appearance = None;
    let mut colors = Vec::new();
    for (key, value) in table.get_ref() {
        match key.get_ref().as_ref() {
            "appearance" => {
                let named = value.get_ref().as_str().and_then(Appearance::named);
                if named.is_none() {
                    let expected = "`\"dark\"` or `\"light\"`";
                    let problem = reader.problem(value, not("appearance", expected));
                    reader.errors.push(problem);
                }
                appearance = Some(named.unwrap_or(Appearance::Dark));
            }
            "tokens" => {
                let tokens = reader.inner("tokens", value).into_iter().flatten();
                for token in tokens {
                    colors.extend(color(&mut reader, token));
                }
            }
            name => {
                let problem = reader.problem(key, unknown(&quoted(name)));
                reader.warnings.push(problem);
            }
        }
    }
    let Some(appearance) = appearance else {
        // Of the whole file.
        let reason = "there is no `appearance`, `\"dark\"` or `\"light\"`".to_owned();
        reader.errors.push(Problem { line: 1, reason });
        reader.errors.sort_by_key(|error| error.line);
        return Err(reader.errors);
    };
    if !reader.errors.is_empty() {
        reader.errors.sort_by_key(|error| error.line);
        return Err(reader.errors);
    }
    let mut theme = Theme::of(appearance);
    for (name, color) in colors {
        theme.set(&name, color);
    }
    reader.warnings.sort_by_key(|warning| warning.line);
    Ok(ThemeReading {
        theme,
        warnings: reader.warnings,
    })
}

/// A token and its color, unless one of them is wrong.
fn color(
    reader: &mut Reader<'_>,
    (key, value): (&Spanned<DeString<'_>>, &Spanned<DeValue<'_>>),
) -> Option<(String, Color)> {
    let name = format!("tokens.{}", quoted(key.get_ref()));
    if !is_identifier(key.get_ref()) {
        let expected = "a token: small letters and digits, with `.`, `_` or `-` between them";
        let problem = reader.problem(key, not(&name, expected));
        reader.errors.push(problem);
    }
    let color = value.get_ref().as_str().and_then(Color::parse);
    if color.is_none() {
        let expected = "a color such as `\"#e0a458\"` or, half transparent, `\"#e0a45880\"`";
        let problem = reader.problem(value, not(&name, expected));
        reader.errors.push(problem);
    }
    Some((key.get_ref().to_string(), color?))
}

#[cfg(test)]
mod tests {
    use pleat_plugins::{Appearance, Color};

    use super::{TOKENS, Theme, Token, read_theme};

    const KINDS: [(Appearance, &str); 2] =
        [(Appearance::Dark, "dark"), (Appearance::Light, "light")];

    /// The relative luminance of WCAG 2.1.
    fn luminance(color: Color) -> f64 {
        let part = |value: u8| {
            let value = f64::from(value) / 255.;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(color.red) + 0.7152 * part(color.green) + 0.0722 * part(color.blue)
    }

    fn contrast(one: Color, other: Color) -> f64 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    /// AC-004.
    #[test]
    fn each_text_can_be_read_on_each_ground_it_is_drawn_on() {
        assert!((contrast(super::opaque(0), super::opaque(0x00ff_ffff)) - 21.).abs() < 1e-9);
        for (appearance, kind) in KINDS {
            let theme = Theme::of(appearance);
            let grounds = [Token::Background, Token::Surface, Token::Selection];
            let mut pairs = vec![(Token::OnAccent, Token::Accent)];
            for ground in grounds {
                pairs.extend([(Token::Text, ground), (Token::Muted, ground)]);
                pairs.extend([(Token::SyntaxType, ground), (Token::SyntaxString, ground)]);
            }
            for ground in [Token::Background, Token::Surface] {
                pairs.extend([(Token::Accent, ground), (Token::Warning, ground)]);
            }
            for (text, ground) in pairs {
                let contrast = contrast(theme.color(text), theme.color(ground));
                assert!(
                    contrast >= 4.5,
                    "{kind}: {text:?} on {ground:?}: {contrast:.2}"
                );
            }
        }
    }

    #[test]
    fn the_colors_are_those_of_the_design() {
        let design = include_str!("../../../DESIGN.md");
        let colors = design.split("\ntype:").next().unwrap_or_default();
        let (dark, light) = colors.split_once("\n  light:\n").unwrap_or_default();
        let dark = dark.split_once("\n  dark:\n").unwrap_or_default().1;
        for (text, light) in [(dark, false), (light, true)] {
            let row = |(_, name, dark, bright): &(Token, &str, u32, u32)| {
                let color = if light { bright } else { dark };
                format!("    {name}: \"#{color:06x}\"")
            };
            let expected: Vec<_> = TOKENS.iter().map(row).collect();
            assert_eq!(text.lines().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_theme_has_the_colors_of_its_file_and_the_others_of_pleat() {
        let text = b"appearance = \"light\"\nname = 1\n[tokens]\naccent = \"#010203\"\n\"a.b\" = \"#01020304\"\n";
        let reading = read_theme(text).unwrap_or_else(|e| panic!("{e:?}"));
        let mut expected = Theme::of(Appearance::Light);
        let color = |alpha| Color {
            red: 1,
            green: 2,
            blue: 3,
            alpha,
        };
        expected.set("accent", color(255));
        expected.set("a.b", color(4));
        assert_eq!(reading.theme, expected);
        assert_eq!(expected.color(Token::Accent), color(255));
        assert_eq!(expected.get("accent"), Some(color(255)));
        assert_eq!(
            (expected.get("a.b"), expected.get("b")),
            (Some(color(4)), None)
        );
        let warnings: Vec<_> = reading.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(warnings, ["line 2: unknown key `name`"]);
    }

    #[test]
    fn the_theme_of_a_plugin_has_the_other_colors_of_pleat() {
        let color = super::opaque(0x0001_0203);
        let tokens = [("text", color), ("a.b", color)];
        let theme = Theme::from(&pleat_plugins::Theme {
            id: "a.dusk".to_owned(),
            title: "Dusk".to_owned(),
            appearance: Appearance::Light,
            tokens: tokens.map(|(name, color)| (name.to_owned(), color)).into(),
        });
        let mut expected = Theme::of(Appearance::Light);
        expected.set("text", color);
        expected.set("a.b", color);
        assert_eq!(theme, expected);
    }

    #[test]
    fn a_wrong_theme_gives_each_line() {
        for (text, expected) in [
            ("", vec!["line 1: there is no `appearance`"]),
            (
                "appearance = 1",
                vec!["line 1: `appearance` is not `\"dark\"`"],
            ),
            (
                "appearance = \"dark\"\n[tokens]\ntext = \"red\"\nText = \"#000000\"\nline = 1",
                vec![
                    "line 3: `tokens.text` is not a color",
                    "line 4: `tokens.Text` is not a token",
                    "line 5: `tokens.line` is not a color",
                ],
            ),
            (
                "appearance = \"dark\"\ntokens = 1",
                vec!["line 2: `tokens` is not a table"],
            ),
            ("appearance", vec!["line 1: "]),
        ] {
            let errors = read_theme(text.as_bytes()).err().unwrap_or_default();
            let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
            assert_eq!(errors.len(), expected.len(), "{text:?}: {errors:?}");
            for (error, expected) in errors.iter().zip(expected) {
                assert!(error.starts_with(expected), "{error}");
            }
        }
    }
}

//! Themes that plugins bring (R-016; `docs/abi/v1.md`, section 11.3).

use crate::{Plugin, PluginHost};

/// A theme that a plugin registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Its identifier.
    pub id: String,
    /// What the user sees.
    pub title: String,
    /// Whether it is light or dark. Pleat's own theme of the same kind has the
    /// tokens that this one does not.
    pub appearance: Appearance,
    /// The names of its tokens, each once, with their colors. Pleat may not
    /// know one: it can belong to a plugin that is not installed.
    pub tokens: Vec<(String, Color)>,
}

impl Theme {
    /// The color of `token`; none if only Pleat's own theme can have it.
    #[must_use]
    pub fn color(&self, token: &str) -> Option<Color> {
        let mut tokens = self.tokens.iter();
        let (_, color) = tokens.find(|(name, _)| name == token)?;
        Some(*color)
    }

    /// The bytes of its texts and of the list, whose names may be short.
    pub(crate) fn size(&self) -> usize {
        let tokens = self.tokens.iter();
        let tokens = tokens.map(|(name, _)| size_of::<(String, Color)>() + name.len());
        self.id.len() + self.title.len() + tokens.sum::<usize>()
    }
}

/// What a [`Theme`] is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    /// Dark text on a light ground.
    Light,
    /// Light text on a dark ground.
    Dark,
}

impl Appearance {
    /// The one that a plugin or a theme file names so.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

/// A color in sRGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub red: u8,
    /// Green.
    pub green: u8,
    /// Blue.
    pub blue: u8,
    /// How opaque it is: 255 hides what is behind it.
    pub alpha: u8,
}

impl Color {
    /// The color that `text` is, as `#rrggbb` or `#rrggbbaa`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        // `from_str_radix` would take a sign.
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let number = u32::from_str_radix(digits, 16).ok()?;
        let number = match digits.len() {
            6 => number << 8 | 0xff,
            8 => number,
            _ => return None,
        };
        let [red, green, blue, alpha] = number.to_be_bytes();
        Some(Self {
            red,
            green,
            blue,
            alpha,
        })
    }
}

impl PluginHost {
    /// The registered themes. Only a plugin that has started has any, and no
    /// trigger is for a theme.
    #[must_use]
    pub fn themes(&self) -> Vec<&Theme> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.themes).collect()
    }
}

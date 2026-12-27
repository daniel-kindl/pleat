//! How the texts of a tree look (docs/abi/v1.md, section 7.8).

use std::sync::OnceLock;

use gpui::{
    App, FontStyle, FontWeight, Pixels, Rgba, SharedString, StrikethroughStyle, TextRun,
    UnderlineStyle, Window, px,
};
use pleat_plugins::{Node, NodeKind, TextStyle};

/// Fonts whose characters are equally wide, the first of which that is there is
/// taken: GPUI has no name for the one of the system.
const MONOSPACED: [&str; 10] = [
    "Cascadia Mono",
    "Consolas",
    "Adwaita Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Ubuntu Mono",
    "Hack",
    "Menlo",
    "Courier New",
];

/// The fonts that GPUI tries on Linux for the one of the system, in its order.
/// It forgets that a text is bold or slanted when the first of them is not
/// there, so such a text names the one that is.
const OF_SYSTEM: [&str; 10] = [
    "IBM Plex Sans",
    "Lilex",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
];

/// The sizes of the headings of level 1 to 6, as parts of the size of a text.
const HEADINGS: [f32; 6] = [1.8, 1.5, 1.25, 1.1, 1., 0.9];

/// How a text without any style looks where the tree is.
pub struct Look {
    text: gpui::TextStyle,
    size: Pixels,
    fonts: Fonts,
}

/// The names of the fonts that are there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Fonts {
    monospaced: Option<SharedString>,
    /// None if GPUI knows the one of the system by itself.
    of_system: Option<SharedString>,
}

impl Fonts {
    fn among(known: &[String]) -> Self {
        let first = |names: [&'static str; 10]| {
            let mut names = names.into_iter();
            let name = names.find(|name| known.iter().any(|known| known == name));
            name.map(SharedString::new_static)
        };
        Self {
            monospaced: first(MONOSPACED),
            of_system: first(OF_SYSTEM).filter(|_| cfg!(target_os = "linux")),
        }
    }
}

impl Look {
    pub fn new(window: &Window, size: Pixels, cx: &App) -> Self {
        static FONTS: OnceLock<Fonts> = OnceLock::new();
        let fonts = FONTS.get_or_init(|| Fonts::among(&cx.text_system().all_font_names()));
        Self {
            text: window.text_style(),
            size,
            fonts: fonts.clone(),
        }
    }

    /// The size of the text of `node`, if it is one of a heading.
    pub fn heading(&self, node: &Node) -> Option<Pixels> {
        let level = style(node).level()?;
        let part = HEADINGS.get(usize::from(level) - 1)?;
        Some(px(f32::from(self.size) * part))
    }

    /// How the text of `node` looks, in this color or else in the one of the
    /// tree.
    pub fn run(&self, node: &Node, color: Option<Rgba>) -> TextRun {
        let style = style(node);
        let mut run = self.text.to_run(node.text.len());
        if let Some(color) = color {
            run.color = color.into();
        }
        if style.has(TextStyle::BOLD) {
            run.font.weight = FontWeight::BOLD;
        }
        if style.has(TextStyle::ITALIC) {
            run.font.style = FontStyle::Italic;
        }
        let family = if style.has(TextStyle::MONOSPACED) {
            &self.fonts.monospaced
        } else {
            &self.fonts.of_system
        };
        if let Some(family) = family {
            run.font.family = family.clone();
        }
        if style.has(TextStyle::STRUCK) {
            run.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            });
        }
        if style.has(TextStyle::UNDERLINED) {
            run.underline = Some(UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            });
        }
        run
    }
}

const fn style(node: &Node) -> TextStyle {
    match node.kind {
        NodeKind::Text(style) => style,
        _ => TextStyle::PLAIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(style: TextStyle) -> Node {
        Node {
            kind: NodeKind::Text(style),
            parent: None,
            style: 0,
            text: "\u{e9}a".to_owned(),
        }
    }

    #[test]
    fn each_flag_of_a_text_changes_how_it_looks() {
        let look = Look {
            text: gpui::TextStyle::default(),
            size: px(10.),
            fonts: Fonts {
                monospaced: Some("Mono".into()),
                of_system: None,
            },
        };
        let plain = look.run(&text(TextStyle::PLAIN), None);
        assert_eq!(plain, look.text.to_run(3));
        let bold = look.run(&text(TextStyle::BOLD), None);
        assert_eq!(bold.font.weight, FontWeight::BOLD);
        let italic = look.run(&text(TextStyle::ITALIC), None);
        assert_eq!(italic.font.style, FontStyle::Italic);
        let struck = look.run(&text(TextStyle::STRUCK), None);
        assert!(struck.strikethrough.is_some() && struck.underline.is_none());
        let underlined = look.run(&text(TextStyle::UNDERLINED), None);
        assert!(underlined.underline.is_some() && underlined.strikethrough.is_none());
        let monospaced = look.run(&text(TextStyle::MONOSPACED), None);
        assert_eq!(monospaced.font.family, "Mono");
        let red = gpui::rgb(0x00ff_0000);
        let colored = look.run(&text(TextStyle::PLAIN), Some(red));
        assert_eq!(colored.color, red.into());
    }

    /// GPUI forgets that a text is bold without it.
    #[test]
    fn a_text_names_the_font_of_the_system_on_linux() {
        let known = ["Arial", "Noto Sans", "Hack"].map(str::to_owned);
        let fonts = Fonts::among(&known);
        let of_system = cfg!(target_os = "linux").then(|| "Noto Sans".into());
        assert_eq!(fonts.of_system, of_system);
        assert_eq!(fonts.monospaced, Some("Hack".into()));
        let look = Look {
            text: gpui::TextStyle::default(),
            size: px(10.),
            fonts,
        };
        let bold = look.run(&text(TextStyle::BOLD), None);
        let expected = of_system.unwrap_or(look.text.font_family.clone());
        assert_eq!(bold.font.family, expected);
    }

    #[test]
    fn only_a_heading_has_another_size() {
        let look = Look {
            text: gpui::TextStyle::default(),
            size: px(10.),
            fonts: Fonts::default(),
        };
        assert_eq!(look.heading(&text(TextStyle::BOLD)), None);
        let sizes = [1, 2, 3, 4, 5, 6].map(|level| look.heading(&text(TextStyle::heading(level))));
        assert!(sizes.is_sorted_by(|a, b| a > b), "{sizes:?}");
    }
}

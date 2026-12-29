//! The bundled plugin that shows a Markdown document in the preview and in the
//! split view (spec R-033, plan increment 13b2).
//!
//! It reads the text again for each view and keeps nothing. Raw HTML is text
//! like any other, nothing is loaded from the network, and only images beside
//! the document are shown.

use pleat_plugin_sdk::{
    Error, FileType, Host, Mode, Node, Plugin, Range, Render, Renderer, Status, plugin,
};

mod links;
mod tree;

plugin!(Markdown, include_str!("../plugin.json"));

/// How much of a document the plugin reads. The window draws at most 64 KiB of
/// text, and a call has only some fuel.
const MOST_SOURCE: usize = 64 * 1024;

/// The bytes of a line that is shown also if its end is not read.
const LONG_LINE: usize = 4 * 1024;

struct Markdown;

impl Plugin for Markdown {
    fn activate(host: &Host) -> Result<Self, Error> {
        let file_type = FileType {
            title: "Markdown",
            language: "markdown",
            extensions: &["md", "markdown"],
            names: &[],
        };
        host.register_file_type("pleat.markdown.file", &file_type)?;
        let renderer = Renderer {
            title: "Markdown",
            languages: &["markdown"],
            modes: &[Mode::Preview, Mode::Split],
            styles: &tree::STYLES,
            parts: false,
        };
        host.register_renderer("pleat.markdown.view", &renderer)?;
        Ok(Self)
    }

    fn render(&mut self, host: &Host, render: &Render) -> Result<Node, Error> {
        let Some((document, revision)) = render.document else {
            return Ok(Node::text(""));
        };
        let range = Range {
            document,
            revision,
            start: 0,
            end: MOST_SOURCE as u64,
        };
        let text = host.read_text(range)?;
        let is_whole = text.end() == text.length;
        let source = if is_whole {
            &text.text
        } else {
            beginning(&text.text)
        };
        let cancelled = || Error::new(Status::Cancelled, String::new());
        tree::draw(source, is_whole, || host.is_cancelled()).ok_or_else(cancelled)
    }
}

/// `text` without its last line, which is only a part of one and could mean
/// something else. A part that is this long still says what the line is.
fn beginning(text: &str) -> &str {
    match text.rfind('\n') {
        Some(end) if text.len() - end < LONG_LINE => &text[..=end],
        _ => text,
    }
}

#[cfg(test)]
mod tests;

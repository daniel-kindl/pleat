//! The bundled plugin that shows a Markdown document in the preview and in the
//! split view (spec R-033, plan increment 13b2).
//!
//! It reads the text again for each view and keeps nothing. Raw HTML is text
//! like any other, nothing is loaded from the network, and only images beside
//! the document are shown.

use pleat_plugin_sdk::{
    Error, FileType, Host, Mode, Node, Outline, Part, Plugin, Range, Render, Renderer, Status,
    plugin,
};

use outline::{Chunk, Wish};
use state::State;

mod links;
mod names;
mod outline;
mod scan;
mod state;
mod tree;

plugin!(Markdown, include_str!("../plugin.json"));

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
            parts: true,
        };
        host.register_renderer("pleat.markdown.view", &renderer)?;
        Ok(Self)
    }

    fn outline(&mut self, host: &Host, outline: &Outline) -> Result<Vec<Part>, Error> {
        let read = |start: usize, most: usize| {
            if host.is_cancelled() {
                return Err(cancelled());
            }
            let start = start as u64;
            let text = host.read_text(Range {
                document: outline.document,
                revision: outline.revision,
                start,
                end: start.saturating_add(most as u64),
            })?;
            Ok(Chunk {
                length: size(text.length)?,
                text: text.text,
            })
        };
        let wish = Wish {
            bytes: size(outline.bytes)?,
            lines: size(outline.lines)?,
            ends: &outline.ends,
        };
        let state = known(outline.start.state.as_deref())?;
        outline::find(read, size(outline.start.offset)?, state, &wish)
    }

    fn render(&mut self, host: &Host, render: &Render) -> Result<Node, Error> {
        let view = render.view.as_ref();
        let part = view.and_then(|view| view.part.as_ref());
        let (Some((document, revision)), Some(part)) = (render.document, part) else {
            return Ok(Node::text(""));
        };
        let text = host.read_text(Range {
            document,
            revision,
            start: part.start,
            end: part.start.saturating_add(part.length),
        })?;
        let state = known(part.state.as_deref())?;
        let addresses = part.names.iter().cloned().collect();
        tree::draw(&text.text, &state, &addresses, || host.is_cancelled()).ok_or_else(cancelled)
    }
}

fn cancelled() -> Error {
    Error::new(Status::Cancelled, String::new())
}

fn size(number: u64) -> Result<usize, Error> {
    usize::try_from(number).map_err(|_| Error::new(Status::InvalidArgument, String::new()))
}

fn known(state: Option<&str>) -> Result<State, Error> {
    State::read(state).ok_or_else(|| Error::new(Status::InvalidArgument, String::new()))
}

#[cfg(test)]
mod tests;

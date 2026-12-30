//! Views that a renderer draws in parts (`docs/abi/v1.md`, section 11.15): the
//! renderer says where the parts of a document are, and draws one at a time.

mod index;

use pleat_kernel::Buffer;
use pleat_plugin_api::{MAX_PARTS, MAX_RENDER_NAMES};

use crate::call::{Document, Transaction};
use crate::jobs::{AskedTree, Asks, JobCall, RenderTarget};
use crate::surfaces::Rendering;
pub use index::{KnownPart, PartIndex, Parts, sum_of_names};

use crate::{PluginError, PluginHost, RenderReason, Tree, ViewId, json};

/// A place between two parts of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartPlace {
    /// Its first byte.
    pub offset: usize,
    /// What goes on there, in words of the plugin; nothing at the beginning.
    pub state: Option<String>,
}

/// Where the parts of a document are, as a question to its renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    /// Where the first part begins.
    pub start: PartPlace,
    /// How many bytes a part should have at most.
    pub bytes: usize,
    /// How many lines.
    pub lines: usize,
    /// Where parts begin that are right already, in their order.
    pub ends: Vec<PartPlace>,
}

/// A part of a document, as its renderer gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// How many bytes it has.
    pub length: usize,
    /// How many bytes from its beginning say what it is. It can be more than
    /// the text has: then its end does too.
    pub seen: usize,
    /// What goes on at its end.
    pub state: Option<String>,
    /// The names that it gives a value.
    pub defines: Vec<(String, String)>,
    /// The names that it looks up.
    pub uses: Vec<String>,
}

/// A part of a document to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartRender {
    /// Where it begins.
    pub start: PartPlace,
    /// How many bytes it has.
    pub length: usize,
    /// The names that it looks up and that have a value.
    pub names: Vec<(String, String)>,
}

/// What a renderer answered that draws a document in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartAnswer {
    /// The parts, from the beginning that it was asked for.
    Outline(Vec<Part>),
    /// What one part shows.
    Tree(Tree),
}

/// How a question to a renderer that draws in parts ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    /// The view that it was for.
    pub view: ViewId,
    /// The revision of the text that it saw.
    pub revision: u64,
    /// Nothing if it was cancelled or the text is another one now.
    pub result: Option<Result<PartAnswer, PluginError>>,
}

impl PluginHost {
    /// Asks the renderer of a view, on another thread, where the parts of the open
    /// document `buffer` are. [`finish_jobs`](Self::finish_jobs) takes the answer,
    /// and [`take_answered`](Self::take_answered) gives it.
    ///
    /// # Errors
    ///
    /// [`PluginError::Busy`] if something of the plugin runs, or another
    /// [`PluginError`].
    pub fn start_outline(
        &mut self,
        id: ViewId,
        outline: &Outline,
        buffer: &Buffer,
    ) -> Result<JobCall, PluginError> {
        let (index, handles, is_new) = self.begin_part(id)?;
        let (shown, surface) = handles;
        let limit = self.plugins[index].limits.message / 2;
        let ends = outline.ends.iter().take(MAX_PARTS).map(|end| {
            let state = state(end.state.as_deref());
            format!(r#"{{"offset":{},"state":{state}}}"#, end.offset)
        });
        let ends = fitting(ends, limit);
        let document = Document::new(shown, buffer);
        let view = &self.views[self.place(id)?];
        let Outline {
            start,
            bytes,
            lines,
            ..
        } = outline;
        let input = format!(
            r#"{{"surface":"{surface:016x}","document":"{shown:016x}","revision":{},"renderer":"{}","language":"{}","start":{},"state":{},"bytes":{bytes},"lines":{lines},"ends":[{}]}}"#,
            document.revision(),
            view.renderer,
            view.language,
            start.offset,
            state(start.state.as_deref()),
            ends.join(",")
        );
        // The plugin cannot stop at a place that it was not told.
        let mut outline = outline.clone();
        outline.ends.truncate(ends.len());
        let transaction = Transaction::on(document).outlining(outline);
        let asked = AskedTree {
            target: RenderTarget::View(id),
            revision: buffer.revision(),
            document_bound: true,
            asks: Asks::Outline,
            is_new,
            is_first: false,
        };
        self.hand_over_render(index, asked, input.into_bytes(), transaction)
    }

    /// Asks the renderer of a view for the tree of one part, in the same way. The
    /// view is `width` by `height` logical pixels. For the first tree that an
    /// instance of the plugin draws of a view, the reason is always
    /// [`RenderReason::Open`].
    ///
    /// # Errors
    ///
    /// As for [`start_outline`](Self::start_outline).
    pub fn start_part(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        (width, height): (u32, u32),
        part: &PartRender,
        buffer: &Buffer,
    ) -> Result<JobCall, PluginError> {
        let (index, (shown, surface), is_new) = self.begin_part(id)?;
        let names = part.names.iter();
        let names =
            names.map(|(name, value)| format!("{}:{}", json::string(name), json::string(value)));
        let limit = MAX_RENDER_NAMES.min(self.plugins[index].limits.message / 2);
        let names = fitting(names, limit).join(",");
        let document = Document::new(shown, buffer);
        let place = self.place(id)?;
        let view = &mut self.views[place];
        let is_first = !std::mem::replace(&mut view.has_opened, true);
        let reason = if is_first { RenderReason::Open } else { reason };
        let input = format!(
            r#"{{"surface":"{surface:016x}","reason":"{}","width":{width},"height":{height},"document":"{shown:016x}","revision":{},"renderer":"{}","mode":"{}","language":"{}","part":{{"start":{},"length":{},"state":{},"names":{{{names}}}}}}}"#,
            reason.name(),
            document.revision(),
            view.renderer,
            view.mode,
            view.language,
            part.start.offset,
            part.length,
            state(part.start.state.as_deref()),
        );
        let transaction = Transaction::on(document).rendering(Rendering {
            surface,
            document_bound: true,
            is_part: true,
        });
        let asked = AskedTree {
            target: RenderTarget::View(id),
            revision: buffer.revision(),
            document_bound: true,
            asks: Asks::Part,
            is_new,
            is_first,
        };
        self.hand_over_render(index, asked, input.into_bytes(), transaction)
    }

    /// The plugin of a view, the handles that it has of the document and of the
    /// view, and whether the last one is new, if the plugin is free.
    fn begin_part(&mut self, id: ViewId) -> Result<(usize, (u64, u64), bool), PluginError> {
        self.settle();
        let plugin = self.views[self.place(id)?].plugin;
        // First: a view whose plugin is busy has no handle yet.
        if self.jobs.is_running(plugin) {
            return Err(PluginError::Busy);
        }
        let (index, shown, surface, is_new) = self.view_handles(id)?;
        Ok((index, (shown, surface), is_new))
    }
}

/// The first of `items` that have at most `limit` bytes together, with a comma
/// after each.
fn fitting(items: impl Iterator<Item = String>, limit: usize) -> Vec<String> {
    let mut size = 0;
    let fits = |item: &String| {
        size += item.len() + 1;
        size <= limit
    };
    items.take_while(fits).collect()
}

/// A state as JSON.
fn state(state: Option<&str>) -> String {
    state.map_or_else(|| "null".to_owned(), json::string)
}

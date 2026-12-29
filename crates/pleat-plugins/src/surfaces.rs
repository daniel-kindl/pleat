//! Panels and surfaces: what plugins show, described as trees that the host
//! draws (R-016, R-017; `docs/abi/v1.md`, sections 7.8 and 11.8).

use std::collections::BTreeMap;
use std::path::Path;

use pleat_kernel::Buffer;
use pleat_plugin_api::{NodeKind, invoke};

use crate::call::{Document, Transaction};
use crate::jobs::{AskedTree, Asks, RenderTarget};
use crate::{Active, JobCall, Plugin, PluginError, PluginHost, View, json};

/// How many times its message limit the trees of one plugin may take in
/// memory: each surface keeps one, and a plugin can have many surfaces.
pub const TREE_ROOM: usize = 16;

/// A panel or a surface that a plugin registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    /// Its identifier.
    pub id: String,
    /// What the user sees as its name.
    pub title: String,
    /// Whether it is a panel of the host's window or a custom surface.
    pub kind: SurfaceKind,
    /// The theme tokens of its styles; a node has the index of one.
    pub styles: Vec<String>,
    /// Whether it shows the open document, so each of its revisions needs a
    /// new tree.
    pub document_bound: bool,
    /// Where a panel stands.
    pub side: Side,
    /// The shortcut that a panel proposes for the command that opens it, as
    /// for a command.
    pub shortcut: Option<String>,
    /// What it shows; none before the first tree.
    pub tree: Option<Tree>,
    /// The handle that its plugin has.
    pub(crate) handle: u64,
}

impl Surface {
    /// Another number for each registration, so also after its plugin started
    /// anew.
    #[must_use]
    pub const fn registration(&self) -> u64 {
        self.handle
    }

    /// The bytes of its texts and of the list, whose texts may be short.
    pub(crate) fn size(&self) -> usize {
        let styles = self.styles.iter();
        let styles = styles.map(|style| size_of::<String>() + style.len());
        let texts = self.id.len() + self.title.len();
        let shortcut = self.shortcut.as_ref().map_or(0, String::len);
        size_of::<Self>() + texts + shortcut + styles.sum::<usize>()
    }
}

/// The two kinds of [`Surface`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    /// A panel of the host's window.
    Panel,
    /// A custom surface.
    Surface,
}

/// The side of the window's text where a panel stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Below the document list.
    Left,
    /// Beside the text.
    #[default]
    Right,
}

/// What a surface shows: checked nodes, the root first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    /// The revision of the buffer that it was built from, if it was. When the
    /// buffer has another one, the tree is old (R-036).
    pub revision: Option<u64>,
    /// The nodes, each after its parent.
    pub nodes: Vec<Node>,
}

/// One node of a [`Tree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: NodeKind,
    /// The index of its parent; none for the root.
    pub parent: Option<usize>,
    /// The index of its style in [`Surface::styles`].
    pub style: usize,
    /// The text of a text node or an input line, or the path of an image.
    pub text: String,
}

/// What the user did in a panel, with the action number of the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    /// Pressed a button.
    Press(u16),
    /// Pressed Enter in an input line.
    Submit(u16),
}

/// A tree that a call staged for a surface.
#[derive(Debug)]
pub struct StagedTree {
    pub surface: u64,
    /// The revision it names, as the ABI counts, or 0 without a document.
    pub revision: u64,
    pub size: usize,
    pub tree: Tree,
}

/// The bytes that a tree of `nodes` nodes, whose texts have `text` bytes,
/// takes in memory.
pub const fn tree_size(nodes: usize, text: usize) -> usize {
    size_of::<Tree>() + nodes * size_of::<Node>() + text
}

/// What a call knows of a surface of its plugin.
#[derive(Clone, Copy, Debug)]
pub struct OwnSurface {
    pub handle: u64,
    /// How many styles it has.
    pub styles: usize,
    /// Whether it is a view of a renderer, which always shows its document.
    pub view: bool,
    /// Whether it is a view that is drawn in parts, so no tree is for all of it.
    pub in_parts: bool,
    /// Whether it is a panel, which alone can have buttons.
    pub panel: bool,
    /// The bytes of the tree it shows, until the call stages another one.
    pub shown: usize,
}

impl Tree {
    /// The bytes that it takes in memory.
    fn size(&self) -> usize {
        let texts = self.nodes.iter().map(|node| node.text.len());
        tree_size(self.nodes.len(), texts.sum())
    }
}

impl From<&Surface> for OwnSurface {
    fn from(surface: &Surface) -> Self {
        Self {
            handle: surface.handle,
            styles: surface.styles.len(),
            view: false,
            in_parts: false,
            panel: surface.kind == SurfaceKind::Panel,
            shown: surface.tree.as_ref().map_or(0, Tree::size),
        }
    }
}

impl OwnSurface {
    /// The same for a view, if the plugin has a handle of it.
    pub fn of_view(view: &View) -> Option<Self> {
        Some(Self {
            handle: view.handle?,
            styles: view.styles.len(),
            view: true,
            in_parts: view.in_parts,
            panel: false,
            shown: view.tree.as_ref().map_or(0, Tree::size),
        })
    }
}

/// The surface that a `render` invocation is for.
#[derive(Clone, Copy, Debug)]
pub struct Rendering {
    pub surface: u64,
    pub document_bound: bool,
    /// Whether it is for a part of the document.
    pub is_part: bool,
}

/// Why a surface needs a new tree (section 11.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderReason {
    /// The user opened it.
    Open,
    /// It has another size.
    Resize,
    /// Something else that it shows changed.
    Update,
    /// Its document has a new revision.
    Document,
}

impl RenderReason {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resize => "resize",
            Self::Update => "update",
            Self::Document => "document",
        }
    }
}

impl PluginHost {
    /// The panels and surfaces of the plugins that have started, with what
    /// they show.
    #[must_use]
    pub fn surfaces(&self) -> Vec<&Surface> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.surfaces).collect()
    }

    /// The folder of the plugin whose panel, surface or renderer is `id`, where
    /// its images are.
    #[must_use]
    pub fn folder_of(&self, id: &str) -> Option<&Path> {
        let mut plugins = self.plugins.iter();
        let plugin = plugins.find(|plugin| {
            plugin.active().is_some_and(|active| {
                active.surfaces.iter().any(|surface| surface.id == id)
                    || active.renderers.iter().any(|renderer| renderer.id == id)
            })
        })?;
        plugin.path.parent()
    }

    /// Asks a plugin for a new tree of its panel or surface `id`, which is
    /// `width` by `height` logical pixels. The tree is then in
    /// [`surfaces`](Self::surfaces). `buffer` is the open document, which a
    /// surface that is bound to it shows.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the surface shows what it did before, or nothing if
    /// the plugin had to start anew.
    pub fn render_surface(
        &mut self,
        id: &str,
        reason: RenderReason,
        (width, height): (u32, u32),
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let result = self.only_render(id, reason, (width, height), buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`render_surface`](Self::render_surface) without the events that
    /// follow.
    fn only_render(
        &mut self,
        id: &str,
        reason: RenderReason,
        size: (u32, u32),
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        self.free_for(reason, |active| active.surfaces.iter().any(|s| s.id == id))?;
        self.begin();
        self.settle();
        let (index, input, transaction, _) = self.surface_call(id, reason, size, buffer)?;
        self.invoke_render(index, input, transaction, buffer)
    }

    /// Asks a plugin, as [`render_surface`](Self::render_surface), but on
    /// another thread: [`finish_jobs`](Self::finish_jobs) shows the tree, and
    /// [`take_rendered`](Self::take_rendered) says so. A surface that is bound
    /// to the document drops a result for an older text.
    ///
    /// # Errors
    ///
    /// [`PluginError::Busy`] if something of the plugin runs, or another
    /// [`PluginError`]; the surface stays as it is.
    pub fn start_surface(
        &mut self,
        id: &str,
        reason: RenderReason,
        size: (u32, u32),
        buffer: &Buffer,
    ) -> Result<JobCall, PluginError> {
        self.settle();
        let (index, input, transaction, document_bound) =
            self.surface_call(id, reason, size, buffer)?;
        let asked = AskedTree {
            target: RenderTarget::Surface(id.to_owned()),
            revision: buffer.revision(),
            document_bound,
            asks: Asks::Tree,
            is_new: false,
            is_first: false,
        };
        self.hand_over_render(index, asked, input, transaction)
    }

    /// The call that renders a surface: its plugin, its input and what it
    /// begins with, and whether it is bound to the document.
    fn surface_call(
        &mut self,
        id: &str,
        reason: RenderReason,
        (width, height): (u32, u32),
        buffer: &Buffer,
    ) -> Result<(usize, Vec<u8>, Transaction, bool), PluginError> {
        let handles = &self.handles;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((index, rendering, active)) = plugins.find_map(|(index, plugin)| {
            let active = plugin.active_mut()?;
            let surface = active.surfaces.iter().find(|surface| surface.id == id)?;
            let rendering = Rendering {
                surface: surface.handle,
                document_bound: surface.document_bound,
                is_part: false,
            };
            Some((index, rendering, active))
        }) else {
            return Err(PluginError::UnknownSurface(id.to_owned()));
        };
        let handle = if rendering.document_bound {
            Some(*active.document.get_or_insert_with(|| handles.next()))
        } else {
            active.document
        };
        let document = Document::new(handle, buffer);
        let (shown, revision) = match handle {
            Some(handle) if rendering.document_bound => {
                (format!("\"{handle:016x}\""), document.revision())
            }
            _ => ("null".to_owned(), 0),
        };
        let input = format!(
            r#"{{"surface":"{:016x}","reason":"{}","width":{width},"height":{height},"document":{shown},"revision":{revision}}}"#,
            rendering.surface,
            reason.name()
        );
        let transaction = Transaction::on(document).rendering(rendering);
        let document_bound = rendering.document_bound;
        Ok((index, input.into_bytes(), transaction, document_bound))
    }

    /// Tells the plugin of the panel `id` what the user `did` in `tree`, which the
    /// user saw. Nothing happens if the panel shows another tree by now. `texts` are
    /// those of its input lines, by their action numbers. `has_document` says whether `buffer` is
    /// the open document. All the edits together are one undo step.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; it has then changed nothing.
    pub fn act_in_panel(
        &mut self,
        id: &str,
        tree: &Tree,
        (did, texts): (Did, &BTreeMap<u16, String>),
        has_document: bool,
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let result = self.only_act(id, tree, (did, texts), has_document, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`act_in_panel`](Self::act_in_panel) without the events that follow.
    fn only_act(
        &mut self,
        id: &str,
        tree: &Tree,
        (did, texts): (Did, &BTreeMap<u16, String>),
        has_document: bool,
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let shows = |active: &Active| {
            let mut surfaces = active.surfaces.iter();
            surfaces.any(|surface| surface.id == id && surface.tree.as_ref() == Some(tree))
        };
        let mut nodes = tree.nodes.iter();
        let (kind, action, name) = match did {
            Did::Press(action) => (NodeKind::Button(action), action, "press"),
            Did::Submit(action) => (NodeKind::Input(action), action, "submit"),
        };
        if !nodes.any(|node| node.kind == kind) {
            return Ok(());
        }
        self.take_back_where(shows);
        self.begin();
        self.settle();
        let handles = &self.handles;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((index, active)) = plugins.find_map(|(index, plugin)| {
            let active = plugin.active_mut()?;
            shows(active).then_some((index, active))
        }) else {
            return Ok(());
        };
        let surface = active.surfaces.iter().find(|surface| surface.id == id);
        let surface = surface.map_or(0, |surface| surface.handle);
        let handle = has_document.then(|| *active.document.get_or_insert_with(|| handles.next()));
        let document = Document::new(handle, buffer);
        let texts = texts.iter().map(|(action, text)| {
            let text = json::string(text);
            format!("\"{action}\":{text}")
        });
        let texts = texts.collect::<Vec<_>>().join(",");
        let (text, revision) = handle.map_or_else(
            || ("null".to_owned(), 0),
            |handle| (format!("\"{handle:016x}\""), document.revision()),
        );
        let input = format!(
            r#"{{"surface":"{surface:016x}","action":{action},"kind":"{name}","document":{text},"revision":{revision},"texts":{{{texts}}}}}"#
        );
        let limit = self.plugins[index].limits.message;
        if input.len() > limit {
            // The plugin could not read it.
            return Err(PluginError::ActionTooLong(limit));
        }
        let transaction = Transaction::on(document);
        let input = input.into_bytes();
        let result = self.invoke(index, invoke::ACTION, input, transaction, buffer);
        self.stop_quarantined();
        result.map(drop)
    }

    /// Shows the trees that a successful call staged.
    pub(crate) fn show(&mut self, trees: Vec<(usize, StagedTree)>) {
        for (index, staged) in trees {
            let mut views = self.views.iter_mut();
            if let Some(view) =
                views.find(|view| view.plugin == index && view.handle == Some(staged.surface))
            {
                view.tree = Some(staged.tree);
                continue;
            }
            let Some(active) = self.active_mut(index) else {
                continue;
            };
            let mut surfaces = active.surfaces.iter_mut();
            if let Some(surface) = surfaces.find(|surface| surface.handle == staged.surface) {
                surface.tree = Some(staged.tree);
            }
        }
    }
}

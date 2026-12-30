//! Views of a document that the renderers of plugins show (R-016;
//! `docs/abi/v1.md`, sections 11.3 and 11.8).

use std::fmt;

use pleat_kernel::Buffer;

use crate::call::{Document, Transaction};
use crate::jobs::{AskedTree, Asks, JobCall, RenderTarget};
use crate::surfaces::Rendering;
use crate::{Plugin, PluginError, PluginHost, Problem, RenderReason, Renderer, Tree, Trigger};

/// How a renderer shows a document. The source is always Pleat's own view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    /// In place of the text.
    Preview,
    /// Beside the text.
    Split,
}

impl ViewMode {
    const fn name(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Split => "split",
        }
    }

    /// The mode that a plugin names so.
    pub(crate) fn named(name: &str) -> Option<Self> {
        [Self::Preview, Self::Split]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

/// As a plugin names it.
impl fmt::Display for ViewMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Which [`View`] of a host. Each is used once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewId(u64);

/// A view of the open document, which a renderer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// Which one it is.
    pub id: ViewId,
    /// The identifier of the renderer.
    pub renderer: String,
    /// The mode it is in.
    pub mode: ViewMode,
    /// The language of the document.
    pub language: String,
    /// The theme tokens of its styles; a node has the index of one.
    pub styles: Vec<String>,
    /// Whether the renderer draws the document in parts. Then the view has no tree
    /// of its own: see [`PluginHost::start_outline`].
    pub in_parts: bool,
    /// What it shows; none before the first tree, and after its plugin
    /// stopped.
    pub tree: Option<Tree>,
    /// The index of the plugin.
    pub(crate) plugin: usize,
    /// The handle that the plugin's instance has; none before the first
    /// render in it.
    pub(crate) handle: Option<u64>,
    /// Whether that instance was asked for a tree of it.
    pub(crate) has_opened: bool,
}

impl View {
    /// Whether the plugin knows the view. An instance that began after the
    /// last render does not.
    #[must_use]
    pub const fn is_known(&self) -> bool {
        self.handle.is_some()
    }
}

impl PluginHost {
    /// The registered renderers. Only a plugin that has started has any.
    #[must_use]
    pub fn renderers(&self) -> Vec<&Renderer> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.renderers).collect()
    }

    /// The open views, with what they show.
    #[must_use]
    pub fn views(&self) -> &[View] {
        &self.views
    }

    /// Opens a view of the open document `buffer`, which is in `language`. It
    /// shows nothing before [`render_view`](Self::render_view). The plugins
    /// that have the language or the mode as a trigger start first, so a lazy
    /// one and an eager one give the same renderer. If several plugins have
    /// one, the lowest identifier decides, and the others get a diagnostic.
    ///
    /// # Errors
    ///
    /// [`PluginError::NoRenderer`].
    pub fn open_view(
        &mut self,
        language: &str,
        mode: ViewMode,
        buffer: &mut Buffer,
    ) -> Result<ViewId, PluginError> {
        let view = self.new_view(language, mode, buffer)?;
        let id = view.id;
        self.views.push(view);
        Ok(id)
    }

    /// Changes the mode of a view. It stays the same view if the renderer
    /// does; otherwise it closes, and the one that is returned takes its
    /// place. Either way, it then needs a
    /// [`render_view`](Self::render_view) for its new size.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the view is as it was.
    pub fn change_view(
        &mut self,
        id: ViewId,
        mode: ViewMode,
        buffer: &mut Buffer,
    ) -> Result<ViewId, PluginError> {
        let place = self.place(id)?;
        let language = self.views[place].language.clone();
        let new = self.new_view(&language, mode, buffer)?;
        let view = &mut self.views[place];
        if (view.plugin, &view.renderer) == (new.plugin, &new.renderer) {
            view.mode = mode;
            return Ok(id);
        }
        let new_id = new.id;
        *view = new;
        self.cancel_render(id);
        Ok(new_id)
    }

    /// Closes a view, if it is open. Its handle becomes stale, and its render
    /// is of no use any more.
    pub fn close_view(&mut self, id: ViewId) {
        self.cancel_render(id);
        self.views.retain(|view| view.id != id);
    }

    /// Asks the renderer of a view for a new tree of the open document
    /// `buffer`. The view is `width` by `height` logical pixels. For an
    /// instance of the plugin that does not know the view yet, the reason is
    /// always [`RenderReason::Open`].
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the view stays open. It shows what it did before,
    /// or nothing if the plugin had to start anew.
    pub fn render_view(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        (width, height): (u32, u32),
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let result = self.only_render_view(id, reason, (width, height), buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`render_view`](Self::render_view) without the events that follow.
    fn only_render_view(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        (width, height): (u32, u32),
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        let place = self.place(id)?;
        let plugin = self.views[place].plugin;
        if reason == RenderReason::Open {
            self.take_back(plugin);
        } else if self.jobs.is_running(plugin) {
            return Err(PluginError::Busy);
        }
        self.begin();
        self.settle();
        let (index, input, transaction, _) = self.view_call(id, reason, (width, height), buffer)?;
        self.invoke_render(index, input, transaction, buffer)
    }

    /// Asks the renderer of a view, as [`render_view`](Self::render_view), but
    /// on another thread: [`finish_jobs`](Self::finish_jobs) shows the tree,
    /// and [`take_rendered`](Self::take_rendered) says so. A result for an
    /// older text than the open document has then is dropped.
    ///
    /// # Errors
    ///
    /// [`PluginError::Busy`] if something of the plugin runs, or another
    /// [`PluginError`]; the view stays as it is.
    pub fn start_view(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        size: (u32, u32),
        buffer: &Buffer,
    ) -> Result<JobCall, PluginError> {
        self.settle();
        let plugin = self.views[self.place(id)?].plugin;
        // First: a view whose plugin is busy has no handle yet.
        if self.jobs.is_running(plugin) {
            return Err(PluginError::Busy);
        }
        let (index, input, transaction, is_new) = self.view_call(id, reason, size, buffer)?;
        let asked = AskedTree {
            target: RenderTarget::View(id),
            revision: buffer.revision(),
            document_bound: true,
            asks: Asks::Tree,
            is_new,
            is_first: false,
        };
        self.hand_over_render(index, asked, input, transaction)
    }

    /// The call that renders a view: its plugin, its input and what it begins
    /// with, and whether the plugin has not seen the handle before.
    fn view_call(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        (width, height): (u32, u32),
        buffer: &Buffer,
    ) -> Result<(usize, Vec<u8>, Transaction, bool), PluginError> {
        let (index, shown, surface, is_new) = self.view_handles(id)?;
        let place = self.place(id)?;
        let view = &mut self.views[place];
        view.has_opened = true;
        let reason = if is_new { RenderReason::Open } else { reason };
        let document = Document::new(shown, buffer);
        // Identifiers need no escapes in JSON.
        let input = format!(
            r#"{{"surface":"{surface:016x}","reason":"{}","width":{width},"height":{height},"document":"{shown:016x}","revision":{},"renderer":"{}","mode":"{}","language":"{}"}}"#,
            reason.name(),
            document.revision(),
            view.renderer,
            view.mode,
            view.language
        );
        let transaction = Transaction::on(document).rendering(Rendering {
            surface,
            document_bound: true,
            is_part: false,
        });
        Ok((index, input.into_bytes(), transaction, is_new))
    }

    /// The index of the plugin of a view, its handles of the document and of the
    /// view, and whether it has not seen the last one before.
    pub(crate) fn view_handles(
        &mut self,
        id: ViewId,
    ) -> Result<(usize, u64, u64, bool), PluginError> {
        let place = self.place(id)?;
        let view = &mut self.views[place];
        let index = view.plugin;
        let active = self.plugins[index].active_mut();
        let has = |renderer: &&Renderer| {
            renderer.id == view.renderer && renderer.shows(&view.language, view.mode)
        };
        let Some((active, styles, in_parts)) = active.and_then(|active| {
            // A new instance may have registered it with other styles.
            let renderer = active.renderers.iter().find(has)?;
            let (styles, in_parts) = (renderer.styles.clone(), renderer.parts);
            Some((active, styles, in_parts))
        }) else {
            return Err(PluginError::NoRenderer {
                language: view.language.clone(),
                mode: view.mode,
            });
        };
        view.styles = styles;
        view.in_parts = in_parts;
        let handles = &self.handles;
        let shown = *active.document.get_or_insert_with(|| handles.next());
        let is_new = view.handle.is_none();
        let surface = *view.handle.get_or_insert_with(|| handles.next());
        Ok((index, shown, surface, is_new))
    }

    /// Whether the renderer of a view is still there: its plugin runs, and a
    /// new instance has registered it too.
    #[must_use]
    pub fn has_renderer(&self, view: &View) -> bool {
        let mut renderers = self.renderers().into_iter();
        renderers.any(|renderer| {
            renderer.id == view.renderer && renderer.shows(&view.language, view.mode)
        })
    }

    /// A call for a view did not run, so the plugin has not seen its handle if it
    /// `was_new`, and was not asked for a tree yet if that `was_first`.
    pub(crate) fn not_seen(&mut self, id: ViewId, was_new: bool, was_first: bool) {
        for view in self.views.iter_mut().filter(|view| view.id == id) {
            if was_new {
                view.handle = None;
            }
            if was_new || was_first {
                view.has_opened = false;
            }
        }
    }

    /// Where the view `id` is.
    pub(crate) fn place(&self, id: ViewId) -> Result<usize, PluginError> {
        let place = self.views.iter().position(|view| view.id == id);
        place.ok_or(PluginError::ViewClosed)
    }

    /// A view that is not open yet, with the renderer for `language` and
    /// `mode`.
    fn new_view(
        &mut self,
        language: &str,
        mode: ViewMode,
        buffer: &mut Buffer,
    ) -> Result<View, PluginError> {
        let triggers = [Trigger::Language(language), Trigger::View(mode.name())];
        self.start_for_any(&triggers);
        self.deliver_events(buffer);
        let mut found = Vec::new();
        for (index, plugin) in self.plugins.iter().enumerate() {
            let renderers = plugin.active().map_or(&[][..], |active| &active.renderers);
            let fits = |renderer: &&Renderer| renderer.shows(language, mode);
            // Only the first of a plugin can be the one.
            let first = renderers.iter().filter(fits).min_by_key(|r| &r.id);
            found.extend(first.map(|renderer| (index, renderer)));
        }
        found.sort_by_key(|(index, _)| &self.plugins[*index].manifest.id);
        let mut found = found.into_iter();
        let Some((plugin, used)) = found.next() else {
            return Err(PluginError::NoRenderer {
                language: language.to_owned(),
                mode,
            });
        };
        let view = View {
            id: ViewId(self.handles.next()),
            renderer: used.id.clone(),
            mode,
            language: language.to_owned(),
            styles: used.styles.clone(),
            in_parts: used.parts,
            tree: None,
            plugin,
            handle: None,
            has_opened: false,
        };
        let conflicts: Vec<_> = found
            .map(|(index, other)| {
                let problem = Problem::Renderer {
                    id: other.id.clone(),
                    language: language.to_owned(),
                    mode,
                    used: used.id.clone(),
                };
                (index, problem)
            })
            .collect();
        for (index, problem) in conflicts {
            self.report_once(index, problem);
        }
        Ok(view)
    }

    /// Takes the views from an instance of a plugin that is gone: they show
    /// nothing, and their handles are stale.
    pub(crate) fn leave_views(&mut self, index: usize) {
        for view in self.views.iter_mut().filter(|view| view.plugin == index) {
            view.handle = None;
            view.has_opened = false;
            view.tree = None;
        }
    }
}

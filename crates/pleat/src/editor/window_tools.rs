//! What the documents of a window share (plan increment 12f1): its plugins and
//! their panels, and its shortcuts.
//!
//! An editor borrows them for a call, and they never read an editor: GPUI
//! refuses to read an entity while it is updated.

use std::ops::Range;

use gpui::{App, Context, EntityId, EventEmitter};
use pleat_kernel::Buffer;
use pleat_plugins::{JobCall, Mark, Opening, PluginError, PluginHost, RenderReason, Root, ViewId};

use super::colors::Offer;
use super::panel::{Ask, Clicked};
use super::panels::Panels;
use super::profile::{self, Profile};
use super::quarantine;
use super::rendering::Asked;
use super::shortcuts::Shortcuts;
use super::work;
use crate::log;
use crate::plugin_data;

/// See the module.
#[derive(Default)]
pub struct WindowTools {
    /// The host with the installed plugins, once the window has read them. The
    /// Wasmi engine is created only when a plugin starts (R-013).
    pub(super) plugins: Option<PluginHost>,
    /// The folders of the window that plugins may read.
    pub(super) roots: Vec<Root>,
    /// The file that a plugin opened for the user, until the window shows it.
    pub(super) opening: Option<Opening>,
    /// What was wrong when the host was made.
    pub(super) plugin_notice: Option<String>,
    /// The panels and custom surfaces of the plugins beside the text.
    pub(super) panels: Panels,
    pub(super) shortcuts: Shortcuts,
    /// The profile that the user began.
    pub(super) profile: Option<Profile>,
    /// Whether the window shows the document list, which leaves panels less
    /// room.
    pub(super) has_list: bool,
    /// The document that the window shows, the only one that the plugins see.
    shown: Option<EntityId>,
    /// Counts the hosts that the window has dropped.
    dropped_hosts: u64,
    /// How often the configuration of the plugins changed.
    pub(super) configurations: u64,
    /// Counts the questions to highlighters.
    questions: u64,
}

/// A background job of a plugin of the window has ended.
pub(super) struct JobEnded;

impl EventEmitter<JobEnded> for WindowTools {}

/// The user clicked something in a panel.
pub(super) struct Pressed {
    pub panel: String,
    pub what: Clicked,
}

impl EventEmitter<Pressed> for WindowTools {}

/// A plugin opened [a file](WindowTools::opening) for the user.
pub(super) struct FileOpened;

impl EventEmitter<FileOpened> for WindowTools {}

impl WindowTools {
    /// Tells the plugins to stop when the window closes or the app quits.
    /// The recovery sessions are closed from their own hooks, whatever a plugin
    /// does. Fuel ends a WASM plugin that does not return.
    pub fn new(cx: &Context<Self>) -> Self {
        let window = cx.entity_id();
        cx.on_release(move |tools, cx| {
            tools.stop_plugins(cx);
            crate::theme::offer(window, &[], cx);
        })
        .detach();
        cx.on_app_quit(|tools, cx| {
            tools.stop_plugins(cx);
            std::future::ready(())
        })
        .detach();
        Self::default()
    }

    /// The window shows `document` now. Says whether it is another one.
    pub(super) fn show(&mut self, document: EntityId) -> bool {
        let is_new = self.shown.replace(document) != Some(document);
        if is_new {
            self.close_document();
        }
        is_new
    }

    /// Whether the window shows `document`.
    pub(super) fn shows(&self, document: EntityId) -> bool {
        self.shown == Some(document)
    }

    /// Begins a profile, or ends the one that runs and gives its document.
    pub(super) fn toggle_profile(&mut self) -> Option<String> {
        if let Some(profile) = self.profile.take() {
            let plugins = self.plugins.iter().flat_map(PluginHost::profile);
            return Some(profile.report(plugins));
        }
        if let Some(host) = &mut self.plugins {
            host.begin_profile();
        }
        self.profile = Some(Profile::new());
        None
    }

    /// The document with the metrics of the plugins.
    pub(super) fn plugin_metrics(&self) -> String {
        profile::metrics(self.plugins.iter().flat_map(PluginHost::metrics))
    }

    /// Tells the plugins that the text they know is not the shown one any more.
    pub(super) fn close_document(&mut self) {
        if let Some(host) = &mut self.plugins {
            host.close_document();
        }
    }

    /// Starts the background jobs of the plugins that can run now, on the pool.
    /// `buffer` is the shown document. The window follows each [`JobEnded`].
    pub(super) fn start_jobs(&mut self, buffer: &Buffer, cx: &mut Context<Self>) {
        let Some(host) = &mut self.plugins else {
            return;
        };
        while let Some(call) = host.start_job(buffer) {
            Self::run(call, cx);
        }
    }

    fn run(call: JobCall, cx: &mut Context<Self>) {
        let job = work::pool(cx).spawn(move |_| call.run());
        // The host cancels it, also when it stops.
        cx.spawn(async move |tools, cx| {
            job.result().await;
            tools.update(cx, |_, cx| cx.emit(JobEnded)).ok();
        })
        .detach();
    }

    /// Tells a highlighter that nobody waits for its answer with this `tag`.
    pub(super) fn cancel_highlight(&mut self, tag: u64) {
        if let Some(host) = &mut self.plugins {
            host.cancel_highlight(tag);
        }
    }

    /// Asks a highlighter for the part `range` of `buffer`, on the pool. It can go
    /// on from `mark`. Returns the tag of the answer, which comes with a
    /// [`JobEnded`].
    pub(super) fn start_highlight(
        &mut self,
        highlighter: (&str, &str),
        range: Range<usize>,
        is_open: bool,
        mark: Option<Mark>,
        buffer: &Buffer,
        cx: &mut Context<Self>,
    ) -> Result<u64, PluginError> {
        // Without a host nobody asks.
        let host = self.plugins.as_mut().ok_or(PluginError::Busy)?;
        self.questions += 1;
        let tag = self.questions;
        let call = host.start_highlight(highlighter, range, tag, is_open, mark, buffer)?;
        Self::run(call, cx);
        Ok(tag)
    }

    /// Asks the renderer of the view `id` for a tree of `buffer`, the shown
    /// document, on the pool. With `is_running` that cancels its last answer.
    /// The window follows the [`JobEnded`].
    pub(super) fn start_view(
        &mut self,
        id: ViewId,
        reason: RenderReason,
        size: (u32, u32),
        is_running: bool,
        buffer: &Buffer,
        cx: &mut Context<Self>,
    ) -> Result<(), PluginError> {
        let host = self.plugins.as_mut().ok_or(PluginError::Busy)?;
        if is_running {
            host.cancel_render(id);
        }
        let call = host.start_view(id, reason, size, buffer)?;
        Self::run(call, cx);
        Ok(())
    }

    /// Asks the renderer of the view `id`, which draws the document in parts, in the
    /// same way.
    pub(super) fn start_part(
        &mut self,
        id: ViewId,
        ask: &Ask,
        size: (u32, u32),
        is_running: bool,
        buffer: &Buffer,
        cx: &mut Context<Self>,
    ) -> Result<(), PluginError> {
        let host = self.plugins.as_mut().ok_or(PluginError::Busy)?;
        if is_running {
            host.cancel_render(id);
        }
        let call = match ask {
            Ask::Outline(outline) => host.start_outline(id, outline, buffer)?,
            Ask::Part(part) => host.start_part(id, RenderReason::Update, size, part, buffer)?,
        };
        Self::run(call, cx);
        Ok(())
    }

    /// Asks the plugin of the open panel or surface `id` for the tree `wanted`,
    /// on the pool, and cancels its last answer. `buffer` is the shown document.
    /// Returns why the plugin does not render, unless it is only busy. The
    /// window follows the [`JobEnded`].
    pub(super) fn start_surface(
        &mut self,
        id: &str,
        reason: RenderReason,
        wanted: Asked,
        buffer: &Buffer,
        cx: &mut Context<Self>,
    ) -> Option<PluginError> {
        let host = self.plugins.as_mut()?;
        let rendering = self.panels.rendering(id)?;
        if rendering.is_running() {
            host.cancel_surface(id);
        }
        let started = host.start_surface(id, reason, wanted.size, buffer);
        rendering.begin(wanted, started.map(|call| Self::run(call, cx)))
    }

    /// Closes all panels, until the user shows them again.
    pub(super) fn hide_panels(&mut self) {
        for id in self.panels.hide() {
            if let Some(host) = &self.plugins {
                host.cancel_surface(id);
            }
        }
    }

    /// Closes the panel or surface `id`. Says whether it was open.
    pub(super) fn close_panel(&mut self, id: &str) -> bool {
        let was_open = self.panels.close(id);
        if let Some(host) = self.plugins.as_ref().filter(|_| was_open) {
            host.cancel_surface(id);
        }
        was_open
    }

    /// Closes the view `id` of the host number `host`, if that is still there.
    pub(super) fn close_view(&mut self, host: u64, id: ViewId) {
        if let Some(plugins) = self.plugins.as_mut().filter(|_| host == self.dropped_hosts) {
            plugins.close_view(id);
        }
    }

    /// What the plugins have for the languages now.
    pub(super) fn offer(&self) -> Option<Offer> {
        let host = self.plugins.as_ref()?;
        Some(Offer {
            host: self.dropped_hosts,
            configuration: self.configurations,
            file_types: host.file_types().len(),
            highlighters: host.highlighters().len(),
        })
    }

    /// Stops the plugins of the window and their panels, for a new host.
    pub(super) fn drop_plugins(&mut self, cx: &App) {
        self.hide_panels();
        self.dropped_hosts += 1;
        self.stop_plugins(cx);
    }

    fn stop_plugins(&mut self, cx: &App) {
        let Some(mut host) = self.plugins.take() else {
            return;
        };
        let known = host.diagnostics().len();
        host.stop();
        // No window is left to show them.
        for diagnostic in &host.diagnostics()[known..] {
            eprintln!("pleat: {diagnostic}");
            log::diagnostic(diagnostic);
        }
        if let Err(error) = quarantine::save(cx) {
            eprintln!("pleat: {error}");
            log::error("cannot write which plugins are disabled", &[]);
        }
        plugin_data::write_at_the_end(cx);
    }
}

//! What the documents of a window share (plan increment 12f1): its plugins and
//! their panel, and its shortcuts.
//!
//! An editor borrows them for a call, and they never read an editor: GPUI
//! refuses to read an entity while it is updated.

use gpui::{App, Context, Entity, EntityId, EventEmitter};
use pleat_kernel::Buffer;
use pleat_plugins::PluginHost;

use super::panel::Panel;
use super::quarantine;
use super::shortcuts::Shortcuts;
use super::work;

/// See the module.
#[derive(Default)]
pub struct WindowTools {
    /// The host with the installed plugins, once the window has read them. The
    /// Wasmi engine is created only when a plugin starts (R-013).
    pub(super) plugins: Option<PluginHost>,
    /// What was wrong when the host was made.
    pub(super) plugin_notice: Option<String>,
    /// The panel of a plugin beside the text, while it is open.
    pub(super) panel: Option<Entity<Panel>>,
    pub(super) shortcuts: Shortcuts,
    /// Whether the window shows the document list, which leaves a panel less
    /// room.
    pub(super) has_list: bool,
    /// The document that the window shows, the only one that the plugins see.
    shown: Option<EntityId>,
}

/// A background job of a plugin of the window has ended.
pub(super) struct JobEnded;

impl EventEmitter<JobEnded> for WindowTools {}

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
            let job = work::pool(cx).spawn(move |_| call.run());
            // The host cancels it, also when it stops.
            cx.spawn(async move |tools, cx| {
                job.result().await;
                tools.update(cx, |_, cx| cx.emit(JobEnded)).ok();
            })
            .detach();
        }
    }

    /// Stops the plugins of the window and their panel, for a new host.
    pub(super) fn drop_plugins(&mut self, cx: &App) {
        self.panel = None;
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
        }
        if let Err(error) = quarantine::save(cx) {
            eprintln!("pleat: {error}");
        }
    }
}

//! The panels and custom surfaces of plugins that a window has open (plan
//! increment 12m, spec R-017), above each other beside its panes.
//!
//! The document that the window shows asks the plugins after a frame, on the
//! pool of the windows, as for a view of a renderer. A surface that does not
//! show the document stays as it is when that changes.

use std::path::Path;

use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, SharedString, StyleRefinement, Window, canvas, div,
    prelude::*,
};
use pleat_config::Token;
use pleat_kernel::Buffer;
use pleat_plugins::{PluginError, RenderReason, RenderTarget, Rendered, Surface, SurfaceKind};

use super::panel::{Folders, PaintedText, Panel, WIDTH, whole};
use super::rendering::{Asked, Rendering};
use super::{Editor, ShowPanel};
use crate::theme::color;

/// The start of the message that nothing opened.
const NOT_OPENED: &str = "No panel opened";

/// What a surface shows in place of a document that no plugin sees.
const READ_ONLY: &str = "Nothing to show: the document is read-only";

/// A panel or a custom surface that is open.
struct Open {
    id: String,
    panel: Entity<Panel>,
    rendering: Rendering,
    /// It failed so that its plugin stopped. Each try would start the plugin
    /// anew, until it is disabled: only the user asks again.
    given_up: bool,
    known: Known,
    /// Where the last frame drew it.
    bounds: Option<Bounds<Pixels>>,
}

/// What the host had of a surface when it was last looked at.
#[derive(Debug, Default)]
struct Known {
    registration: Option<u64>,
    has_tree: bool,
}

impl Known {
    /// Follows the host. Returns whether what the plugin was asked before is of
    /// no use now: it started anew, or the document is another one.
    fn follow(&mut self, registration: u64, has_tree: bool) -> bool {
        let old = self.registration.replace(registration);
        let had_tree = std::mem::replace(&mut self.has_tree, has_tree);
        old.is_some_and(|old| old != registration) || (had_tree && !has_tree)
    }
}

/// Those of one window.
#[derive(Default)]
pub(super) struct Panels {
    /// In the order in which they were opened.
    open: Vec<Open>,
    /// Those that the user hid together.
    hidden: Vec<String>,
}

impl Panels {
    fn get(&self, id: &str) -> Option<&Open> {
        self.open.iter().find(|open| open.id == id)
    }

    pub(super) fn rendering(&mut self, id: &str) -> Option<&mut Rendering> {
        Some(&mut self.get_mut(id)?.rendering)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Open> {
        self.open.iter_mut().find(|open| open.id == id)
    }

    /// Closes all, for the next time. Those that are hidden already stay so.
    /// Returns all of them.
    pub(super) fn hide(&mut self) -> &[String] {
        let open = std::mem::take(&mut self.open);
        self.hidden.extend(open.into_iter().map(|open| open.id));
        &self.hidden
    }

    /// Closes this one, if it is open.
    pub(super) fn close(&mut self, id: &str) -> bool {
        let count = self.open.len();
        self.open.retain(|open| open.id != id);
        self.open.len() < count
    }
}

/// Which of the surfaces that plugins have, each with its kind, show together:
/// those that were hidden, or else every panel.
fn to_show(hidden: &[String], known: &[(&str, SurfaceKind)]) -> Vec<String> {
    let is_known = |id: &&String| known.iter().any(|(known, _)| known == id);
    let again: Vec<_> = hidden.iter().filter(is_known).cloned().collect();
    if !again.is_empty() {
        return again;
    }
    let panels = known.iter().filter(|(_, kind)| *kind == SurfaceKind::Panel);
    panels.map(|(id, _)| (*id).to_owned()).collect()
}

impl Editor {
    /// F4: hides the open panels, or shows them again. When there is none to
    /// show, the status line says why.
    pub(super) fn show_panels(
        &mut self,
        _: &ShowPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_open = !self.tools.read(cx).panels.open.is_empty();
        if has_open {
            self.tools.update(cx, |tools, _| tools.hide_panels());
            self.panels_changed(cx);
            return;
        }
        let Some(host) = self.plugin_host(NOT_OPENED, window, cx) else {
            return;
        };
        let surfaces = host.surfaces().into_iter();
        let known: Vec<_> = surfaces.map(|s| (s.id.as_str(), s.kind)).collect();
        let ids = to_show(&self.tools.read(cx).panels.hidden, &known);
        self.put_host(host, cx);
        if ids.is_empty() {
            self.report(format!("{NOT_OPENED}: no plugin that runs has one"), cx);
        }
        for id in ids {
            self.open_panel(&id, window, cx);
        }
    }

    /// Opens the panel or surface `id`, or closes it.
    pub(super) fn toggle_panel(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let was_open = self.tools.update(cx, |tools, _| tools.close_panel(id));
        if was_open {
            self.panels_changed(cx);
        } else {
            self.open_panel(id, window, cx);
        }
    }

    fn open_panel(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let panel = self.surface(id, cx).map(Panel::of);
        let Some(panel) = panel else {
            // Its plugin stopped since the user saw it in a list.
            self.report(PluginError::UnknownSurface(id.to_owned()).to_string(), cx);
            return;
        };
        let open = Open {
            id: id.to_owned(),
            panel: cx.new(|_| panel),
            rendering: Rendering::default(),
            given_up: false,
            known: Known::default(),
            bounds: None,
        };
        self.tools.update(cx, |tools, _| {
            tools.panels.hidden.clear();
            tools.panels.open.push(open);
        });
        // Only its own message.
        if self.status.starts_with(NOT_OPENED) {
            self.status = SharedString::default();
        }
        // What it showed last, until its plugin answers.
        self.sync_panels(window, cx);
        self.panels_changed(cx);
    }

    /// The text has another width now: the caret stays in it.
    fn panels_changed(&mut self, cx: &mut Context<Self>) {
        self.follow_caret_x = true;
        cx.notify();
    }

    /// The panel or surface `id` of a plugin that runs.
    fn surface<'a>(&self, id: &str, cx: &'a App) -> Option<&'a Surface> {
        let host = self.tools.read(cx).plugins.as_ref()?;
        let mut surfaces = host.surfaces().into_iter();
        surfaces.find(|surface| surface.id == id)
    }

    fn open_panels(&self, cx: &App) -> Vec<String> {
        let open = self.tools.read(cx).panels.open.iter();
        open.map(|open| open.id.clone()).collect()
    }

    /// Shows what the plugins say now: call it after each call of the host. A
    /// panel whose plugin stopped goes.
    pub(super) fn sync_panels(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.tools.read(cx).shows(cx.entity_id()) {
            return;
        }
        for id in self.open_panels(cx) {
            let shown = self.surface(&id, cx);
            let shown = shown.map(|surface| {
                let styles = surface.styles.clone();
                (surface.registration(), surface.tree.clone(), styles)
            });
            let Some((registration, tree, styles)) = shown else {
                self.tools.update(cx, |tools, _| tools.panels.close(&id));
                self.panels_changed(cx);
                continue;
            };
            let folders = self.folders(&id, cx);
            let space = (f32::from(WIDTH), window.scale_factor());
            self.tools.update(cx, |tools, cx| {
                let Some(open) = tools.panels.get_mut(&id) else {
                    return;
                };
                let is_lost = open.known.follow(registration, tree.is_some());
                if is_lost && !open.rendering.is_running() {
                    open.rendering.lose();
                }
                open.panel.update(cx, |panel, cx| {
                    panel.follow(tree.as_ref(), &styles, &folders, space, cx);
                });
            });
        }
        self.mark_panels(cx);
        cx.notify();
    }

    /// Where the images of the surface or the renderer `id` are.
    pub(super) fn folders(&self, id: &str, cx: &App) -> Folders {
        let host = self.tools.read(cx).plugins.as_ref();
        let plugin = host.and_then(|host| host.folder_of(id));
        let document = self.target.path().and_then(Path::parent);
        Folders {
            plugin: plugin.map(Path::to_path_buf),
            document: document.map(Path::to_path_buf),
        }
    }

    /// Says on the panels whether their trees are of an older text.
    pub(super) fn mark_panels(&self, cx: &mut Context<Self>) {
        if !self.tools.read(cx).shows(cx.entity_id()) {
            return;
        }
        for id in self.open_panels(cx) {
            let surface = self.surface(&id, cx);
            let is_bound = surface.is_some_and(|surface| surface.document_bound);
            let revision = surface.and_then(|surface| surface.tree.as_ref()?.revision);
            let outdated = revision.is_some_and(|revision| revision != self.buffer.revision());
            let tools = self.tools.read(cx);
            let Some(open) = tools.panels.get(&id) else {
                continue;
            };
            let problem = if is_bound && self.is_read_only() {
                Some(READ_ONLY.into())
            } else {
                open.rendering.problem.clone()
            };
            let panel = open.panel.clone();
            panel.update(cx, |panel, cx| panel.mark(outdated, problem, cx));
        }
    }

    /// The last frame drew the panel `id` at `bounds`: asks its plugin for the
    /// tree that it lacks, once the frame is over.
    fn panel_painted(
        &self,
        id: &str,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.tools.update(cx, |tools, _| {
            if let Some(open) = tools.panels.get_mut(id) {
                open.bounds = Some(bounds);
            }
        });
        if self.wanted_panel(id, cx).is_some() {
            let id = id.to_owned();
            cx.defer_in(window, move |editor, _, cx| editor.ask_for_panel(&id, cx));
        }
    }

    /// What to ask the plugin of the panel `id` for, and why, if it lacks it.
    fn wanted_panel(&self, id: &str, cx: &Context<Self>) -> Option<(Asked, RenderReason)> {
        let tools = self.tools.read(cx);
        let open = tools.panels.get(id)?;
        let is_bound = self.surface(id, cx)?.document_bound;
        // No plugin knows a read-only text.
        let is_hidden = is_bound && self.is_read_only();
        if open.given_up || is_hidden || !tools.shows(cx.entity_id()) {
            return None;
        }
        let size = open.bounds?.size;
        let wanted = Asked {
            text: is_bound.then(|| self.content_key()),
            size: (whole(size.width), whole(size.height)),
            mode: None,
        };
        let reason = match open.rendering.reason(wanted)? {
            // Its plugin may have started anew, and has shown nothing since.
            RenderReason::Update | RenderReason::Resize if !open.known.has_tree => {
                RenderReason::Open
            }
            reason => reason,
        };
        Some((wanted, reason))
    }

    fn ask_for_panel(&self, id: &str, cx: &mut Context<Self>) {
        let Some((wanted, reason)) = self.wanted_panel(id, cx) else {
            return;
        };
        let other = Buffer::new();
        let buffer = if self.is_read_only() {
            &other
        } else {
            &self.buffer
        };
        let failed = self.tools.update(cx, |tools, cx| {
            tools.start_surface(id, reason, wanted, buffer, cx)
        });
        if let Some(error) = failed {
            self.fail_panel(id, &error, cx);
            self.mark_panels(cx);
        }
    }

    /// Says in the panel why its plugin failed.
    fn fail_panel(&self, id: &str, error: &PluginError, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| {
            if let Some(open) = tools.panels.get_mut(id) {
                open.rendering.problem = Some(format!("The plugin failed: {error}").into());
                open.given_up = error.stopped_plugin();
            }
        });
    }

    /// Follows the ends of renders. The plugins may be free now.
    pub(super) fn take_rendered_panels(&self, rendered: &[Rendered], cx: &mut Context<Self>) {
        let mut is_due = false;
        self.tools.update(cx, |tools, _| {
            for open in &mut tools.panels.open {
                is_due |= open.rendering.go_on();
            }
        });
        for end in rendered {
            let RenderTarget::Surface(id) = &end.target else {
                continue;
            };
            is_due = true;
            let failed = self.tools.update(cx, |tools, _| {
                let rendering = tools.panels.rendering(id)?;
                rendering.end(end.result.as_ref()).cloned()
            });
            if let Some(error) = failed {
                self.fail_panel(id, &error, cx);
            }
        }
        if is_due {
            self.mark_panels(cx);
            // The next frame asks.
            cx.notify();
        }
    }

    /// The panels of the window with the shown document `editor`, if any is
    /// open: above each other, each with the same height.
    pub(super) fn panel_column(editor: &Entity<Self>, cx: &App) -> Option<Div> {
        let open = &editor.read(cx).tools.read(cx).panels.open;
        if open.is_empty() {
            return None;
        }
        let panels = open.iter().enumerate().map(|(index, open)| {
            let (editor, id) = (editor.clone(), open.id.clone());
            let place = canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.panel_painted(&id, bounds, window, cx);
                    });
                },
            );
            let style = StyleRefinement::default().size_full();
            let panel = div().flex_1().min_h_0().w_full().relative();
            let panel = panel.when(index > 0, |panel| {
                panel.border_t_1().border_color(color(Token::Line, cx))
            });
            panel
                .child(open.panel.clone().cached(style))
                .child(place.absolute().top_0().left_0().size_full())
        });
        let column = div().size_full().flex().flex_col();
        Some(column.children(panels.collect::<Vec<_>>()))
    }

    /// Where the last frame drew each open panel, and its texts, for the smoke
    /// driver.
    pub fn painted_panels(&self, cx: &App) -> Vec<(Bounds<Pixels>, Vec<PaintedText>)> {
        let open = self.tools.read(cx).panels.open.iter();
        let painted = open.map(|open| Some((open.bounds?, open.panel.read(cx).painted())));
        painted.flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use pleat_plugins::SurfaceKind;

    use super::{Known, Panels, to_show};

    #[test]
    fn a_plugin_that_starts_anew_is_asked_again() {
        let mut known = Known::default();
        assert!(!known.follow(1, false));
        // Its first render failed, and then its plugin stopped.
        assert!(!known.follow(1, false));
        assert!(known.follow(2, false));
        assert!(!known.follow(2, false));
        assert!(!known.follow(2, true));
        assert!(known.follow(3, false));
        // Another document.
        assert!(!known.follow(3, true));
        assert!(known.follow(3, false));
        assert!(!known.follow(3, false));
    }

    /// As when the plugins of the window start anew.
    #[test]
    fn the_hidden_ones_stay_when_nothing_is_open() {
        let mut panels = Panels {
            hidden: vec!["a.one".to_owned()],
            ..Panels::default()
        };
        assert_eq!(panels.hide(), ["a.one"]);
        assert_eq!(panels.hidden, ["a.one"]);
    }

    #[test]
    fn the_hidden_ones_show_again_or_else_every_panel() {
        let known = [
            ("a.one", SurfaceKind::Panel),
            ("a.two", SurfaceKind::Surface),
            ("b.one", SurfaceKind::Panel),
        ];
        let show = |hidden: &[&str]| {
            let hidden: Vec<_> = hidden.iter().map(ToString::to_string).collect();
            to_show(&hidden, &known)
        };
        assert_eq!(show(&[]), ["a.one", "b.one"]);
        assert_eq!(show(&["b.one", "a.two"]), ["b.one", "a.two"]);
        // Its plugin does not run any more.
        assert_eq!(show(&["c.one", "a.two"]), ["a.two"]);
        assert_eq!(show(&["c.one"]), ["a.one", "b.one"]);
        assert_eq!(to_show(&[], &known[1..2]), [""; 0]);
    }
}

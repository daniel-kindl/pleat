//! The panels and custom surfaces of plugins that a window has open (plan
//! increment 12m, spec R-017), above each other beside its panes.
//!
//! The document that the window shows asks the plugins after a frame, on the
//! pool of the windows, as for a view of a renderer. A surface that does not
//! show the document stays as it is when that changes.

use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Div, Entity, Pixels, SharedString, StyleRefinement, Window, canvas, div,
    prelude::*,
};
use pleat_config::Token;
use pleat_kernel::Buffer;
use pleat_plugins::{
    Did, JobState, PluginError, RenderReason, RenderTarget, Rendered, Side, Surface, SurfaceKind,
    Tree,
};

use super::commands::{COPY, CUT, PASTE, REDO, SELECT_ALL, SHOW_PANEL, UNDO};
use super::panel::{Clicked, Folders, PaintedText, Panel, WIDTH, whole};
use super::rendering::{Asked, Rendering};
use super::shell::LIST_WIDTH;
use super::shortcuts::Press;
use super::window_tools::Pressed;
use super::{
    Backspace, Delete, Dismiss, Down, Editor, End, Home, Left, Newline, Paste, Right, ShowPanel, Up,
};
use crate::strings;
use crate::theme::color;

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
    /// The user opened it, and it gets the keyboard if it has a button.
    is_offered: bool,
    /// Since when its plugin has a job.
    busy_since: Option<Instant>,
}

/// How long a plugin works before its panel says so. Most jobs are shorter, and the
/// title would only flicker.
const SHORT: Duration = Duration::from_millis(200);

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
        let lost_tree = std::mem::replace(&mut self.has_tree, has_tree) && !has_tree;
        lost_tree || old.is_some_and(|old| old != registration)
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

/// The commands that change or read the text of the document at its selection.
const EDITS: [&str; 5] = [UNDO, REDO, SELECT_ALL, COPY, CUT];

/// The place of a panel while the keyboard is on an input line, with the keys for
/// its text.
fn in_line(panel: &Entity<Panel>) -> Div {
    type Change = fn(&mut Panel, &mut Window, &mut Context<Panel>);
    let on = |change: Change| {
        let panel = panel.clone();
        move |window: &mut Window, cx: &mut App| {
            panel.update(cx, |panel, cx| change(panel, window, cx));
        }
    };
    let backspace = on(|panel, window, cx| {
        panel.change_line(window, cx, |line| {
            line.delete(|text| {
                text.delete_backward();
            });
        });
    });
    let delete = on(|panel, window, cx| {
        panel.change_line(window, cx, |line| {
            line.delete(|text| {
                text.delete_forward();
            });
        });
    });
    let paste = on(Panel::paste);
    let left = on(|panel, window, cx| panel.move_in_line(window, cx, |t| t.move_left(false)));
    let right = on(|panel, window, cx| panel.move_in_line(window, cx, |t| t.move_right(false)));
    let home = on(|panel, window, cx| panel.move_in_line(window, cx, |t| t.move_line_start(false)));
    let end = on(|panel, window, cx| panel.move_in_line(window, cx, |t| t.move_line_end(false)));
    div()
        .key_context("Panel InputLine")
        .on_action(move |_: &Backspace, window, cx| backspace(window, cx))
        .on_action(move |_: &Delete, window, cx| delete(window, cx))
        .on_action(move |_: &Paste, window, cx| paste(window, cx))
        .on_action(move |_: &Left, window, cx| left(window, cx))
        .on_action(move |_: &Right, window, cx| right(window, cx))
        .on_action(move |_: &Home, window, cx| home(window, cx))
        .on_action(move |_: &End, window, cx| end(window, cx))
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
    /// F4: shows the panels, with the keyboard on a button if one has any. When
    /// the keyboard is there, or there is no button, it hides them. When there is
    /// none to show, the status line says why.
    pub(super) fn show_panels(
        &mut self,
        _: &ShowPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_open = !self.tools.read(cx).panels.open.is_empty();
        if has_open {
            let has_keyboard = self.panel_with_keyboard(window, cx).is_some();
            let with_buttons = (!has_keyboard).then(|| self.panel_with_buttons(cx));
            if let Some(id) = with_buttons.flatten() {
                self.enter_panel(&id, window, cx);
                return;
            }
            self.tools.update(cx, |tools, _| tools.hide_panels());
            if has_keyboard {
                window.focus(&self.focus_handle, cx);
            }
            self.panels_changed(cx);
            return;
        }
        let Some(host) = self.plugin_host(strings::NO_PANEL_OPENED, window, cx) else {
            return;
        };
        let surfaces = host.surfaces().into_iter();
        let known: Vec<_> = surfaces.map(|s| (s.id.as_str(), s.kind)).collect();
        let ids = to_show(&self.tools.read(cx).panels.hidden, &known);
        self.put_host(host, cx);
        if ids.is_empty() {
            self.report(strings::no_plugin_has_panel(&strings::NO_PANEL_OPENED), cx);
        }
        for id in &ids {
            self.open_panel(id, window, cx);
        }
        self.offer_keyboard(&ids, window, cx);
    }

    /// Opens the panel or surface `id`. An open one gets the keyboard if it has
    /// a button, or else closes.
    pub(super) fn toggle_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.tools.read(cx).panels.get(id) else {
            self.open_panel(id, window, cx);
            self.offer_keyboard(&[id.to_owned()], window, cx);
            return;
        };
        let panel = open.panel.read(cx);
        let has_keyboard = panel.has_keyboard(window);
        if !has_keyboard && panel.has_buttons() == Some(true) {
            self.enter_panel(id, window, cx);
            return;
        }
        self.tools.update(cx, |tools, _| tools.close_panel(id));
        if has_keyboard {
            window.focus(&self.focus_handle, cx);
        }
        self.panels_changed(cx);
    }

    /// The open panel that has the keyboard.
    pub(super) fn panel_with_keyboard(&self, window: &Window, cx: &App) -> Option<String> {
        let mut open = self.tools.read(cx).panels.open.iter();
        let found = open.find(|open| open.panel.read(cx).has_keyboard(window))?;
        Some(found.id.clone())
    }

    /// Whether the command `id` changes or reads the text of the document at its
    /// selection.
    fn is_edit(&self, id: &str, cx: &App) -> bool {
        EDITS.contains(&id) || self.has_transform(id, cx)
    }

    /// Whether the keyboard is on an input line of a panel.
    fn is_on_line(&self, window: &Window, cx: &App) -> bool {
        let id = self.panel_with_keyboard(window, cx);
        let open = id.and_then(|id| self.tools.read(cx).panels.get(&id));
        open.is_some_and(|open| open.panel.read(cx).is_on_line())
    }

    /// The first open panel that has a button or an input line.
    fn panel_with_buttons(&self, cx: &App) -> Option<String> {
        let mut open = self.tools.read(cx).panels.open.iter();
        let found = open.find(|open| open.panel.read(cx).has_buttons() == Some(true))?;
        Some(found.id.clone())
    }

    /// Gives the keyboard to the open panel `id`.
    fn enter_panel(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.tools.read(cx).panels.get(id);
        let Some(panel) = panel.map(|open| open.panel.clone()) else {
            return;
        };
        panel.update(cx, Panel::enter);
        window.focus(&panel.read(cx).focus().clone(), cx);
    }

    /// Gives the keyboard to the first of these panels, which the user just opened,
    /// that has a button.
    fn offer_keyboard(&self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| {
            for open in &mut tools.panels.open {
                open.is_offered = ids.contains(&open.id);
            }
        });
        if let Some(first) = ids.first() {
            self.enter_panel(first, window, cx);
            self.settle_keyboard(window, cx);
        }
    }

    /// Gives the keyboard back when the panel that the user opened has answered
    /// and has no button: to the next one that was opened with it, or to the
    /// text. When the user takes the keyboard elsewhere first, it stays there.
    fn settle_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(id) = self.panel_with_keyboard(window, cx) {
            let Some(open) = self.tools.read(cx).panels.get(&id) else {
                break;
            };
            let has_buttons = open.panel.read(cx).has_buttons();
            match (open.is_offered, has_buttons) {
                // Its plugin has not answered yet.
                (true, None) => return,
                (true, Some(false)) => {}
                (false, _) | (_, Some(true)) => break,
            }
            let next = self.tools.update(cx, |tools, _| {
                let open = &mut tools.panels.open;
                open.iter_mut()
                    .filter(|open| open.id == id)
                    .for_each(|open| open.is_offered = false);
                let next = open.iter().find(|open| open.is_offered);
                next.map(|open| open.id.clone())
            });
            match next {
                Some(next) => self.enter_panel(&next, window, cx),
                None => window.focus(&self.focus_handle, cx),
            }
        }
        self.tools.update(cx, |tools, _| {
            for open in &mut tools.panels.open {
                open.is_offered = false;
            }
        });
    }

    /// Runs the command of a shortcut while the keyboard is in a panel.
    fn press_in_panels(&mut self, press: &Press, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.command_of(press, cx).map(str::to_owned);
        match command.as_deref() {
            // Another binding of the key, such as one that goes to a button.
            None => cx.propagate(),
            Some("") => {}
            // They are not for the text while the user types in the panel.
            Some(id) if self.is_edit(id, cx) && self.is_on_line(window, cx) => {}
            Some(PASTE) if self.is_on_line(window, cx) => {
                let id = self.panel_with_keyboard(window, cx);
                let open = id.and_then(|id| self.tools.read(cx).panels.get(&id));
                if let Some(panel) = open.map(|open| open.panel.clone()) {
                    panel.update(cx, |panel, cx| panel.paste(window, cx));
                }
            }
            Some(SHOW_PANEL) => self.show_panels(&ShowPanel, window, cx),
            Some(id) if self.has_surface(id, cx) => self.toggle_panel(id, window, cx),
            // The others are for the text.
            Some(_) => {
                window.focus(&self.focus_handle, cx);
                self.press(press, window, cx);
            }
        }
    }

    /// Tells the plugin of the panel `id` that the user pressed the button with
    /// this action number in the tree that the panel shows.
    pub(super) fn press_button(
        &mut self,
        id: &str,
        action: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.tools.read(cx).panels.get(id);
        let tree = open.and_then(|open| open.panel.read(cx).tree().cloned());
        if let Some(tree) = tree {
            self.act_in(id, Did::Press(action), &tree, window, cx);
        }
    }

    /// Does what Enter does where the keyboard is.
    fn press_chosen(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.tools.read(cx).panels.get(id);
        if let Some((did, tree)) = open.and_then(|open| open.panel.read(cx).chosen()) {
            self.act_in(id, did, &tree, window, cx);
        }
    }

    /// Stops the jobs of the plugin of the panel `id`.
    pub(super) fn stop_jobs(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_in_host(
            id,
            |host, id, buffer| {
                host.stop_jobs(id, buffer);
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Escape: stops the jobs that the title of the panel `id` names, or else gives
    /// the keyboard back to the text.
    fn leave_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.tools.read(cx).panels.get(id);
        if open.is_some_and(|open| open.panel.read(cx).has_stop()) {
            self.stop_jobs(id, window, cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// Says in each panel what the jobs of its plugin do, once they take longer.
    fn mark_jobs(&self, cx: &mut Context<Self>) {
        let mut asks_again = false;
        self.tools.update(cx, |tools, cx| {
            let Some(host) = &tools.plugins else {
                return;
            };
            for open in &mut tools.panels.open {
                let mut jobs = host.job_state(&open.id);
                if jobs == JobState::None {
                    open.busy_since = None;
                } else if open.busy_since.get_or_insert_with(Instant::now).elapsed() < SHORT {
                    asks_again = true;
                    jobs = JobState::None;
                }
                open.panel.update(cx, |panel, cx| panel.show_jobs(jobs, cx));
            }
        });
        if asks_again {
            cx.spawn(async move |editor, cx| {
                cx.background_executor().timer(SHORT).await;
                editor.update(cx, |editor, cx| editor.mark_panels(cx)).ok();
            })
            .detach();
        }
    }

    fn act_in(
        &mut self,
        id: &str,
        did: Did,
        tree: &Tree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The user can use a panel beside a document that is read-only.
        let has_document = !self.is_read_only();
        let open = self.tools.read(cx).panels.get(id);
        let texts = open.map_or_default(|open| open.panel.read(cx).texts());
        self.run_in_host(
            id,
            |host, id, buffer| host.act_in_panel(id, tree, (did, &texts), has_document, buffer),
            window,
            cx,
        );
    }

    fn open_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.surface(id, cx).map(|surface| Panel::of(surface, cx));
        let Some(panel) = panel else {
            // Its plugin stopped since the user saw it in a list.
            self.report(PluginError::UnknownSurface(id.to_owned()).to_string(), cx);
            return;
        };
        let panel = panel.open(cx);
        let pressed = id.to_owned();
        self.tools.update(cx, |_, cx| {
            // The window follows it with the document that it shows then.
            cx.subscribe(&panel, move |_, _, clicked: &Clicked, cx| {
                cx.emit(Pressed {
                    panel: pressed.clone(),
                    what: *clicked,
                });
            })
            .detach();
        });
        let open = Open {
            id: id.to_owned(),
            panel,
            rendering: Rendering::default(),
            given_up: false,
            known: Known::default(),
            bounds: None,
            is_offered: false,
            busy_since: None,
        };
        self.tools.update(cx, |tools, _| {
            tools.panels.hidden.clear();
            tools.panels.open.push(open);
        });
        // Only its own message.
        if self.status.starts_with(strings::NO_PANEL_OPENED) {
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

    pub(super) fn has_surface(&self, id: &str, cx: &App) -> bool {
        self.surface(id, cx).is_some()
    }

    fn open_panels(&self, cx: &App) -> Vec<String> {
        let open = self.tools.read(cx).panels.open.iter();
        open.map(|open| open.id.clone()).collect()
    }

    /// Shows what the plugins say now: call it after each call of the host. A
    /// panel whose plugin stopped goes.
    pub(super) fn sync_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                if self.panel_with_keyboard(window, cx).as_ref() == Some(&id) {
                    window.focus(&self.focus_handle, cx);
                }
                self.tools.update(cx, |tools, _| tools.panels.close(&id));
                self.panels_changed(cx);
                continue;
            };
            let folders = self.folders(&id, cx);
            let scale = window.scale_factor();
            self.tools.update(cx, |tools, cx| {
                let Some(open) = tools.panels.get_mut(&id) else {
                    return;
                };
                let is_lost = open.known.follow(registration, tree.is_some());
                if is_lost && !open.rendering.is_running() {
                    open.rendering.lose();
                }
                open.panel.update(cx, |panel, cx| {
                    let width = match panel.side() {
                        Side::Left => LIST_WIDTH.into(),
                        Side::Right => f32::from(WIDTH),
                    };
                    panel.follow(tree.as_ref(), &styles, &folders, (width, scale), cx);
                });
            });
        }
        self.mark_panels(cx);
        self.settle_keyboard(window, cx);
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
                Some(strings::NO_PANEL_FOR_READ_ONLY.into())
            } else {
                open.rendering.problem.clone()
            };
            let panel = open.panel.clone();
            panel.update(cx, |panel, cx| panel.mark(outdated, problem, cx));
        }
        self.mark_jobs(cx);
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
            cx.defer_in(window, move |editor, window, cx| {
                editor.ask_for_panel(&id, window, cx);
            });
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

    fn ask_for_panel(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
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
            self.settle_keyboard(window, cx);
        }
    }

    /// Says in the panel why its plugin failed.
    fn fail_panel(&self, id: &str, error: &PluginError, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| {
            if let Some(open) = tools.panels.get_mut(id) {
                open.rendering.problem = Some(strings::the_plugin_failed(error).into());
                open.given_up = error.stopped_plugin();
            }
        });
    }

    /// Follows the ends of renders. The plugins may be free now.
    pub(super) fn take_rendered_panels(
        &self,
        rendered: &[Rendered],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            self.settle_keyboard(window, cx);
            // The next frame asks.
            cx.notify();
        }
    }

    /// The panels on this side of the window with the shown document `editor`, if
    /// any is open: above each other, each with the same height. `has_above` says
    /// whether something else is above them.
    pub(super) fn panel_column(
        editor: &Entity<Self>,
        side: Side,
        has_above: bool,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        let open = editor.read(cx).tools.read(cx).panels.open.iter();
        let mut open = open
            .filter(|open| open.panel.read(cx).side() == side)
            .peekable();
        open.peek()?;
        let panels = open.enumerate().map(|(index, open)| {
            let (shown, id) = (editor.clone(), open.id.clone());
            let place = canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    shown.update(cx, |editor, cx| {
                        editor.panel_painted(&id, bounds, window, cx);
                    });
                },
            );
            let style = StyleRefinement::default().size_full();
            let panel = Self::keyboard_area((&open.id, &open.panel), editor.clone(), window, cx);
            let panel = panel.flex_1().min_h_0().w_full().relative();
            let panel = panel.when(index > 0 || has_above, |panel| {
                panel.border_t_1().border_color(color(Token::Line, cx))
            });
            panel
                .child(open.panel.clone().cached(style))
                .child(place.absolute().top_0().left_0().size_full())
        });
        let column = div().size_full().flex().flex_col();
        Some(column.children(panels.collect::<Vec<_>>()))
    }

    /// The place of the panel `id`, with the keys that go through its buttons.
    /// One without a button does not take the keyboard from the text when the user
    /// clicks it.
    fn keyboard_area(
        (id, open_panel): (&str, &Entity<Panel>),
        editor: Entity<Self>,
        window: &Window,
        cx: &App,
    ) -> Div {
        type Act = fn(&mut Editor, &str, &mut Window, &mut Context<Editor>);
        let panel = open_panel.read(cx);
        let on = |act: Act| {
            let (editor, id) = (editor.clone(), id.to_owned());
            move |window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| act(editor, &id, window, cx));
            }
        };
        let down = on(|editor, id, window, cx| editor.step_in_panel(id, true, window, cx));
        let up = on(|editor, id, window, cx| editor.step_in_panel(id, false, window, cx));
        let enter = on(Self::press_chosen);
        let leave = on(Self::leave_panel);
        let takes_keyboard = panel.has_buttons() != Some(false) || panel.has_keyboard(window);
        let area = if panel.is_on_line() {
            in_line(open_panel)
        } else {
            div().key_context("Panel")
        };
        area.when(takes_keyboard, |area| area.track_focus(panel.focus()))
            .on_action(move |press: &Press, window, cx| {
                editor.update(cx, |editor, cx| editor.press_in_panels(press, window, cx));
            })
            .on_action(move |_: &Down, window, cx| down(window, cx))
            .on_action(move |_: &Up, window, cx| up(window, cx))
            .on_action(move |_: &Newline, window, cx| enter(window, cx))
            .on_action(move |_: &Dismiss, window, cx| leave(window, cx))
    }

    fn step_in_panel(
        &self,
        id: &str,
        is_forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.tools.read(cx).panels.get(id);
        if let Some(panel) = panel.map(|open| open.panel.clone()) {
            panel.update(cx, |panel, cx| panel.step(is_forward, window, cx));
        }
    }

    /// The texts of the button that the keyboard is on, for the smoke driver.
    pub fn chosen_button(&self, window: &Window, cx: &App) -> Option<String> {
        let id = self.panel_with_keyboard(window, cx)?;
        let open = self.tools.read(cx).panels.get(&id)?;
        open.panel.read(cx).chosen_text()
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

//! The preview and the split view of a document, which a renderer of a plugin
//! shows (plan increment 12l, spec R-016).
//!
//! The document that the window shows asks its renderer after a frame, on the
//! pool of the windows. Until the answer the old tree stays, marked as out of
//! date. The host knows only that document, so one in another pane goes on
//! showing its last tree.

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, Entity, Pixels, StyleRefinement, Window,
    canvas, div, point, prelude::*, px, size,
};
use pleat_config::Token;
use pleat_plugins::{
    Answered, PluginError, PluginHost, RenderReason, RenderTarget, Rendered, ViewId, ViewMode,
};

use super::panel::{PaintedText, Panel, whole};
use super::rendering::{Asked, Rendering, TextKey};
use super::{Down, Editor, End, Home, PageDown, PageUp, ShowPreview, ShowSplitView, Up};
use crate::strings;
use crate::theme::color;

/// The space on both sides of the text, in logical pixels.
pub(super) const TEXT_MARGIN: f32 = 8.;

/// How far an arrow key scrolls a preview, in logical pixels.
const STEP: f32 = 42.;

/// The view as the host has it.
struct Open {
    /// Counts the hosts of the window.
    host: u64,
    id: ViewId,
    language: String,
    /// The renderer draws the document in parts.
    in_parts: bool,
    /// The plugin knew it when the host was last looked at.
    is_known: bool,
}

/// The view of one document.
pub(super) struct DocumentView {
    mode: ViewMode,
    panel: Entity<Panel>,
    /// None until the host has one: it closes them with the document.
    open: Option<Open>,
    rendering: Rendering,
    /// The text of the tree that the panel shows.
    shown: Option<TextKey>,
    /// The renderer failed so that its plugin stopped: it is not tried again
    /// for this document, in this host.
    given_up: Option<(u64, u64)>,
    /// Where the last frame drew it.
    bounds: Option<Bounds<Pixels>>,
}

const fn name(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Preview => strings::PREVIEW,
        ViewMode::Split => strings::SPLIT_VIEW,
    }
}

impl DocumentView {
    /// What to ask for now. None before the first frame.
    fn wanted(&self, text: TextKey) -> Option<Asked> {
        let size = self.bounds?.size;
        Some(Asked {
            text: Some(text),
            size: (whole(size.width), whole(size.height)),
            mode: Some(self.mode),
        })
    }
}

impl Editor {
    /// Shows the preview in place of the text, or the text again.
    pub(super) fn show_preview(
        &mut self,
        _: &ShowPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_view(ViewMode::Preview, window, cx);
    }

    /// Shows the view beside the text, or the text alone.
    pub(super) fn show_split_view(
        &mut self,
        _: &ShowSplitView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_view(ViewMode::Split, window, cx);
    }

    fn toggle_view(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.as_ref().is_some_and(|view| view.mode == mode) {
            self.close_view(cx);
            return;
        }
        if self.refuse_read_only(cx) {
            return;
        }
        let failure = strings::view_did_not_open(&name(mode));
        let Some(host) = self.plugin_host(&failure, window, cx) else {
            return;
        };
        self.put_host(host, cx);
        self.learn_if_needed(window, cx);
        // The user asks, so a renderer that failed gets another try.
        if let Some(view) = &mut self.view {
            view.given_up = None;
            view.rendering.problem = None;
            view.panel.update(cx, |panel, _| panel.retry_parts());
        }
        if let Err(error) = self.open_view(mode, window, cx) {
            self.report(format!("{failure}: {error}"), cx);
        }
    }

    /// Opens the view of the host, or changes the mode of the one that is open.
    fn open_view(
        &mut self,
        mode: ViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let language = self.language().ok_or(strings::LANGUAGE_UNKNOWN)?;
        let language = language.to_owned();
        let old = self.view.as_ref().and_then(|view| view.open.as_ref());
        let old = old.map(|open| (open.id, open.language == language));
        let mut opened = Err(PluginError::ViewClosed);
        self.in_host_or_say(
            |host, buffer| {
                // The host may have closed it, or be another one.
                let old = old.filter(|(id, _)| host.views().iter().any(|view| view.id == *id));
                opened = match old {
                    Some((id, true)) => host.change_view(id, mode, buffer),
                    _ => host.open_view(&language, mode, buffer),
                };
                if let (Ok(_), Some((id, false))) = (&opened, old) {
                    host.close_view(id);
                }
            },
            window,
            cx,
        );
        let id = opened.map_err(|error| error.to_string())?;
        let tools = self.tools.read(cx);
        let host = tools.plugins.as_ref().zip(tools.offer());
        // An event after the call may have stopped the plugin.
        let gone = || PluginError::ViewClosed.to_string();
        let (host, offer) = host.ok_or_else(gone)?;
        let mut views = host.views().iter();
        let view = views.find(|view| view.id == id).ok_or_else(gone)?;
        let renderer = view.renderer.clone();
        let (is_known, in_parts) = (view.is_known(), view.in_parts);
        let mut renderers = host.renderers().into_iter();
        let title = renderers.find(|known| known.id == renderer);
        let title = title.map_or_else(|| renderer.clone(), |known| known.title.clone());
        let open = Open {
            host: offer.host,
            id,
            language,
            in_parts,
            is_known,
        };
        let old = self.view.take();
        let is_same = old.as_ref().is_some_and(|old| {
            let old = old.open.as_ref();
            old.is_some_and(|old| (old.host, old.id) == (open.host, open.id))
        });
        // The old tree stays until the new one comes.
        let (panel, shown, bounds) = match &old {
            Some(old) if old.panel.read(cx).is_of(&renderer) => {
                (old.panel.clone(), old.shown, old.bounds)
            }
            old => {
                let panel = Panel::of_renderer(&renderer, &title, cx).open(cx);
                (panel, None, old.as_ref().and_then(|old| old.bounds))
            }
        };
        let is_new_mode = old.as_ref().is_some_and(|old| old.mode != mode);
        let is_same_renderer = old.as_ref().is_some_and(|old| old.panel == panel);
        let given_up = old.as_ref().and_then(|old| old.given_up);
        let mut rendering = old.map_or_default(|old| old.rendering);
        rendering.go_on();
        if !is_same {
            rendering.start_anew();
            panel.update(cx, |panel, _| panel.forget_parts());
        }
        // Another renderer has not failed.
        let given_up = given_up.filter(|_| is_same_renderer);
        if !is_same_renderer {
            rendering.problem = None;
        }
        self.view = Some(DocumentView {
            mode,
            panel,
            open: Some(open),
            rendering,
            shown,
            given_up,
            // The other mode has another place.
            bounds: bounds.filter(|_| !is_new_mode),
        });
        self.mark_view(cx);
        // The text may have less room now.
        self.follow_caret_x = true;
        cx.notify();
        Ok(())
    }

    /// Goes back to the text alone.
    fn close_view(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view.take() else {
            return;
        };
        if let Some(open) = view.open {
            self.tools
                .update(cx, |tools, _| tools.close_view(open.host, open.id));
        }
        self.follow_caret_x = true;
        cx.notify();
    }

    /// Whether the view is in place of the text.
    pub(super) fn has_preview(&self) -> bool {
        let view = self.view.as_ref();
        view.is_some_and(|view| view.mode == ViewMode::Preview)
    }

    /// Where the last frame drew the preview, without the margins of a text.
    pub(super) fn preview_bounds(&self) -> Option<Bounds<Pixels>> {
        let view = self.view.as_ref();
        let bounds = view.filter(|_| self.has_preview())?.bounds?;
        let margin = px(TEXT_MARGIN);
        Some(Bounds {
            origin: bounds.origin + point(margin, px(0.)),
            size: size(bounds.size.width - margin * 2., bounds.size.height),
        })
    }

    /// After a frame: asks for the tree that the view lacks, once it is over.
    pub(super) fn complete_view(&self, window: &Window, cx: &mut Context<Self>) {
        if self.must_open_view(cx) || self.wanted_view(cx).is_some() {
            cx.defer_in(window, Self::ask_for_view);
        }
    }

    /// Whether the host has no view for it, or one for another language or of a
    /// renderer that is gone, as after its plugin was disabled.
    fn must_open_view(&self, cx: &Context<Self>) -> bool {
        let tools = self.tools.read(cx);
        let (Some(view), Some(offer), Some(host)) = (&self.view, tools.offer(), &tools.plugins)
        else {
            return false;
        };
        let is_open = view.open.as_ref().is_some_and(|open| {
            offer.host == open.host
                && host
                    .views()
                    .iter()
                    .any(|known| known.id == open.id && host.has_renderer(known))
                && self.language() == Some(&open.language)
        });
        self.is_shown(cx) && !is_open
    }

    fn is_shown(&self, cx: &Context<Self>) -> bool {
        self.tools.read(cx).shows(cx.entity_id())
    }

    /// What to ask the renderer for, and why, if the view lacks it.
    fn wanted_view(&self, cx: &Context<Self>) -> Option<(Asked, RenderReason)> {
        let view = self.view.as_ref()?;
        let open = view.open.as_ref()?;
        let text = self.content_key();
        if !self.is_shown(cx) || view.given_up == Some((open.host, text.0)) {
            return None;
        }
        let wanted = view.wanted(text)?;
        if open.in_parts {
            // One question at a time. The panel says later whether there is one.
            let is_new = view.panel.read(cx).text_of_parts() != Some(text);
            let is_free = is_new || !view.rendering.is_running();
            let can_ask = is_free && !view.rendering.waits();
            return can_ask.then_some((wanted, RenderReason::Update));
        }
        let reason = view.rendering.reason(wanted)?;
        Some((wanted, reason))
    }

    fn ask_for_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.is_none() || !self.is_shown(cx) {
            return;
        }
        if self.is_read_only() {
            self.lose_view(strings::NOW_READ_ONLY, cx);
            return;
        }
        self.learn_if_needed(window, cx);
        if self.must_open_view(cx) {
            let Some(mode) = self.view.as_ref().map(|view| view.mode) else {
                return;
            };
            if let Err(error) = self.open_view(mode, window, cx) {
                self.lose_view(&error, cx);
                return;
            }
        }
        let Some((wanted, reason)) = self.wanted_view(cx) else {
            return;
        };
        let Some(view) = &mut self.view else {
            return;
        };
        let Some(open) = &view.open else {
            return;
        };
        let (id, host, in_parts) = (open.id, open.host, open.in_parts);
        if in_parts {
            self.ask_for_part((id, host), wanted, cx);
            return;
        }
        let is_running = view.rendering.is_running();
        let buffer = &self.buffer;
        let started = self.tools.update(cx, |tools, cx| {
            tools.start_view(id, reason, wanted.size, is_running, buffer, cx)
        });
        match view.rendering.begin(wanted, started) {
            None => {}
            // The plugin is off now.
            Some(error @ PluginError::NoRenderer { .. }) => self.lose_view(&error.to_string(), cx),
            Some(error) => self.fail_view(&error, host, cx),
        }
    }

    /// Asks for what the parts that the view shows lack.
    fn ask_for_part(&mut self, (id, host): (ViewId, u64), wanted: Asked, cx: &mut Context<Self>) {
        let text = self.content_key();
        let Some(panel) = self.view.as_ref().map(|view| view.panel.clone()) else {
            return;
        };
        if panel.read(cx).text_of_parts() != Some(text) {
            let changes = self.buffer.take_changes();
            let length = self.buffer.len();
            panel.update(cx, |panel, cx| {
                panel.follow_text(text, changes, length, cx);
            });
            self.mark_view(cx);
        }
        let Some(ask) = panel.update(cx, |panel, _| panel.next_question()) else {
            return;
        };
        let Some(view) = &mut self.view else {
            return;
        };
        let is_running = view.rendering.is_running();
        let buffer = &self.buffer;
        let started = self.tools.update(cx, |tools, cx| {
            tools.start_part(id, &ask, wanted.size, is_running, buffer, cx)
        });
        match view.rendering.begin(wanted, started) {
            None => {}
            // The plugin is off now.
            Some(error @ PluginError::NoRenderer { .. }) => self.lose_view(&error.to_string(), cx),
            Some(error) => self.fail_view(&error, host, cx),
        }
    }

    /// Closes the view because nothing can show it any more.
    fn lose_view(&mut self, error: &str, cx: &mut Context<Self>) {
        let mode = self
            .view
            .as_ref()
            .map_or(strings::VIEW, |view| name(view.mode));
        self.close_view(cx);
        self.report(strings::view_closed(&mode, &error), cx);
    }

    /// Says in the view why its renderer failed. The text stays usable.
    fn fail_view(&mut self, error: &PluginError, host: u64, cx: &mut Context<Self>) {
        let document = self.content_key().0;
        if let Some(view) = &mut self.view {
            view.rendering.problem = Some(strings::the_renderer_failed(error).into());
            if error.stopped_plugin() {
                // Each try would start the plugin anew, until it is disabled.
                view.given_up = Some((host, document));
            }
            view.panel.update(cx, |panel, _| panel.fail_parts());
        }
        self.mark_view(cx);
    }

    /// Follows the ends of renders. The plugins may be free now.
    pub(super) fn take_rendered(&mut self, rendered: &[Rendered], cx: &mut Context<Self>) {
        let Some(view) = &mut self.view else {
            return;
        };
        view.rendering.go_on();
        let Some(open) = &view.open else {
            return;
        };
        let (id, host) = (open.id, open.host);
        let is_own = |end: &&Rendered| end.target == RenderTarget::View(id);
        for end in rendered.iter().filter(is_own) {
            let Some(view) = &mut self.view else {
                return;
            };
            if let Some(error) = view.rendering.end(end.result.as_ref()) {
                self.fail_view(error, host, cx);
            }
        }
        self.mark_view(cx);
    }

    /// Follows the answers about the parts of a document.
    pub(super) fn take_answered(&mut self, answered: Vec<Answered>, cx: &mut Context<Self>) {
        let Some(open) = self.view.as_ref().and_then(|view| view.open.as_ref()) else {
            return;
        };
        let (id, host) = (open.id, open.host);
        for end in answered.into_iter().filter(|end| end.view == id) {
            let text = (self.content_key().0, end.revision);
            let Some(view) = &mut self.view else {
                return;
            };
            let (answer, result) = match end.result {
                None => (None, None),
                Some(Ok(answer)) => (Some(answer), Some(Ok(()))),
                Some(Err(error)) => (None, Some(Err(error))),
            };
            if let Some(error) = view.rendering.end(result.as_ref()) {
                self.fail_view(error, host, cx);
                continue;
            }
            view.panel.update(cx, |panel, cx| {
                if let Some(answer) = answer.filter(|_| panel.text_of_parts() == Some(text)) {
                    panel.take_answer(answer, cx);
                }
            });
            // The next frame asks for what is still missing.
            cx.notify();
        }
        self.mark_view(cx);
    }

    /// Shows what the renderer says now: call it after each call of the host.
    pub(super) fn sync_view(&mut self, window: &Window, cx: &mut Context<Self>) {
        let document = self.content_key().0;
        let Some(view) = &mut self.view else {
            return;
        };
        let (Some(open), Some(bounds)) = (&mut view.open, view.bounds) else {
            return;
        };
        let tools = self.tools.read(cx);
        let is_own = tools.offer().is_some_and(|offer| offer.host == open.host);
        let host = tools.plugins.as_ref().filter(|_| is_own);
        let mut views = host.into_iter().flat_map(PluginHost::views);
        let Some(known) = views.find(|known| known.id == open.id) else {
            return;
        };
        let (renderer, styles, in_parts) =
            (known.renderer.clone(), known.styles.clone(), known.in_parts);
        let tree = known.tree.clone();
        let was_known = std::mem::replace(&mut open.is_known, known.is_known());
        if was_known && !open.is_known && !view.rendering.is_running() {
            // The plugin stopped, maybe before the first tree.
            view.rendering.lose();
        }
        if was_known && !open.is_known {
            view.panel.update(cx, |panel, _| panel.forget_parts());
        }
        if std::mem::replace(&mut open.in_parts, in_parts) != in_parts {
            // The new instance draws in the other way.
            view.rendering.lose();
        }
        if in_parts {
            let panel = view.panel.clone();
            let space = (f32::from(bounds.size.width), window.scale_factor());
            let folders = self.folders(&renderer, cx);
            panel.update(cx, |panel, cx| {
                panel.follow_look(&styles, &folders, space, cx);
            });
            self.mark_view(cx);
            // The next frame asks for what is missing.
            cx.notify();
            return;
        }
        let Some(tree) = tree else {
            // The next frame asks for one.
            cx.notify();
            return;
        };
        view.shown = tree.revision.map(|revision| (document, revision));
        let panel = view.panel.clone();
        let space = (f32::from(bounds.size.width), window.scale_factor());
        let folders = self.folders(&renderer, cx);
        panel.update(cx, |panel, cx| {
            panel.follow(Some(&tree), &styles, &folders, space, cx);
        });
        self.mark_view(cx);
    }

    /// Says on the view whether its tree is of an older text.
    pub(super) fn mark_view(&self, cx: &mut Context<Self>) {
        let Some(view) = &self.view else {
            return;
        };
        let is_old = || view.shown.is_some_and(|shown| shown != self.content_key());
        let outdated = view.panel.read(cx).has_old_parts();
        let outdated = outdated.unwrap_or_else(is_old);
        let problem = view.rendering.problem.clone();
        view.panel
            .update(cx, |panel, cx| panel.mark(outdated, problem, cx));
    }

    /// The view, which has the room that it gets.
    pub(super) fn view_element(&self, cx: &Context<Self>) -> Option<Div> {
        let view = self.view.as_ref()?;
        let editor = cx.entity();
        let place = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                editor.update(cx, |editor, cx| editor.view_painted(bounds, window, cx));
            },
        );
        let panel = view
            .panel
            .clone()
            .cached(StyleRefinement::default().size_full());
        let element = div().flex_1().min_w_0().min_h_0().relative();
        let element = element.when(view.mode == ViewMode::Split, |element| {
            element.border_l_1().border_color(color(Token::Line, cx))
        });
        let element = element.child(panel);
        Some(element.child(place.absolute().top_0().left_0().size_full()))
    }

    fn view_painted(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let has_preview = self.has_preview();
        if let Some(view) = &mut self.view {
            let before = view.bounds.replace(bounds);
            let in_parts = view.open.as_ref().is_some_and(|open| open.in_parts);
            if in_parts && before.map(|before| before.size.width) != Some(bounds.size.width) {
                // No plugin is asked for another width, but the images follow it.
                cx.defer_in(window, |editor, window, cx| editor.sync_view(window, cx));
            }
        }
        if has_preview {
            // The frame has no text that does this.
            self.note_frame(window);
            self.complete_colors(window, cx);
        }
        self.complete_view(window, cx);
    }

    /// The preview with the keys that scroll it. No key edits a text that is
    /// not there to see.
    pub(super) fn preview_area(&self, view: Div, cx: &mut Context<Self>) -> AnyElement {
        let area = div().flex_1().min_h_0().w_full().flex();
        let area = area
            .key_context("Preview")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::Arrow)
            .on_action(cx.listener(|editor, _: &Up, _, cx| editor.scroll_view(-STEP, cx)))
            .on_action(cx.listener(|editor, _: &Down, _, cx| editor.scroll_view(STEP, cx)))
            .on_action(cx.listener(|editor, _: &PageUp, _, cx| {
                editor.scroll_view(-editor.view_page(), cx);
            }))
            .on_action(cx.listener(|editor, _: &PageDown, _, cx| {
                editor.scroll_view(editor.view_page(), cx);
            }))
            .on_action(cx.listener(|editor, _: &Home, _, cx| editor.go_to_in_view(false, cx)))
            .on_action(cx.listener(|editor, _: &End, _, cx| editor.go_to_in_view(true, cx)));
        Self::with_commands(area, cx).child(view).into_any_element()
    }

    /// What Page Up and Page Down scroll: a little stays in view.
    fn view_page(&self) -> f32 {
        let view = self.view.as_ref();
        let height = view.and_then(|view| view.bounds).map(|b| b.size.height);
        (height.map_or(0., f32::from) - 2. * STEP).max(STEP)
    }

    fn scroll_view(&self, distance: f32, cx: &mut Context<Self>) {
        if let Some(view) = &self.view {
            let distance = px(distance);
            view.panel
                .update(cx, |panel, cx| panel.scroll_by(distance, cx));
        }
    }

    fn go_to_in_view(&self, is_end: bool, cx: &mut Context<Self>) {
        if let Some(view) = &self.view {
            view.panel.update(cx, |panel, cx| panel.go_to(is_end, cx));
        }
    }

    /// How many trees the renderer drew for the parts that the view shows and the most
    /// screens of them that a frame laid out, since the last call. For the smoke driver;
    /// none for a view without parts.
    pub fn take_view_work(&self, cx: &mut App) -> Option<(usize, f32)> {
        let panel = self.view.as_ref()?.panel.clone();
        let work = panel.update(cx, |panel, _| panel.take_work())?;
        Some((work.trees, work.screens))
    }

    /// The texts of the view that the last frame painted and where it is, for
    /// the smoke driver; none without a view.
    pub fn painted_view(&self, cx: &App) -> Option<(Bounds<Pixels>, Vec<PaintedText>)> {
        let view = self.view.as_ref()?;
        Some((view.bounds?, view.panel.read(cx).painted()))
    }
}

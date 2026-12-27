//! The palette: all commands of Pleat and of the plugins in one list, which
//! typing narrows (R-030, plan increment 12d).

use std::ops::Range;

use gpui::{
    Action, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Pixels, Point, ScrollHandle, SharedString, UTF16Selection, WeakEntity, Window, canvas, div,
    prelude::*, px,
};
use pleat_config::{Shortcut, Token};
use pleat_kernel::{Buffer, Selection};
use pleat_plugins::PluginHost;

use super::commands::{COMMANDS, OPEN_WORKSPACE, PALETTE, SAVE_WORKSPACE};
use super::shortcuts::Shortcuts;
use super::workspaces::Chosen;
use super::{
    AppClipboard, Backspace, Delete, Dismiss, Down, Editor, End, Home, Left, Newline, Paste, Right,
    ShowPalette, Up, quarantine,
};
use crate::log;
use crate::strings;
use crate::theme::color;

const WIDTH: Pixels = px(560.);
const TOP: Pixels = px(48.);
const LIST_HEIGHT: Pixels = px(336.);

/// What a line of the list runs.
pub enum Run {
    Action(Box<dyn Action>),
    /// The command of a plugin.
    Command(String),
    /// The text transform of a plugin.
    Transform(String),
    /// Opens or closes the panel or the custom surface of a plugin.
    Panel(String),
    /// Lets a disabled plugin run again.
    Enable {
        id: String,
        name: String,
    },
    /// Open the workspace `id`.
    OpenWorkspace {
        provider: String,
        id: String,
    },
    /// Save a new workspace with this provider. The query is its title.
    SaveWorkspace(String),
}

/// What the palette lists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Commands,
    Workspaces,
    /// The user types a title, which narrows nothing.
    Title,
}

impl Clone for Run {
    fn clone(&self) -> Self {
        match self {
            Self::Action(action) => Self::Action(action.boxed_clone()),
            Self::Command(id) => Self::Command(id.clone()),
            Self::Transform(id) => Self::Transform(id.clone()),
            Self::Panel(id) => Self::Panel(id.clone()),
            Self::Enable { id, name } => Self::Enable {
                id: id.clone(),
                name: name.clone(),
            },
            Self::OpenWorkspace { provider, id } => Self::OpenWorkspace {
                provider: provider.clone(),
                id: id.clone(),
            },
            Self::SaveWorkspace(provider) => Self::SaveWorkspace(provider.clone()),
        }
    }
}

/// A line of the list.
#[derive(Clone)]
pub struct Entry {
    title: SharedString,
    /// The plugin that has it.
    from: SharedString,
    keys: SharedString,
    run: Run,
}

impl Entry {
    /// One without a shortcut.
    pub fn new(title: String, from: SharedString, run: Run) -> Self {
        Self {
            title: title.into(),
            from,
            keys: SharedString::default(),
            run,
        }
    }
}

/// All commands: first those of Pleat.
fn entries(host: Option<&PluginHost>, shortcuts: &Shortcuts) -> Vec<Entry> {
    let keys = |id: &str| -> SharedString {
        let shortcut = shortcuts.of(id);
        shortcut.map_or_default(Shortcut::label).into()
    };
    let has_workspaces = host.is_some_and(|host| !host.workspace_providers().is_empty());
    let own = COMMANDS.iter().filter(|command| match command.id {
        PALETTE => false,
        OPEN_WORKSPACE | SAVE_WORKSPACE => has_workspaces,
        _ => true,
    });
    let own = own.map(|command| Entry {
        title: command.title.into(),
        from: SharedString::default(),
        keys: keys(command.id),
        run: Run::Action((command.action)()),
    });
    let plugin = |id: &str, title: &str, run| Entry {
        title: title.to_owned().into(),
        from: id.to_owned().into(),
        keys: keys(id),
        run,
    };
    let commands = host.map_or_default(PluginHost::commands).into_iter();
    let commands = commands.map(|c| plugin(&c.id, &c.title, Run::Command(c.id.clone())));
    let transforms = host.map_or_default(PluginHost::transforms).into_iter();
    let transforms = transforms.map(|t| plugin(&t.id, &t.title, Run::Transform(t.id.clone())));
    let surfaces = host.map_or_default(PluginHost::surfaces).into_iter();
    let surfaces = surfaces.map(|surface| {
        let title = strings::command::show_surface(&surface.title);
        plugin(&surface.id, &title, Run::Panel(surface.id.clone()))
    });
    let disabled = host.map_or_default(PluginHost::quarantined).into_iter();
    let disabled = disabled.map(|(id, name)| {
        let (id, name) = (id.to_owned(), name.to_owned());
        plugin(
            &id.clone(),
            &strings::command::enable(&name),
            Run::Enable { id, name },
        )
    });
    own.chain(commands)
        .chain(transforms)
        .chain(surfaces)
        .chain(disabled)
        .collect()
}

/// Whether `title` or `from` has each word of `query`, in any case.
fn matches(title: &str, from: &str, query: &str) -> bool {
    let text = format!("{title} {from}").to_lowercase();
    let query = query.to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

pub struct Palette {
    editor: WeakEntity<Editor>,
    kind: Kind,
    entries: Vec<Entry>,
    /// What the user typed.
    query: Buffer,
    /// The text that an input method is composing, as a byte range.
    marked: Option<Range<usize>>,
    /// The line that Enter runs, of the ones that match.
    selected: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Palette {
    fn new(editor: WeakEntity<Editor>, kind: Kind, entries: Vec<Entry>, cx: &App) -> Self {
        Self {
            editor,
            kind,
            entries,
            query: Buffer::new(),
            marked: None,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }

    fn matching(&self) -> Vec<&Entry> {
        let query = match self.kind {
            Kind::Title => String::new(),
            Kind::Commands | Kind::Workspaces => self.query.text(),
        };
        let entries = self.entries.iter();
        let entries = entries.filter(|entry| matches(&entry.title, &entry.from, &query));
        entries.collect()
    }

    /// The shortcut on the selected line, for the smoke driver.
    pub fn selected_keys(&self) -> SharedString {
        let matching = self.matching();
        let entry = matching.get(self.selected);
        entry.map_or_default(|entry| entry.keys.clone())
    }

    /// The titles that match, for the smoke driver, and the selected one.
    pub fn listed(&self) -> (Vec<String>, usize) {
        let entries = self.matching().into_iter();
        let titles = entries.map(|entry| entry.title.to_string());
        (titles.collect(), self.selected)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index.min(self.matching().len().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    /// Takes a new list. The same command stays selected, if it is there: Enter
    /// must not run another one than the user sees.
    fn refresh(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        let names = |entry: &Entry| (entry.title.clone(), entry.from.clone());
        let selected = self.matching().get(self.selected).map(|entry| names(entry));
        self.entries = entries;
        let mut matching = self.matching().into_iter();
        let same = matching.position(|entry| Some(names(entry)) == selected);
        self.select(same.unwrap_or(0), cx);
    }

    fn query_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        self.select(0, cx);
    }

    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Buffer),
    ) {
        self.marked = None;
        edit(&mut self.query);
        self.query_changed(window, cx);
    }

    fn move_caret(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        movement: impl FnOnce(&mut Buffer),
    ) {
        movement(&mut self.query);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn run(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.matching().get(index).map(|entry| entry.run.clone()) else {
            return;
        };
        let title = self.query.text().trim().to_owned();
        if self.kind == Kind::Title && title.is_empty() {
            return;
        }
        self.close(window, cx, |editor, window, cx| match run {
            Run::Action(action) => window.dispatch_action(action, cx),
            Run::Command(id) => editor.run_command(&id, window, cx),
            Run::Transform(id) => editor.run_transform(&id, window, cx),
            Run::Panel(id) => editor.toggle_panel(&id, window, cx),
            Run::Enable { id, name } => quarantine::enable(&id, &name, cx),
            Run::OpenWorkspace { provider, id } => cx.emit(Chosen::Open { provider, id }),
            Run::SaveWorkspace(provider) => cx.emit(Chosen::Save { provider, title }),
        });
    }

    /// Closes the palette, and then calls `then`, when the text has the focus.
    fn close(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) {
        let editor = self.editor.clone();
        // The editor drops this palette.
        window.defer(cx, move |window, cx| {
            let closed = editor.update(cx, |editor, cx| {
                if editor.close_palette(window, cx) {
                    then(editor, window, cx);
                }
            });
            // Without a window, there is nothing to close.
            closed.ok();
        });
    }

    /// Replaces a part of the query, which is one line.
    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        let start = range.start;
        if let Err(error) = self.query.replace(range, &text) {
            eprintln!("pleat: rejected edit: {error}");
            log::error("rejected an edit of the palette", &[]);
        }
        start..start + text.len()
    }

    fn range_of(&self, range: Option<Range<usize>>) -> Range<usize> {
        let to_bytes = |range: Range<usize>| {
            let start = self.query.utf16_to_offset(range.start);
            let end = self.query.utf16_to_offset(range.end);
            start.min(end)..end.max(start)
        };
        range
            .map(to_bytes)
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.query.selection().range())
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let convert = |offset| self.query.offset_to_utf16(offset).unwrap_or(0);
        convert(range.start)..convert(range.end)
    }

    /// The line that shows the query, which takes the text input.
    fn input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let text = self.query.text();
        let (before, after) = text.split_at(self.query.selection().head());
        let (palette, focus) = (cx.entity(), self.focus.clone());
        div()
            .relative()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .h(px(44.))
            .px(px(16.))
            .overflow_hidden()
            .border_b_1()
            .border_color(color(Token::Line, cx))
            .whitespace_nowrap()
            .child(SharedString::from(before.to_owned()))
            .child(
                div()
                    .flex_none()
                    .w(px(2.))
                    .h(px(18.))
                    .bg(color(Token::Accent, cx)),
            )
            .child(SharedString::from(after.to_owned()))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, palette), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    /// The commands that match.
    fn list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let [selection, muted] = [Token::Selection, Token::Muted].map(|token| color(token, cx));
        let line = |(index, entry): (usize, &Entry)| {
            div()
                .id(index)
                .flex()
                .flex_row()
                .gap(px(16.))
                .px(px(16.))
                .py(px(4.))
                .when(index == self.selected, |line| line.bg(selection))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(entry.title.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .child(entry.from.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(entry.keys.clone()),
                )
                .on_click(cx.listener(move |palette, _, window, cx| palette.run(index, window, cx)))
        };
        let lines: Vec<_> = self.matching().into_iter().enumerate().map(line).collect();
        let none = lines.is_empty();
        let nothing = match self.kind {
            Kind::Workspaces => strings::NO_WORKSPACE_MATCHES,
            Kind::Commands | Kind::Title => strings::NO_COMMAND_MATCHES,
        };
        div()
            .id("commands")
            .max_h(LIST_HEIGHT)
            .py(px(4.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(lines)
            .when(none, |list| {
                list.child(div().px(px(16.)).py(px(4.)).child(nothing))
            })
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shut = |palette: &Self, window: &mut Window, cx: &mut Context<Self>| {
            palette.close(window, cx, |_, _, _| {});
        };
        let palette = div()
            .key_context("Palette")
            .track_focus(&self.focus)
            .occlude()
            .w_full()
            .max_w(WIDTH)
            .flex()
            .flex_col()
            .bg(color(Token::Surface, cx))
            .border_1()
            .border_color(color(Token::Line, cx))
            .rounded(px(8.))
            .shadow_lg()
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &Up, _, cx| {
                this.select(this.selected.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.select(this.selected + 1, cx)))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                this.run(this.selected, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &Dismiss, window, cx| shut(this, window, cx)))
            .on_action(cx.listener(move |this, _: &ShowPalette, window, cx| {
                shut(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                this.edit(window, cx, |query| {
                    query.delete_backward();
                });
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                this.edit(window, cx, |query| {
                    query.delete_forward();
                });
            }))
            .on_action(cx.listener(|this, _: &Left, window, cx| {
                this.move_caret(window, cx, |query| query.move_left(false));
            }))
            .on_action(cx.listener(|this, _: &Right, window, cx| {
                this.move_caret(window, cx, |query| query.move_right(false));
            }))
            .on_action(cx.listener(|this, _: &Home, window, cx| {
                this.move_caret(window, cx, |query| query.move_line_start(false));
            }))
            .on_action(cx.listener(|this, _: &End, window, cx| {
                this.move_caret(window, cx, |query| query.move_line_end(false));
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                use pleat_kernel::Clipboard;
                let text = AppClipboard(cx).read_text().unwrap_or_default();
                this.replace_text_in_range(None, &text, window, cx);
            }))
            .on_mouse_down_out(cx.listener(move |this, _, window, cx| shut(this, window, cx)))
            .child(self.input(cx))
            .child(self.list(cx));
        div()
            .absolute()
            .top(TOP)
            .left_0()
            .w_full()
            .px(px(16.))
            .flex()
            .flex_row()
            .justify_center()
            .child(palette)
    }
}

impl EntityInputHandler for Palette {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_of(Some(range));
        actual.replace(self.to_utf16(&range));
        self.query.slice(range).ok()
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.query.selection().range()),
            reversed: false,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let end = self.range_of(Some(range)).end;
        self.move_caret(window, cx, |query| {
            query.set_selection(Selection::new(end, end)).ok();
        });
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.query.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.range_of(range), text);
        self.marked = None;
        self.query_changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.replace(self.range_of(range), text);
        self.marked = (!marked.is_empty()).then_some(marked);
        self.query_changed(window, cx);
    }

    /// The window of the input method opens below the query.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Editor {
    /// Ctrl+Shift+P: opens the palette over the text.
    pub(super) fn show_palette(
        &mut self,
        _: &ShowPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_list(Kind::Commands, self.palette_entries(cx), window, cx);
    }

    /// Opens the palette with other entries than the commands, too.
    pub(super) fn show_list(
        &mut self,
        kind: Kind,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_range = None;
        let editor = cx.weak_entity();
        let palette: Entity<Palette> = cx.new(|cx| Palette::new(editor, kind, entries, cx));
        window.focus(&palette.read(cx).focus.clone(), cx);
        self.palette = Some(palette);
        cx.notify();
    }

    /// Says whether it was open.
    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.palette.take().is_some();
        if open {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
        open
    }

    /// Lists what the plugins have now: call it after each call of the host.
    pub(super) fn sync_palette(&self, cx: &mut Context<Self>) {
        let palette = self.palette.as_ref();
        if let Some(palette) = palette.filter(|palette| palette.read(cx).kind == Kind::Commands) {
            let entries = self.palette_entries(cx);
            palette.update(cx, |palette, cx| {
                palette.refresh(entries, cx);
            });
        }
    }

    fn palette_entries(&self, cx: &App) -> Vec<Entry> {
        let tools = self.tools.read(cx);
        entries(tools.plugins.as_ref(), &tools.shortcuts)
    }

    /// The open palette, for the smoke driver.
    pub fn palette(&self) -> Option<&Entity<Palette>> {
        self.palette.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::{Shortcuts, entries, matches};

    #[test]
    fn each_word_of_the_query_is_in_the_title_or_the_identifier() {
        let found = |query| matches("Upper case selection", "example.upper.run", query);
        for query in ["", " ", "upper", "SEL case", "example run", "pper"] {
            assert!(found(query), "{query:?}");
        }
        for query in ["lower", "upper lower", "uper"] {
            assert!(!found(query), "{query:?}");
        }
    }

    #[test]
    fn without_plugins_it_lists_the_commands_of_pleat() {
        let settings = pleat_config::read(b"[keys]\n\"f2\" = \"pleat.redo\"\n\"ctrl+x\" = \"\"");
        let settings = settings.unwrap_or_else(|e| panic!("{e:?}")).settings;
        let entries = entries(None, &Shortcuts::new(&settings, Vec::new()));
        for (title, keys) in [("Save", "Ctrl+S"), ("Redo", "F2"), ("Cut", "")] {
            let entry = entries.iter().find(|entry| entry.title == title);
            assert_eq!(
                entry.map(|entry| entry.keys.as_ref()),
                Some(keys),
                "{title}"
            );
        }
        assert!(entries.iter().all(|entry| entry.from.is_empty()));
    }
}

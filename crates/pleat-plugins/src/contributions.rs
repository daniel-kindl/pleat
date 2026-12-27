//! What the plugins offer to the user: commands, text transforms and
//! highlighters (R-016). File types are in `file_types.rs`, panels and surfaces
//! in `surfaces.rs`.

use std::ops::Range;

use pleat_kernel::{Buffer, TextStorage};
use pleat_plugin_api::{
    Command as CommandInput, HighlightRequest, Transform as TransformInput, invoke,
};

use crate::call::{Document, Highlighting, Mark, Transaction};
use crate::{
    Command, DependencyProblem, Diagnostic, Highlighter, Mode, Plugin, PluginError, PluginHost,
    Problem, RenderReason, State, Transform, Trigger,
};

/// What a highlighter says about the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Highlights {
    /// The revision of the buffer that the ranges are for. The buffer has a
    /// newer one if an event that followed made a plugin edit it: the ranges
    /// are of no use then (R-036).
    pub revision: u64,
    /// What the highlighter was asked about.
    pub range: Range<usize>,
    /// The styled ranges, sorted. None is empty and no two overlap, and each
    /// begins and ends on a character boundary. The text between them has no
    /// style.
    pub spans: Vec<StyledRange>,
    /// Places before the part from which the highlighter can go on, sorted. One
    /// holds until the text changes before the end of what it has seen.
    pub marks: Vec<Mark>,
    /// The highlighter came nearer to the part, but it needs another call. There
    /// are no spans then, and the last of `marks` before the part is where it
    /// goes on.
    pub again: bool,
}

/// The size of an answer without spans, and of a span (section 7.7).
const HIGHLIGHT_SIZE: usize = 40;
const SPAN_SIZE: usize = 24;
/// The most bytes that a highlighter is asked about at once.
const MOST_HIGHLIGHTED: usize = 40_960;

/// How many bytes a highlighter is asked about at once: its answer must have
/// room for a span for each of them, and its fuel is limited.
fn most_highlighted(message_limit: usize) -> usize {
    let room = message_limit.saturating_sub(HIGHLIGHT_SIZE) / SPAN_SIZE;
    // At least one character, or a text would never end.
    room.clamp(4, MOST_HIGHLIGHTED)
}

/// A range of the document with a style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledRange {
    /// The bytes.
    pub range: Range<usize>,
    /// The index of the style in [`Highlighter::styles`].
    pub style: usize,
}

impl PluginHost {
    /// Whether a plugin that `trigger` starts is disabled because it failed
    /// too often.
    #[must_use]
    pub fn is_quarantined(&self, trigger: Trigger<'_>) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.answers(trigger) && self.quarantine.contains(&plugin.manifest.id))
    }

    /// The plugins that would run if they had not failed too often: their
    /// identifiers and names.
    #[must_use]
    pub fn quarantined(&self) -> Vec<(&str, &str)> {
        let runs = |plugin: &&Plugin| {
            let unusable = |diagnostic: &Diagnostic| {
                diagnostic.plugin == plugin.manifest.id
                    && matches!(
                        diagnostic.problem,
                        Problem::NotConfigured(_)
                            | Problem::Dependency(DependencyProblem::Duplicate)
                    )
            };
            plugin.mode != Mode::Disabled && !self.diagnostics.iter().any(unusable)
        };
        let plugins = self.plugins.iter().filter(runs);
        let plugins = plugins.map(|plugin| (&*plugin.manifest.id, &*plugin.manifest.name));
        plugins
            .filter(|(id, _)| self.quarantine.contains(id))
            .collect()
    }

    /// The commands that can run: the registered ones, and those that would
    /// start a plugin that has not started, as its manifest lists them.
    #[must_use]
    pub fn commands(&self) -> Vec<&Command> {
        let mut commands = Vec::new();
        for plugin in &self.plugins {
            match &plugin.state {
                State::Off | State::Starting | State::Stopping => {}
                State::Ready(_) | State::Failed(_) => {
                    let listed = plugin.manifest.commands.iter();
                    commands.extend(listed.filter(|c| plugin.answers(Trigger::Command(&c.id))));
                }
                State::Active(active) => commands.extend(&active.commands),
            }
        }
        commands
    }

    /// The identifier of the plugin that `id`, of a command or another
    /// contribution, begins with.
    #[must_use]
    pub fn plugin_of(&self, id: &str) -> Option<&str> {
        let plugins = self.plugins.iter().map(|plugin| &*plugin.manifest.id);
        let owns = |plugin: &&str| {
            let rest = id.strip_prefix(plugin);
            rest.is_some_and(|rest| rest.starts_with('.'))
        };
        plugins.filter(owns).max_by_key(|plugin| plugin.len())
    }

    /// Runs a command on the open document `buffer`, after it started the
    /// plugins that have the command as a trigger. All the edits of the
    /// command together are one undo step, and the selection keeps its place
    /// in the text.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if no plugin has the command, or if its plugin does
    /// not start, traps, exhausts a limit or returns an error. The command has
    /// then changed nothing, but a plugin that it started may have published
    /// an event, and one that received it may have edited the buffer.
    pub fn run_command(&mut self, command: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        let result = self.run_only_command(command, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`run_command`](Self::run_command) without the events that follow.
    fn run_only_command(&mut self, command: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        self.take_back_where(|active| active.commands.iter().any(|c| c.id == command));
        let failed = self.start_for(Trigger::Command(command));
        let handles = &self.handles;
        let mut active = self.plugins.iter_mut().enumerate();
        let Some((index, active)) = active.find_map(|(index, plugin)| {
            let active = plugin.active_mut()?;
            let registered = active.commands.iter().any(|c| c.id == command);
            registered.then_some((index, active))
        }) else {
            // Of the plugins that the command starts, the one whose
            // identifier the command begins with says why it is not there.
            let mut failed = failed.into_iter().filter(|(index, _)| {
                let plugin = &self.plugins[*index];
                let rest = command.strip_prefix(plugin.manifest.id.as_str());
                rest.is_some_and(|rest| rest.starts_with('.'))
                    && plugin.answers(Trigger::Command(command))
            });
            let unknown = || {
                let mut plugins = self.plugins.iter().map(|plugin| &plugin.manifest);
                let disabled = plugins.any(|manifest| {
                    manifest.commands.iter().any(|c| c.id == command)
                        && self.quarantine.contains(&manifest.id)
                });
                if disabled {
                    PluginError::Quarantined
                } else {
                    PluginError::UnknownCommand(command.to_owned())
                }
            };
            return Err(failed.next().map_or_else(unknown, |(_, error)| error));
        };
        let handle = *active.document.get_or_insert_with(|| handles.next());
        let document = Document::new(handle, buffer);
        let selection = buffer.selection();
        let input = CommandInput {
            document: handle,
            revision: document.revision(),
            anchor: selection.anchor() as u64,
            head: selection.head() as u64,
            command,
            arguments: "",
        };
        let input = input.write();
        let transaction = Transaction::on(document);
        let result = self.invoke(index, invoke::COMMAND, input, transaction, buffer);
        self.stop_quarantined();
        result.map(drop)
    }

    /// The text transforms that can run. Only a plugin that has started has
    /// any: no trigger names one.
    #[must_use]
    pub fn transforms(&self) -> Vec<&Transform> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.transforms).collect()
    }

    /// Runs a text transform on the selection of the open document `buffer`.
    /// Its edits are one undo step.
    ///
    /// # Errors
    ///
    /// A [`PluginError`]; the document is as it was.
    pub fn run_transform(&mut self, id: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        let result = self.run_only_transform(id, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`run_transform`](Self::run_transform) without the events that follow.
    fn run_only_transform(&mut self, id: &str, buffer: &mut Buffer) -> Result<(), PluginError> {
        self.take_back_where(|active| active.transforms.iter().any(|t| t.id == id));
        self.begin();
        self.settle();
        let handles = &self.handles;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((index, limit, active)) = plugins.find_map(|(index, plugin)| {
            let limit = plugin.limits.message;
            let active = plugin.active_mut()?;
            let registered = active.transforms.iter().any(|t| t.id == id);
            registered.then_some((index, limit, active))
        }) else {
            return Err(PluginError::UnknownTransform(id.to_owned()));
        };
        let selected = buffer.selection().range();
        // Before the text is copied.
        if TransformInput::EMPTY_SIZE + id.len() + selected.len() > limit {
            return Err(PluginError::SelectionTooLong(limit));
        }
        let handle = *active.document.get_or_insert_with(|| handles.next());
        let document = Document::new(handle, buffer);
        let input = TransformInput {
            document: handle,
            revision: document.revision(),
            start: selected.start as u64,
            transform: id,
            text: &buffer.storage().slice(selected),
        };
        let input = input.write();
        let transaction = Transaction::on(document);
        let result = self.invoke(index, invoke::TRANSFORM, input, transaction, buffer);
        self.stop_quarantined();
        result.map(drop)
    }

    /// The highlighters that can run. Only a plugin that has started has any;
    /// [`Trigger::Language`] starts the ones for a language.
    #[must_use]
    pub fn highlighters(&self) -> Vec<&Highlighter> {
        let active = self.plugins.iter().filter_map(Plugin::active);
        active.flat_map(|active| &active.highlighters).collect()
    }

    /// Asks a highlighter for the styles of `range` of the open document
    /// `buffer`, which is in `language`. An end of the range that is not in
    /// the text, or inside a character, moves back to the nearest place. A
    /// styled range may begin before `range` and end after it.
    ///
    /// # Errors
    ///
    /// A [`PluginError`].
    pub fn highlight(
        &mut self,
        id: &str,
        language: &str,
        range: Range<usize>,
        buffer: &mut Buffer,
    ) -> Result<Highlights, PluginError> {
        let result = self.only_highlight(id, language, range, buffer);
        self.deliver_events(buffer);
        result
    }

    /// [`highlight`](Self::highlight) without the events that follow.
    fn only_highlight(
        &mut self,
        id: &str,
        language: &str,
        range: Range<usize>,
        buffer: &mut Buffer,
    ) -> Result<Highlights, PluginError> {
        // As a render, which does not cancel a job either.
        self.free_for(RenderReason::Document, |active| {
            active.highlighters.iter().any(|h| h.id == id)
        })?;
        self.begin();
        let (index, input, transaction) =
            self.highlight_call((id, language), range, true, None, buffer)?;
        let result = self.invoke(index, invoke::HIGHLIGHT, input, transaction, buffer);
        self.stop_quarantined();
        result.map(|reply| reply.found)
    }

    /// The plugin of a highlighter, with the input and the transaction of a
    /// call for `range`. Unless the text `is_open`, its handle holds for this
    /// call alone. This is no action of the user, who may only type: a plugin
    /// that did not start anew does not try again.
    pub(crate) fn highlight_call(
        &mut self,
        (id, language): (&str, &str),
        range: Range<usize>,
        is_open: bool,
        mark: Option<Mark>,
        buffer: &Buffer,
    ) -> Result<(usize, Vec<u8>, Transaction), PluginError> {
        self.settle();
        let handles = &self.handles;
        let mut plugins = self.plugins.iter_mut().enumerate();
        let Some((plugin, styles, message, active)) = plugins.find_map(|(index, plugin)| {
            let message = plugin.limits.message;
            let active = plugin.active_mut()?;
            let mut highlighters = active.highlighters.iter();
            let highlighter = highlighters.find(|h| h.id == id)?;
            let knows = highlighter.languages.iter().any(|known| known == language);
            let styles = highlighter.styles.len();
            knows.then_some((index, styles, message, active))
        }) else {
            return Err(PluginError::UnknownHighlighter {
                id: id.to_owned(),
                language: language.to_owned(),
            });
        };
        let text = buffer.storage();
        let place = |offset: usize| {
            let mut offset = offset.min(text.len());
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let start = place(range.start);
        let end = range
            .end
            .min(start.saturating_add(most_highlighted(message)));
        let end = place(end).max(start);
        let handle = if is_open {
            *active.document.get_or_insert_with(|| handles.next())
        } else {
            handles.next()
        };
        let document = Document::new(handle, buffer);
        let input = HighlightRequest {
            document: handle,
            revision: document.revision(),
            start: start as u64,
            end: end as u64,
            highlighter: id,
            language,
        };
        let asked = Highlighting {
            plugin,
            styles,
            start,
            resumed: mark.filter(|mark| mark.offset <= start),
            has_kept: false,
        };
        let transaction = Transaction::on(document);
        let transaction = transaction.highlighting(asked, buffer.revision(), start..end);
        Ok((plugin, input.write(), transaction))
    }
}

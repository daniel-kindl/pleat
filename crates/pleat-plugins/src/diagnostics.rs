//! What went wrong with a plugin, as the caller and the user read it.

use std::fmt;

use pleat_plugin_api::Refusal;
use pleat_strings::plugins as strings;

use crate::running::MAX_EVENT_CALLS;
use crate::{DependencyProblem, Digest, Distrust, FilePattern, Limit, ViewMode};

/// The identifier or the name in quotes: the plugin gives it.
fn quoted(name: &str) -> String {
    format!("{name:?}")
}

/// Why a plugin could not load or run. Its call changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// The host refused the plugin before it ran any of its code.
    Refused(Refusal),
    /// The module is not valid WASM, or the module or library cannot load.
    Load(String),
    /// The module or library does not export this item with the type the ABI names.
    MissingExport(&'static str),
    /// The plugin trapped.
    Trap(String),
    /// The plugin exhausted this limit, so the host stopped it.
    Limit(Limit),
    /// The plugin returned an error.
    Failed {
        /// The status it returned.
        status: i32,
        /// The message it set; empty if it set none.
        message: String,
    },
    /// A plugin that it requires did not start.
    Dependency {
        /// The other plugin.
        id: String,
        /// Why that one did not start.
        reason: Box<Self>,
    },
    /// No plugin has registered this command.
    UnknownCommand(String),
    /// No plugin has registered this text transform.
    UnknownTransform(String),
    /// No plugin has registered this highlighter for this language.
    UnknownHighlighter {
        /// The highlighter.
        id: String,
        /// The language.
        language: String,
    },
    /// No plugin has a renderer for this language with this mode.
    NoRenderer {
        /// The language.
        language: String,
        /// The mode.
        mode: ViewMode,
    },
    /// The view is not open any more.
    ViewClosed,
    /// No plugin has registered this panel or surface.
    UnknownSurface(String),
    /// No plugin has registered this workspace provider.
    UnknownWorkspaceProvider(String),
    /// The plugin may not receive this workspace, so its code did not run.
    Input(Refusal),
    /// The selection is longer than the plugin can receive in one message of
    /// at most this many bytes.
    SelectionTooLong(usize),
    /// The plugin of the command is disabled because it failed too often.
    Quarantined,
    /// A background job of the plugin runs, and this call does not cancel it.
    Busy,
    /// The plugin's edits could not be made.
    Commit(Refusal),
    /// The output is not what the ABI allows: the JSON object of a service,
    /// the edit of a transform, the spans of a highlighter, a render tree, or
    /// the answer of a workspace provider.
    Output(Refusal),
}

impl PluginError {
    /// Whether the host stopped the plugin: it trapped or used up a limit,
    /// also with its output. That counts towards quarantine and makes a WASM
    /// plugin start anew, unlike an error that it returned.
    #[must_use]
    pub const fn stopped_plugin(&self) -> bool {
        matches!(self, Self::Trap(_) | Self::Limit(_))
    }

    /// What it is, in a word or two and without any text of the plugin, which
    /// can quote the document.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::Load(_) => "not loaded",
            Self::MissingExport(_) => "missing export",
            Self::Trap(_) => "trap",
            Self::Limit(Limit::Memory(_)) => "limit of memory",
            Self::Limit(Limit::TableElements(_)) => "limit of table elements",
            Self::Limit(Limit::Fuel(_)) => "limit of fuel",
            Self::Limit(Limit::Message(_)) => "limit of a message",
            Self::Failed { .. } => "error of the plugin",
            Self::Dependency { .. } => "dependency",
            Self::UnknownCommand(_) => "unknown command",
            Self::UnknownTransform(_) => "unknown transform",
            Self::UnknownHighlighter { .. } => "unknown highlighter",
            Self::NoRenderer { .. } => "no renderer",
            Self::ViewClosed => "view closed",
            Self::UnknownSurface(_) => "unknown surface",
            Self::UnknownWorkspaceProvider(_) => "unknown workspace provider",
            Self::Input(_) => "refused input",
            Self::SelectionTooLong(_) => "selection too long",
            Self::Quarantined => "disabled",
            Self::Busy => "busy",
            Self::Commit(_) => "refused edits",
            Self::Output(_) => "wrong output",
        }
    }

    /// The status of the ABI that says more, if there is one.
    #[must_use]
    pub const fn status(&self) -> Option<i32> {
        match self {
            Self::Failed { status, .. } => Some(*status),
            Self::Refused(refusal)
            | Self::Input(refusal)
            | Self::Commit(refusal)
            | Self::Output(refusal) => Some(refusal.status() as i32),
            _ => None,
        }
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Refused(refusal) => strings::refused(refusal),
            Self::Load(reason) => strings::not_loaded(reason),
            Self::MissingExport(name) => strings::missing_export(name),
            Self::Trap(reason) => strings::trapped(reason),
            Self::Limit(limit) => strings::over_limit(limit),
            Self::Failed { status, message } if message.is_empty() => {
                strings::returned_error(status)
            }
            Self::Failed { status, message } => strings::returned_error_with(status, message),
            Self::Dependency { id, reason } => strings::required_did_not_start(id, reason),
            Self::UnknownCommand(id) => strings::no_command(&quoted(id)),
            Self::UnknownTransform(id) => strings::no_transform(&quoted(id)),
            Self::UnknownHighlighter { id, language } => {
                strings::no_highlighter(&quoted(id), &quoted(language))
            }
            Self::NoRenderer { language, mode } => strings::no_renderer(&quoted(language), mode),
            Self::ViewClosed => strings::VIEW_CLOSED.to_owned(),
            Self::UnknownSurface(id) => strings::no_surface(&quoted(id)),
            Self::UnknownWorkspaceProvider(id) => strings::no_workspace_provider(&quoted(id)),
            Self::Input(refusal) => strings::no_workspace(refusal),
            Self::SelectionTooLong(limit) => strings::selection_too_long(limit),
            Self::Quarantined => strings::QUARANTINED.to_owned(),
            Self::Busy => strings::BUSY.to_owned(),
            Self::Output(refusal) => strings::wrong_output(refusal),
            Self::Commit(refusal) => strings::edits_not_made(refusal),
        };
        formatter.write_str(&text)
    }
}

impl std::error::Error for PluginError {}

/// Something about one plugin that the user should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// The plugin's identifier, or the name of its file if the manifest was
    /// refused.
    pub plugin: String,
    /// What happened.
    pub problem: Problem,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.plugin, self.problem)
    }
}

/// What a [`Diagnostic`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The manifest was refused, so the plugin does not load.
    Refused(Refusal),
    /// The file is not trusted, so the plugin does not load.
    Untrusted(Distrust),
    /// Configuration does not name it, so it does not run. The user can record
    /// this SHA-256 of its file.
    NotConfigured(Digest),
    /// It failed too often, so it is disabled until the user enables it
    /// again (R-022).
    Quarantined,
    /// Something is wrong with its dependencies.
    Dependency(DependencyProblem),
    /// It did not start. The next trigger tries again.
    Start(PluginError),
    /// The host stopped it in a call, and it did not start again. The next
    /// action of the user tries again.
    Restart(PluginError),
    /// It failed when it was told to stop. It is stopped all the same.
    Stop(PluginError),
    /// It failed on the event with this name.
    Event(String, PluginError),
    /// It did not get the event with this name, whose payload is longer than
    /// its message limit allows.
    EventTooLong(String),
    /// It failed when another plugin called the service with this name.
    Service(String, PluginError),
    /// Its background job with this name failed.
    Job(String, PluginError),
    /// Its highlighter with this identifier failed. Said once for each reason.
    Highlight(String, PluginError),
    /// Its renderer with this identifier failed. Said once for each reason.
    Render(String, PluginError),
    /// The render of its panel or surface with this identifier failed. Said
    /// once for each reason.
    Surface(String, PluginError),
    /// Its background job with this name did not end when it was cancelled, so
    /// the plugin starts anew, or no thread ran it to its end.
    JobLost(String),
    /// It published this event, but too many followed from one action, so
    /// Pleat dropped this one and the ones after it.
    TooManyEvents(String),
    /// Pleat does not use its file type for some files, because one of another
    /// plugin is for the same ones and comes first. Said once for each pattern.
    FileType {
        /// The file type.
        id: String,
        /// Which files.
        pattern: FilePattern,
        /// The file type that Pleat uses.
        used: String,
    },
    /// Pleat does not use its renderer for a language and a mode, because one
    /// of another plugin has them too and comes first. Said once for each.
    Renderer {
        /// The renderer.
        id: String,
        /// The language.
        language: String,
        /// The mode.
        mode: ViewMode,
        /// The renderer that Pleat uses.
        used: String,
    },
    /// It uses a host request that a later plugin API will not have. Said
    /// once each time the plugin starts.
    Deprecated {
        /// The request.
        request: &'static str,
        /// What the plugin should use.
        instead: &'static str,
        /// The first plugin API that says so, major and minor.
        since: (u64, u64),
    },
}

impl Problem {
    /// What it is, in a few words and without any text of the plugin.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::Untrusted(_) => "not trusted",
            Self::NotConfigured(_) => "not configured",
            Self::Quarantined => "disabled",
            Self::Dependency(_) => "dependency",
            Self::Start(_) => "did not start",
            Self::Restart(_) => "did not start again",
            Self::Stop(_) => "failed as it stopped",
            Self::Event(..) => "failed on an event",
            Self::EventTooLong(_) => "event too long",
            Self::Service(..) => "failed as a service",
            Self::Job(..) => "job failed",
            Self::Highlight(..) => "highlighter failed",
            Self::Render(..) => "renderer failed",
            Self::Surface(..) => "panel failed",
            Self::JobLost(_) => "job lost",
            Self::TooManyEvents(_) => "too many events",
            Self::FileType { .. } => "file type not used",
            Self::Renderer { .. } => "renderer not used",
            Self::Deprecated { .. } => "deprecated request",
        }
    }

    /// The error behind it, if there is one.
    #[must_use]
    pub const fn error(&self) -> Option<&PluginError> {
        match self {
            Self::Start(error)
            | Self::Restart(error)
            | Self::Stop(error)
            | Self::Event(_, error)
            | Self::Service(_, error)
            | Self::Job(_, error)
            | Self::Highlight(_, error)
            | Self::Render(_, error)
            | Self::Surface(_, error) => Some(error),
            _ => None,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Refused(refusal) => strings::refused(refusal),
            Self::Untrusted(reason) => strings::does_not_load(reason),
            Self::NotConfigured(digest) => strings::not_configured(digest),
            Self::Quarantined => strings::QUARANTINED.to_owned(),
            Self::Dependency(problem) => problem.to_string(),
            Self::Start(error) => strings::did_not_start(error),
            Self::Restart(error) => strings::did_not_start_again(error),
            Self::Stop(error) => strings::failed_to_stop(error),
            Self::Event(name, error) => strings::failed_on_event(&quoted(name), error),
            Self::Service(name, error) => strings::failed_as_service(&quoted(name), error),
            Self::Job(name, error) => strings::job_failed(&quoted(name), error),
            Self::Highlight(id, error) => strings::highlighter_failed(&quoted(id), error),
            Self::Surface(id, error) => strings::panel_failed(&quoted(id), error),
            Self::Render(id, error) => strings::renderer_failed(&quoted(id), error),
            Self::JobLost(name) => strings::job_lost(&quoted(name)),
            Self::EventTooLong(name) => strings::event_too_long(&quoted(name)),
            Self::TooManyEvents(name) => strings::too_many_events(&quoted(name), &MAX_EVENT_CALLS),
            Self::FileType { id, pattern, used } => strings::file_type_not_used(
                &quoted(id),
                &quoted(&pattern.to_string()),
                &quoted(used),
            ),
            Self::Renderer {
                id,
                language,
                mode,
                used,
            } => strings::renderer_not_used(&quoted(id), &quoted(language), mode, &quoted(used)),
            Self::Deprecated {
                request,
                instead,
                since: (major, minor),
            } => strings::deprecated(request, major, minor, instead),
        };
        formatter.write_str(&text)
    }
}

//! What went wrong with a plugin, as the caller and the user read it.

use std::fmt;

use pleat_plugin_api::Refusal;

use crate::running::MAX_EVENT_CALLS;
use crate::{DependencyProblem, Digest, Distrust, FilePattern, Limit, ViewMode};

/// What the user reads about a plugin in quarantine.
const QUARANTINED: &str = "the plugin is disabled because it failed 3 times in 10 minutes";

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
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(formatter, "the plugin was refused: {refusal}"),
            Self::Load(reason) => write!(formatter, "the plugin did not load: {reason}"),
            Self::MissingExport(name) => write!(
                formatter,
                "the plugin does not export `{name}` with the type of plugin ABI 1"
            ),
            Self::Trap(reason) => write!(formatter, "the plugin trapped: {reason}"),
            Self::Limit(limit) => {
                write!(formatter, "the plugin used more than its limit of {limit}")
            }
            Self::Failed { status, message } if message.is_empty() => {
                write!(formatter, "the plugin returned error {status}")
            }
            Self::Failed { status, message } => {
                write!(formatter, "the plugin returned error {status}: {message}")
            }
            Self::Dependency { id, reason } => {
                write!(formatter, "it requires {id}, which did not start: {reason}")
            }
            Self::UnknownCommand(id) => {
                write!(formatter, "no plugin has registered the command {id:?}")
            }
            Self::UnknownTransform(id) => {
                write!(formatter, "no plugin has registered the transform {id:?}")
            }
            Self::UnknownHighlighter { id, language } => write!(
                formatter,
                "no plugin has registered the highlighter {id:?} for {language:?}"
            ),
            Self::NoRenderer { language, mode } => {
                write!(formatter, "no plugin shows {language:?} as {mode}")
            }
            Self::ViewClosed => formatter.write_str("the view is closed"),
            Self::UnknownSurface(id) => {
                write!(formatter, "no plugin has registered the surface {id:?}")
            }
            Self::UnknownWorkspaceProvider(id) => write!(
                formatter,
                "no plugin has registered the workspace provider {id:?}"
            ),
            Self::Input(refusal) => {
                write!(formatter, "the plugin cannot get the workspace: {refusal}")
            }
            Self::SelectionTooLong(limit) => write!(
                formatter,
                "the selection does not fit in the plugin's message limit of {limit} bytes"
            ),
            Self::Quarantined => formatter.write_str(QUARANTINED),
            Self::Busy => formatter.write_str("a background job of the plugin runs"),
            Self::Output(refusal) => write!(formatter, "the plugin's output is wrong: {refusal}"),
            Self::Commit(refusal) => {
                write!(formatter, "the plugin's edits could not be made: {refusal}")
            }
        }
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

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => PluginError::Refused(refusal.clone()).fmt(formatter),
            Self::Untrusted(reason) => {
                write!(formatter, "the plugin does not load: {reason}")
            }
            Self::NotConfigured(digest) => write!(
                formatter,
                "the plugin does not run: pleat.toml has no table for it. \
                 The SHA-256 of its file is {digest}"
            ),
            Self::Quarantined => formatter.write_str(QUARANTINED),
            Self::Dependency(problem) => problem.fmt(formatter),
            Self::Start(error) => write!(formatter, "the plugin did not start: {error}"),
            Self::Restart(error) => {
                write!(
                    formatter,
                    "the plugin stopped and did not start again: {error}"
                )
            }
            Self::Stop(error) => write!(formatter, "the plugin failed as it stopped: {error}"),
            Self::Event(name, error) => {
                write!(
                    formatter,
                    "the plugin failed on the event {name:?}: {error}"
                )
            }
            Self::Service(name, error) => {
                write!(
                    formatter,
                    "the plugin failed as the service {name:?}: {error}"
                )
            }
            Self::Job(name, error) => {
                write!(formatter, "the job {name:?} of the plugin failed: {error}")
            }
            Self::Highlight(id, error) => {
                write!(formatter, "the highlighter {id:?} failed: {error}")
            }
            Self::Surface(id, error) => write!(formatter, "the panel {id:?} failed: {error}"),
            Self::Render(id, error) => write!(formatter, "the renderer {id:?} failed: {error}"),
            Self::JobLost(name) => write!(
                formatter,
                "Pleat lost the job {name:?}: it did not end when it was cancelled, or \
                 no thread ran it to its end"
            ),
            Self::EventTooLong(name) => write!(
                formatter,
                "the plugin did not get the event {name:?}, which is longer than its messages may be"
            ),
            Self::TooManyEvents(name) => write!(
                formatter,
                "Pleat dropped the event {name:?} and the ones after it: more than \
                 {MAX_EVENT_CALLS} event calls followed from one action"
            ),
            Self::FileType { id, pattern, used } => write!(
                formatter,
                "Pleat does not use its file type {id:?} for {:?}: {used:?} of another \
                 plugin is for the same files",
                pattern.to_string()
            ),
            Self::Renderer {
                id,
                language,
                mode,
                used,
            } => write!(
                formatter,
                "Pleat does not use its renderer {id:?} for {language:?} as {mode}: {used:?} \
                 of another plugin is for the same documents"
            ),
            Self::Deprecated {
                request,
                instead,
                since: (major, minor),
            } => write!(
                formatter,
                "the plugin uses `{request}`, which is deprecated since plugin API \
                 {major}.{minor}: use `{instead}`"
            ),
        }
    }
}

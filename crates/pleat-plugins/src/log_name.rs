//! What the log calls an error or a problem of a plugin. The user does not read
//! these names, so they are not in the table of texts.

use crate::{Limit, PluginError, Problem};

impl PluginError {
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
            Self::ActionTooLong(_) => "texts of a panel too long",
            Self::Quarantined => "disabled",
            Self::Busy => "busy",
            Self::Commit(_) => "refused edits",
            Self::Output(_) => "wrong output",
        }
    }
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
}

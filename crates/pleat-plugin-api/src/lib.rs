//! The plugin ABI v1 as Rust types (`docs/abi/v1.md`, plan increment 9; spec
//! R-013, R-021): status codes, limits, request and invocation kinds, and the
//! binary records. The document is normative.
//!
//! The crate depends on no other, so neither the WASM runtime nor the editor
//! comes with it. Every read is checked: a malformed record is refused with
//! the status that the document names and is never read past its end.

// The part of the table of UI strings (R-039a) for the reasons of this crate.
// It is built in from `pleat-strings`, as this crate may have no dependency.
#[macro_use]
#[path = "../../pleat-strings/src/texts.rs"]
mod texts;
#[path = "../../pleat-strings/src/plugin_api.rs"]
mod strings;

mod record;
mod status;

pub use record::{
    Command, Edit, EditResult, Highlight, HighlightRequest, HighlightSpan, ImageFolder, Items,
    NodeKind, Range, Record, RenderNode, RenderTree, Replacement, TextChunk, TextStyle, Transform,
    edit_text_size, is_image_path, read_items, tree_text_size, write_batch,
};
pub use status::{Refusal, Status};

/// The ABI version.
pub const ABI_VERSION: u16 = 1;
/// The plugin API version, major and minor.
pub const API_VERSION: (u64, u64) = (0, 4);

/// The default limit of a message, in bytes (section 6).
pub const MESSAGE_LIMIT: usize = 1_000_000;
/// The most bytes of an identifier.
pub const MAX_ID_LENGTH: usize = 128;
/// The most bytes of an error message.
pub const MAX_ERROR_LENGTH: usize = 4_096;
/// The most bytes of a log message; the host cuts a longer one.
pub const MAX_LOG_LENGTH: usize = 4_096;
/// The most items in a batch.
pub const MAX_BATCH_COUNT: usize = 4_096;
/// The most replacements in one edit.
pub const MAX_EDIT_ENTRIES: usize = 4_096;
/// The most styles that a highlighter, a panel or a surface registers.
pub const MAX_STYLES: usize = 256;
/// The most extensions, and the most file names, of one file type.
pub const MAX_FILE_PATTERNS: usize = 256;
/// The most bytes of one of them.
pub const MAX_FILE_PATTERN_LENGTH: usize = 128;
/// The most tokens in one theme.
pub const MAX_THEME_TOKENS: usize = 1_024;
/// The most languages of one renderer.
pub const MAX_RENDERER_LANGUAGES: usize = 256;
/// The most workspaces in one list of a provider.
pub const MAX_WORKSPACES: usize = 4_096;
/// The most roots of one workspace.
pub const MAX_WORKSPACE_ROOTS: usize = 256;
/// The most marks that one call of a highlighter keeps.
pub const MAX_MARKS: usize = 1_024;
/// The longest state of a mark, in bytes.
pub const MAX_MARK_STATE: usize = 256;
/// The most parts of a document in one answer, and the most places in one
/// question (section 11.15).
pub const MAX_PARTS: usize = 1_024;
/// The most bytes of text in one part.
pub const MAX_PART_LENGTH: usize = 65_536;
/// The most bytes in the state of a part.
pub const MAX_PART_STATE: usize = 256;
/// The most names that a part defines, and the most that it uses.
pub const MAX_PART_NAMES: usize = 256;
/// The most bytes of such a name, and of its value.
pub const MAX_PART_NAME_LENGTH: usize = 4_096;
/// The most bytes that all names of a part and their values have in a render.
pub const MAX_RENDER_NAMES: usize = 262_144;
/// The most bytes of the private storage of a plugin.
pub const MAX_STORAGE: usize = 900_000;
/// The most bytes of one key in it.
pub const MAX_STORAGE_KEY: usize = 128;
/// The most entries in one answer about a folder.
pub const MAX_FOLDER_ENTRIES: usize = 4_096;
/// The input lines in one tree.
pub const MAX_INPUT_LINES: usize = 16;
/// The bytes of the text in an input line.
pub const MAX_INPUT_TEXT: usize = 4_096;
/// The most nodes in one render tree.
pub const MAX_RENDER_NODES: usize = 65_536;

/// The kinds of host requests (section 8.5).
pub mod request {
    /// Reads text of a document.
    pub const TEXT_READ: u32 = 0x0101;
    /// Changes documents.
    pub const EDIT: u32 = 0x0102;
    /// Replaces the trees of surfaces.
    pub const SURFACE_UPDATE: u32 = 0x0103;
    /// Adds a contribution.
    pub const REGISTER: u32 = 0x0201;
    /// Reads the plugin's own settings.
    pub const SETTINGS_GET: u32 = 0x0202;
    /// Finds a service.
    pub const SERVICE_FIND: u32 = 0x0203;
    /// Calls a service.
    pub const SERVICE_CALL: u32 = 0x0204;
    /// Subscribes to an event.
    pub const EVENT_SUBSCRIBE: u32 = 0x0205;
    /// Publishes an event.
    pub const EVENT_PUBLISH: u32 = 0x0206;
    /// Queues a background job.
    pub const JOB_SPAWN: u32 = 0x0207;
    /// Cancels a queued job.
    pub const JOB_CANCEL: u32 = 0x0208;
    /// Reads the plugin's private storage.
    pub const STORAGE_GET: u32 = 0x0209;
    /// Changes it.
    pub const STORAGE_SET: u32 = 0x020A;
    /// Lists the folders of the window.
    pub const WORKSPACE_ROOTS: u32 = 0x020B;
    /// Lists a folder in one of them.
    pub const FOLDER_READ: u32 = 0x020C;
    /// Reads a part of a file in one of them.
    pub const FILE_READ: u32 = 0x020D;
    /// Shows a file of one of them.
    pub const DOCUMENT_OPEN: u32 = 0x020E;
    /// Selects a range of the active document.
    pub const DOCUMENT_SELECT: u32 = 0x020F;
    /// Asks where a highlighter can go on.
    pub const HIGHLIGHT_RESUME: u32 = 0x0210;
    /// Keeps marks from which a highlighter can go on.
    pub const HIGHLIGHT_KEEP: u32 = 0x0211;
}

/// The kinds of invocations (section 8.6).
pub mod invoke {
    /// Runs a command.
    pub const COMMAND: u32 = 1;
    /// Delivers an event.
    pub const EVENT: u32 = 2;
    /// Calls a service.
    pub const SERVICE: u32 = 3;
    /// Highlights text.
    pub const HIGHLIGHT: u32 = 4;
    /// Transforms text.
    pub const TRANSFORM: u32 = 5;
    /// Renders a panel or a surface.
    pub const RENDER: u32 = 6;
    /// Runs a background job.
    pub const JOB: u32 = 7;
    /// Asks a provider for its workspaces.
    pub const WORKSPACE: u32 = 8;
    /// Tells a plugin that the user pressed a button in its panel.
    pub const ACTION: u32 = 9;
    /// Asks a renderer where the parts of a document are.
    pub const OUTLINE: u32 = 10;
}

#[cfg(test)]
mod tests {
    use super::{
        ABI_VERSION, API_VERSION, MAX_FILE_PATTERN_LENGTH, MAX_FILE_PATTERNS, MAX_FOLDER_ENTRIES,
        MAX_INPUT_LINES, MAX_INPUT_TEXT, MAX_MARK_STATE, MAX_MARKS, MAX_PART_LENGTH,
        MAX_PART_NAME_LENGTH, MAX_PART_NAMES, MAX_PART_STATE, MAX_PARTS, MAX_RENDER_NAMES,
        MAX_RENDERER_LANGUAGES, MAX_STORAGE, MAX_STORAGE_KEY, MAX_STYLES, MAX_THEME_TOKENS,
        MAX_WORKSPACE_ROOTS, MAX_WORKSPACES, invoke, request,
    };

    /// The C header has the same versions and limits.
    #[test]
    fn the_header_agrees() {
        let header = include_str!("../../../include/pleat_abi.h");
        for (name, value) in [
            ("ABI_VERSION", u64::from(ABI_VERSION)),
            ("API_VERSION_MAJOR", API_VERSION.0),
            ("API_VERSION_MINOR", API_VERSION.1),
            ("MAX_STYLES", MAX_STYLES as u64),
            ("MAX_THEME_TOKENS", MAX_THEME_TOKENS as u64),
            ("MAX_RENDERER_LANGUAGES", MAX_RENDERER_LANGUAGES as u64),
            ("MAX_WORKSPACES", MAX_WORKSPACES as u64),
            ("MAX_WORKSPACE_ROOTS", MAX_WORKSPACE_ROOTS as u64),
            ("MAX_MARKS", MAX_MARKS as u64),
            ("MAX_MARK_STATE", MAX_MARK_STATE as u64),
            ("MAX_PARTS", MAX_PARTS as u64),
            ("MAX_PART_LENGTH", MAX_PART_LENGTH as u64),
            ("MAX_PART_STATE", MAX_PART_STATE as u64),
            ("MAX_PART_NAMES", MAX_PART_NAMES as u64),
            ("MAX_PART_NAME_LENGTH", MAX_PART_NAME_LENGTH as u64),
            ("MAX_RENDER_NAMES", MAX_RENDER_NAMES as u64),
            ("MAX_STORAGE", MAX_STORAGE as u64),
            ("MAX_STORAGE_KEY", MAX_STORAGE_KEY as u64),
            ("MAX_FOLDER_ENTRIES", MAX_FOLDER_ENTRIES as u64),
            ("MAX_INPUT_LINES", MAX_INPUT_LINES as u64),
            ("MAX_INPUT_TEXT", MAX_INPUT_TEXT as u64),
            ("INVOKE_JOB", u64::from(invoke::JOB)),
            ("INVOKE_WORKSPACE", u64::from(invoke::WORKSPACE)),
            ("INVOKE_ACTION", u64::from(invoke::ACTION)),
            ("INVOKE_OUTLINE", u64::from(invoke::OUTLINE)),
            ("MAX_FILE_PATTERNS", MAX_FILE_PATTERNS as u64),
            ("MAX_FILE_PATTERN_LENGTH", MAX_FILE_PATTERN_LENGTH as u64),
        ] {
            let line = format!("#define PLEAT_{name} {value}u");
            assert!(header.lines().any(|found| found == line), "{line}");
        }
        for (name, kind) in [
            ("STORAGE_GET", request::STORAGE_GET),
            ("STORAGE_SET", request::STORAGE_SET),
            ("WORKSPACE_ROOTS", request::WORKSPACE_ROOTS),
            ("FOLDER_READ", request::FOLDER_READ),
            ("FILE_READ", request::FILE_READ),
            ("DOCUMENT_OPEN", request::DOCUMENT_OPEN),
            ("DOCUMENT_SELECT", request::DOCUMENT_SELECT),
            ("HIGHLIGHT_RESUME", request::HIGHLIGHT_RESUME),
            ("HIGHLIGHT_KEEP", request::HIGHLIGHT_KEEP),
        ] {
            let line = format!("#define PLEAT_REQUEST_{name} {kind:#06x}u");
            assert!(header.lines().any(|found| found == line), "{line}");
        }
    }
}

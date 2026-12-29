//! The SDK for Pleat plugins in Rust (`docs/abi/v1.md`; plan increment 11d;
//! spec R-023). The same plugin builds as a WASM module, for the target
//! `wasm32-unknown-unknown`, and as a native library.
//!
//! A plugin is a crate of the type `cdylib` with a type that implements
//! [`Plugin`], which [`plugin!`] exports:
//!
//! ```
//! use pleat_plugin_sdk::{Command, Edit, Error, Host, Plugin, Replacement};
//!
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     fn activate(host: &Host) -> Result<Self, Error> {
//!         host.register_command("example.hello.run", "Say hello")?;
//!         Ok(Self)
//!     }
//!
//!     fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
//!         host.edit(&Edit {
//!             document: command.document,
//!             base_revision: command.revision,
//!             replacements: vec![Replacement {
//!                 start: command.head,
//!                 end: command.head,
//!                 text: "Hello",
//!             }],
//!         })?;
//!         Ok(())
//!     }
//! }
//!
//! # const MANIFEST: &str = r#"
//! {
//!   "id": "example.hello",
//!   "name": "Hello",
//!   "version": "0.1.0",
//!   "api": "0.4",
//!   "abi": 1,
//!   "kind": "wasm",
//!   "capabilities": ["document.edit", "commands.register"],
//!   "activation": ["on_command:example.hello.run"]
//! }
//! # "#;
//! # #[cfg(any())]
//! pleat_plugin_sdk::plugin!(Hello, include_str!("../plugin.json"));
//! # fn main() {}
//! ```
//!
//! The complete example is in `examples/rust-plugin`.
//!
//! # Extension points
//!
//! Plugin API 0.4 has commands with an optional shortcut, highlighters, text
//! transforms, file types, renderers for previews, themes, workspace providers,
//! panels, surfaces, services, events and background jobs. Each has a method of [`Host`], and
//! what the plugin has to answer is a method of [`Plugin`]. A panel can have
//! buttons: see [`Node::button`].
//!
//! A plugin reads its settings with [`Host::setting`].
//!
//! A call that takes long keeps the user waiting. Do such work in a job: see
//! [`Host::spawn_job`].
//!
//! A WASM plugin forgets what it has when Pleat closes or stops it. It keeps
//! values with [`Host::store`].
//!
//! It reads the folders that the user opened with [`Host::roots`] and
//! [`Host::read_folder`].
//!
//! Not planned for the first release: rendered editing inside the text.
//!
//! # Panics
//!
//! A panic ends the call in which it happens, and none of its effects happen.
//! It can leave the plugin half changed. Pleat starts a WASM plugin anew then,
//! also after it used up a limit: `activate` runs again, in a new instance
//! that knows nothing of the old one, and `deactivate` does not run. A native
//! library cannot start anew, so every later call fails until Pleat starts
//! again; one that is built with `panic = "abort"` ends Pleat instead.

// The part of the table of UI strings (R-039a) for the texts of this crate. It
// is built in from `pleat-strings`, as this crate may depend on the plugin API
// alone.
#[macro_use]
#[path = "../../pleat-strings/src/texts.rs"]
mod texts;
#[path = "../../pleat-strings/src/plugin_sdk.rs"]
mod strings;

mod binding;
mod export;
mod host;
mod json;
mod message;
mod tree;

pub use host::{
    Appearance, Entry, EntryKind, FileType, Host, Level, Listing, Mark, Renderer, Resumed, Root,
    Service, Setting, Side, Text, TextPlace, Theme, View,
};
pub use json::{strings as json_of_texts, texts as texts_of_json};
pub use message::{
    Action, ActionKind, Event, FinishedJob, Job, Mode, Outline, Part, PartPlace, Reason, Render,
    RenderPart, RenderView, ServiceCall, Workspace, WorkspaceAction, WorkspaceAnswer,
    WorkspaceCall,
};
pub use pleat_plugin_api::{
    Command, Edit, EditResult, HighlightRequest, HighlightSpan, ImageFolder, Range,
    Refusal as Error, Replacement, Status, TextStyle, Transform, is_image_path,
};
pub use tree::Node;

/// A replacement in the text that a [`Transform`] has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The first byte to replace, as an offset in the document.
    pub start: u64,
    /// The byte after the last one.
    pub end: u64,
    /// The new text.
    pub text: String,
}

/// A plugin. [`plugin!`] exports it.
///
/// The host calls it from one thread at a time, but not always the same one.
/// The effects of a call count only if it succeeds.
pub trait Plugin: Send + Sized + 'static {
    /// Starts the plugin, which registers its contributions here. A later
    /// start makes a new one.
    ///
    /// # Errors
    ///
    /// The plugin does not start.
    fn activate(host: &Host) -> Result<Self, Error>;

    /// Runs a command that the plugin registered.
    ///
    /// # Errors
    ///
    /// The command fails, and none of its effects happen.
    fn command(&mut self, host: &Host, command: &Command) -> Result<(), Error> {
        let _ = (host, command);
        Err(missing(strings::COMMANDS))
    }

    /// Finds the styles of a part of a document for a highlighter that the
    /// plugin registered. The spans are sorted, not empty and do not
    /// overlap; one may reach outside the part that was asked for. A
    /// character must get the same style in whichever part it is.
    ///
    /// The part can be anywhere in a long document. A highlighter that has to
    /// know the text before it goes on from
    /// [`resume_highlight`](Host::resume_highlight) and leaves marks with
    /// [`keep_marks`](Host::keep_marks).
    ///
    /// # Errors
    ///
    /// The part keeps the styles it has.
    fn highlight(
        &mut self,
        host: &Host,
        request: &HighlightRequest,
    ) -> Result<Vec<HighlightSpan>, Error> {
        let _ = (host, request);
        Err(missing(strings::HIGHLIGHTERS))
    }

    /// Runs a text transform that the plugin registered on the selected text.
    /// The changes are sorted and do not overlap, and there are at most 4,096.
    /// Without any, the text stays as it is.
    ///
    /// # Errors
    ///
    /// The text stays as it is.
    fn transform(&mut self, host: &Host, transform: &Transform) -> Result<Vec<Change>, Error> {
        let _ = (host, transform);
        Err(missing(strings::TRANSFORMS))
    }

    /// Draws a panel or a surface that the plugin registered.
    ///
    /// # Errors
    ///
    /// It shows what it did before.
    fn render(&mut self, host: &Host, render: &Render) -> Result<Node, Error> {
        let _ = (host, render);
        Err(missing(strings::PANELS))
    }

    /// Says where the parts of a document are, for a renderer that draws it in
    /// [`parts`](Renderer::parts): 1 to 1,024 of them, which follow each other from
    /// `outline.start` on. The answer can end before the document does: Pleat then
    /// asks again from there. [`render`](Self::render) draws each part by itself.
    ///
    /// That a part is right depends on nothing but its state and the text that it has
    /// [`seen`](Part::seen). If several places are right for a cut, the rest of the
    /// question and the text after it can say which one it is.
    ///
    /// # Errors
    ///
    /// The view shows the message until the text changes.
    fn outline(&mut self, host: &Host, outline: &Outline) -> Result<Vec<Part>, Error> {
        let _ = (host, outline);
        Err(missing(strings::PARTS))
    }

    /// Hears that the user pressed a button in a panel of the plugin. It can do
    /// what a [`command`](Self::command) can, and normally shows a new tree with
    /// [`Host::update_surface`].
    ///
    /// # Errors
    ///
    /// Pleat says so, and none of the call's effects happen.
    fn action(&mut self, host: &Host, action: &Action) -> Result<(), Error> {
        let _ = (host, action);
        Err(missing(strings::BUTTONS))
    }

    /// Answers a call of a service that the plugin registered, with a JSON
    /// object.
    ///
    /// # Errors
    ///
    /// The caller gets [`Status::PluginFailed`] and at most 4,096 bytes of the
    /// message, and none of the call's effects happen. Pleat's diagnostic has
    /// the status.
    fn service(&mut self, host: &Host, call: &ServiceCall) -> Result<String, Error> {
        let _ = (host, call);
        Err(missing(strings::SERVICES))
    }

    /// Receives an event that the plugin subscribed to.
    ///
    /// # Errors
    ///
    /// Pleat reports it, and none of the call's effects happen.
    fn event(&mut self, host: &Host, event: &Event) -> Result<(), Error> {
        let _ = (host, event);
        Err(missing(strings::EVENTS))
    }

    /// Runs a job that the plugin spawned, on another thread than the windows',
    /// and answers with a JSON object. Pleat cancels it when it needs the
    /// plugin for the user, so ask [`Host::is_cancelled`] at least every few
    /// milliseconds. Its edits count only if the document has not changed
    /// since. It cannot use the services of other plugins yet.
    ///
    /// # Errors
    ///
    /// The job fails, and none of its effects happen. Pleat's diagnostic has
    /// the message.
    fn job(&mut self, host: &Host, job: &Job) -> Result<String, Error> {
        let _ = (host, job);
        Err(missing(strings::JOBS))
    }

    /// Hears that a job of the plugin has ended or was cancelled. It needs no
    /// subscription.
    ///
    /// # Errors
    ///
    /// Pleat reports it, and none of the call's effects happen.
    fn job_finished(&mut self, host: &Host, job: &FinishedJob) -> Result<(), Error> {
        let _ = (host, job);
        Ok(())
    }

    /// Answers for a workspace provider that the plugin registered. For a
    /// workspace that it does not have, the error is [`Status::NotFound`].
    ///
    /// # Errors
    ///
    /// Pleat says so, and none of the call's effects happen.
    fn workspace(&mut self, host: &Host, call: &WorkspaceCall) -> Result<WorkspaceAnswer, Error> {
        let _ = (host, call);
        Err(missing(strings::WORKSPACES))
    }

    /// Ends the plugin.
    ///
    /// # Errors
    ///
    /// Pleat reports it; the plugin ends all the same.
    fn deactivate(self, host: &Host) -> Result<(), Error> {
        let _ = host;
        Ok(())
    }
}

/// The error of a plugin that registered what it does not answer.
fn missing(what: &str) -> Error {
    Error::new(Status::Unsupported, strings::has_no(&what))
}

/// What the expansion of [`plugin!`] uses. Not a part of the SDK.
#[doc(hidden)]
pub mod private {
    #[cfg(not(target_family = "wasm"))]
    pub use crate::binding::{HostTable, PluginTable, enter};
    pub use crate::export::{Slot, blob, blob_size};
}

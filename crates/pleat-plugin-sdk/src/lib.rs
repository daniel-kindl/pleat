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
//!   "api": "0.1",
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
//! A panic ends the call in which it happens, and none of its effects happen.
//! It can leave the plugin half changed. Pleat starts a WASM plugin anew then,
//! also after it used up a limit: `activate` runs again, in a new instance
//! that knows nothing of the old one, and `deactivate` does not run. A native
//! library cannot start anew, so every later call fails until Pleat starts
//! again; one that is built with `panic = "abort"` ends Pleat instead.

mod binding;
mod export;
mod host;

pub use host::{Host, Text};
pub use pleat_plugin_api::{
    Command, Edit, EditResult, Range, Refusal as Error, Replacement, Status,
};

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
        Err(Error::new(
            Status::Unsupported,
            "the plugin has no commands".to_owned(),
        ))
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

/// What the expansion of [`plugin!`] uses. Not a part of the SDK.
#[doc(hidden)]
pub mod private {
    #[cfg(not(target_family = "wasm"))]
    pub use crate::binding::{HostTable, PluginTable, enter};
    pub use crate::export::{Slot, blob, blob_size};
}

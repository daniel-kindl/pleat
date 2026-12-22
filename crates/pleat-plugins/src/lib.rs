//! Plugin host of Pleat (plan increments 4c and 9; spec R-012, R-013, R-015,
//! R-020, R-021).
//!
//! Before any of a plugin's code loads, the host reads its [`Manifest`] from
//! the file and refuses one that is malformed or made for another version.
//! Then the plugin runs through the plugin ABI v1 (`docs/abi/v1.md`): it
//! registers its commands when it is activated, and a command reads and edits
//! the document through host requests. The edits of one call are staged, and
//! the host makes them as one undo step after the call succeeded, or not at
//! all.
//!
//! WASM plugins run in Wasmi behind an internal runtime trait, so another
//! runtime can replace it and no Wasmi type appears in this crate's public
//! interface. The Wasmi engine is created only when the first plugin loads.
//!
//! Not here yet: capability grants by configuration, the limits on fuel,
//! memory and tables, cancellation, and every request but `text_read`,
//! `edit` and `register` of a command (plan increments 10 and 11);
//! `deactivate` (9e).

mod call;
mod json;
mod manifest;
mod section;
mod wasm;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pleat_kernel::Buffer;
use pleat_plugin_api::{Command as CommandInput, invoke};

use call::{Call, Document, Transaction};
use wasm::WasmiRuntime;

pub use manifest::{Command, Dependency, Manifest, Service};
pub use pleat_plugin_api::{Refusal, Status};

/// Why a plugin could not load or run. The buffer is unchanged after each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// The host refused the plugin before it ran any of its code.
    Refused(Refusal),
    /// The module is not valid WASM, or cannot start.
    Load(String),
    /// The module does not export this item with the type the ABI names.
    MissingExport(&'static str),
    /// The plugin trapped.
    Trap(String),
    /// The plugin returned an error.
    Failed {
        /// The status it returned.
        status: i32,
        /// The message it set; empty if it set none.
        message: String,
    },
    /// The plugin is not loaded in this host.
    UnknownPlugin,
    /// The plugin has not registered this command.
    UnknownCommand(String),
    /// The plugin's edits could not be made.
    Commit(Refusal),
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
            Self::Failed { status, message } if message.is_empty() => {
                write!(formatter, "the plugin returned error {status}")
            }
            Self::Failed { status, message } => {
                write!(formatter, "the plugin returned error {status}: {message}")
            }
            Self::UnknownPlugin => formatter.write_str("the plugin is not loaded in this host"),
            Self::UnknownCommand(id) => {
                write!(
                    formatter,
                    "the plugin has not registered the command {id:?}"
                )
            }
            Self::Commit(refusal) => {
                write!(formatter, "the plugin's edits could not be made: {refusal}")
            }
        }
    }
}

impl std::error::Error for PluginError {}

/// Loads the code of plugins of one kind.
trait Runtime {
    /// Loads a plugin whose manifest was accepted. Runs none of its code.
    fn load(&mut self, file: &[u8]) -> Result<Box<dyn Program>, PluginError>;

    /// How many engines it has created.
    fn engines_created(&self) -> usize;
}

/// The loaded code of one plugin.
trait Program {
    /// Calls a function of the plugin. Gives the call back, and the status
    /// the function returned, or why it trapped.
    fn call(&mut self, function: Function, call: Call) -> (Option<Call>, Result<i32, String>);
}

/// The functions of a plugin that the host calls.
#[derive(Clone, Copy, Debug)]
enum Function {
    /// `activate`.
    Activate,
    /// `invoke` with this kind.
    Invoke(u32),
}

/// A loaded plugin, valid only in the host that loaded it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginId {
    host: u64,
    index: usize,
}

struct Plugin {
    manifest: Arc<Manifest>,
    program: Box<dyn Program>,
    commands: Vec<Command>,
    /// Its handle of the open document, once it received one.
    document: Option<u64>,
}

/// Loads plugins and runs their commands. It knows one open document, the
/// one of the editor window.
pub struct PluginHost {
    id: u64,
    wasm: Box<dyn Runtime>,
    plugins: Vec<Plugin>,
    /// The next handle. Each is used once, so a stale one never comes back
    /// and no plugin gets another one's.
    next_handle: u64,
}

impl fmt::Debug for PluginHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PluginHost")
            .field("id", &self.id)
            .field("engines_created", &self.engines_created())
            .field("plugins", &self.plugins.len())
            .finish_non_exhaustive()
    }
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

/// Gives each host its own id, so a [`PluginId`] from another one is
/// rejected.
static NEXT_HOST: AtomicU64 = AtomicU64::new(0);

impl PluginHost {
    /// A host without a WASM engine; the first [`load`](Self::load) creates
    /// it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: NEXT_HOST.fetch_add(1, Ordering::Relaxed),
            wasm: Box::new(WasmiRuntime::default()),
            plugins: Vec::new(),
            next_handle: 1,
        }
    }

    /// How many WASM engines this host has created: 0 before the first
    /// plugin loads, then 1 (R-013).
    #[must_use]
    pub fn engines_created(&self) -> usize {
        self.wasm.engines_created()
    }

    /// Loads the WASM plugin `file` and activates it, which registers its
    /// commands.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if the manifest is refused, if the module is
    /// invalid, imports or exports other things than the ABI names, or if
    /// its activation fails. The plugin is then not loaded.
    pub fn load(&mut self, file: &[u8]) -> Result<PluginId, PluginError> {
        // Before the engine and the module: a refused plugin loads nothing.
        let manifest = Manifest::from_wasm(file).map_err(PluginError::Refused)?;
        let mut plugin = Plugin {
            manifest: Arc::new(manifest),
            program: self.wasm.load(file)?,
            commands: Vec::new(),
            document: None,
        };
        let call = Call::new(
            next(&mut self.next_handle),
            Arc::clone(&plugin.manifest),
            Vec::new(),
            Vec::new(),
            None,
        );
        plugin.commands = plugin.run(Function::Activate, call)?.commands;
        self.plugins.push(plugin);
        Ok(PluginId {
            host: self.id,
            index: self.plugins.len() - 1,
        })
    }

    /// The commands that the plugin has registered.
    ///
    /// # Errors
    ///
    /// [`PluginError::UnknownPlugin`] if this host did not load the plugin.
    pub fn commands(&self, plugin: PluginId) -> Result<&[Command], PluginError> {
        if plugin.host != self.id {
            return Err(PluginError::UnknownPlugin);
        }
        let plugin = self.plugins.get(plugin.index);
        plugin
            .map(|plugin| plugin.commands.as_slice())
            .ok_or(PluginError::UnknownPlugin)
    }

    /// Runs a command of the plugin on the open document `buffer`. All its
    /// edits together are one undo step, and the selection keeps its place
    /// in the text.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if the plugin or the command is unknown, or if the
    /// plugin traps, exhausts a limit or returns an error. The buffer is then
    /// unchanged.
    pub fn run_command(
        &mut self,
        plugin: PluginId,
        command: &str,
        buffer: &mut Buffer,
    ) -> Result<(), PluginError> {
        if !self.commands(plugin)?.iter().any(|c| c.id == command) {
            return Err(PluginError::UnknownCommand(command.to_owned()));
        }
        let plugin = &mut self.plugins[plugin.index];
        let handle = *plugin
            .document
            .get_or_insert_with(|| next(&mut self.next_handle));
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
        let call = Call::new(
            next(&mut self.next_handle),
            Arc::clone(&plugin.manifest),
            plugin.commands.clone(),
            input.write(),
            Some(document),
        );
        let transaction = plugin.run(Function::Invoke(invoke::COMMAND), call)?;
        if let Some(document) = transaction.document {
            document.commit(buffer).map_err(PluginError::Commit)?;
        }
        plugin.commands.extend(transaction.commands);
        Ok(())
    }

    /// Tells the host that the open document closed or that another one took
    /// its place: the handles that plugins hold of it become stale.
    pub fn close_document(&mut self) {
        for plugin in &mut self.plugins {
            plugin.document = None;
        }
    }
}

impl Plugin {
    /// Runs one call and returns its staged effects if it succeeded.
    fn run(&mut self, function: Function, call: Call) -> Result<Transaction, PluginError> {
        let (call, result) = self.program.call(function, call);
        let status = result.map_err(PluginError::Trap)?;
        let Some(call) = call else {
            return Err(PluginError::Trap("the call was lost".to_owned()));
        };
        let exhausted = call.exhausted();
        let (transaction, message) = call.finish();
        if status != 0 || exhausted {
            return Err(PluginError::Failed {
                status,
                message: message.unwrap_or_default(),
            });
        }
        Ok(transaction)
    }
}

/// Takes the next handle.
const fn next(handle: &mut u64) -> u64 {
    let taken = *handle;
    *handle += 1;
    taken
}

#[cfg(test)]
#[path = "../samples/manifest_section.rs"]
mod manifest_section;
#[cfg(test)]
mod tests;

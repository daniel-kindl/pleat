//! The interface between the host and what runs the code of a plugin: Wasmi
//! for WASM, `pleat-native` for a library.

use std::sync::Arc;

use crate::call::Call;
use crate::{Limit, Limits, PluginError};

/// Compiles the code of plugins of one kind.
pub trait Runtime: Send {
    /// Compiles a plugin whose manifest was accepted. Runs none of its code.
    fn compile(&mut self, file: &[u8]) -> Result<Arc<dyn Code>, PluginError>;

    /// How many engines it has created.
    fn engines_created(&self) -> usize;

    /// How many stores it has created: one for each plugin it tried to load.
    fn stores_created(&self) -> usize;
}

/// The compiled code of one plugin, which every instance of it shares.
pub trait Code: Send + Sync {
    /// Creates an instance to run within `limits`. Runs none of its code.
    fn load(&self, limits: Limits) -> Result<Box<dyn Program>, PluginError>;
}

/// The loaded code of one plugin. A worker may run a call of it (section 8.2 of
/// the ABI document).
pub trait Program: Send {
    /// Calls a function of the plugin. Gives the call back, and the status
    /// the function returned, or why it did not return, and the fuel it used.
    fn call(&mut self, function: Function, call: Call) -> (Call, Result<i32, Stop>, u64);

    /// The bytes of its memory, if the host knows them.
    fn memory(&self) -> Option<u64>;
}

/// Why a plugin function did not return.
#[derive(Debug)]
pub enum Stop {
    /// It trapped.
    Trap(String),
    /// It exhausted a limit.
    Limit(Limit),
}

/// The functions of a plugin that the host calls.
#[derive(Clone, Copy, Debug)]
pub enum Function {
    /// `activate`.
    Activate,
    /// `invoke` with this kind.
    Invoke(u32),
    /// `deactivate`.
    Deactivate,
}

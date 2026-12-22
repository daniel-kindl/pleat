//! Plugin host of Pleat (plan increments 4c and 9; spec R-012, R-013, R-015,
//! R-020, R-048).
//!
//! WASM plugins run in Wasmi behind the internal [`Runtime`] trait, so
//! another runtime can replace it and no Wasmi type appears in this crate's
//! public interface. The Wasmi engine is created only when the first plugin
//! loads.
//!
//! Before any of a plugin's code loads, the host reads its [`Manifest`] from
//! the file and refuses one that is malformed or made for another version.
//!
//! # Prototype interface (unstable)
//!
//! This interface is throwaway: the plugin ABI v1 (`docs/abi/v1.md`) replaces
//! it in plan increment 9b. A plugin is one WASM core module that imports
//! nothing and exports:
//!
//! - `memory`: its linear memory;
//! - `alloc(len: i32) -> i32`: the offset where the host writes `len` bytes
//!   of input;
//! - `run(ptr: i32, len: i32) -> i64`: transforms the UTF-8 input at
//!   `[ptr, ptr + len)` and returns `(out_ptr << 32) | out_len`, both
//!   unsigned 32-bit, for the UTF-8 output.
//!
//! The host checks every offset and length against the memory and the output
//! for UTF-8, and changes the buffer only after the plugin has returned.
//! Plugins get no host functions and no WASI. The prototype sets no fuel,
//! memory or message limits; the sandbox limits of R-014 come with plan
//! increment 10.

mod json;
mod manifest;
mod section;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use pleat_kernel::Buffer;
use wasmi::{Engine, Instance, Memory, Module, Store, TypedFunc};

pub use manifest::{Command, Dependency, Manifest, Refusal, Service, Status};

/// Why a plugin could not load or run. The buffer is unchanged after each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// The host refused the plugin before it loaded any of its code.
    Refused(Refusal),
    /// The module is not valid WASM, imports something or does not start.
    Load(String),
    /// The module does not export this item with the prototype's type.
    MissingExport(&'static str),
    /// The plugin trapped.
    Trap(String),
    /// An offset or length lies outside the plugin's memory, or the input is
    /// longer than 32 bits can address.
    OutOfBounds,
    /// The output is not valid UTF-8.
    InvalidUtf8,
    /// The plugin is not loaded in this runtime.
    UnknownPlugin,
    /// The buffer rejected the edit.
    Edit(String),
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(formatter, "the plugin was refused: {refusal}"),
            Self::Load(reason) => write!(formatter, "the plugin did not load: {reason}"),
            Self::MissingExport(name) => write!(
                formatter,
                "the plugin does not export `{name}` with the prototype's type"
            ),
            Self::Trap(reason) => write!(formatter, "the plugin trapped: {reason}"),
            Self::OutOfBounds => {
                formatter.write_str("the plugin gave an offset outside its memory")
            }
            Self::InvalidUtf8 => formatter.write_str("the plugin output is not valid UTF-8"),
            Self::UnknownPlugin => formatter.write_str("the plugin is not loaded in this runtime"),
            Self::Edit(reason) => write!(formatter, "the buffer rejected the edit: {reason}"),
        }
    }
}

impl std::error::Error for PluginError {}

/// A loaded plugin, valid only in the runtime that loaded it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginId {
    runtime: u64,
    index: usize,
}

/// A plugin runtime: loads plugins and runs their text command.
pub trait Runtime {
    /// Loads a plugin from its binary module.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if the manifest is refused, or if the module is
    /// invalid, imports anything or lacks a prototype export.
    fn load(&mut self, wasm: &[u8]) -> Result<PluginId, PluginError>;

    /// Runs the plugin's text command on `input` and returns its output.
    ///
    /// # Errors
    ///
    /// A [`PluginError`] if the plugin is unknown, traps, gives an offset
    /// outside its memory or output that is not UTF-8.
    fn run_text(&mut self, plugin: PluginId, input: &str) -> Result<String, PluginError>;
}

/// Runs the plugin on the selected text and replaces the selection with its
/// output, as one undoable edit. The caret goes to the end of the output.
///
/// # Errors
///
/// A [`PluginError`] from the runtime; the buffer is then unchanged.
pub fn run_on_selection(
    buffer: &mut Buffer,
    runtime: &mut dyn Runtime,
    plugin: PluginId,
) -> Result<(), PluginError> {
    let range = buffer.selection().range();
    let input = buffer
        .slice(range.clone())
        .map_err(|error| PluginError::Edit(error.to_string()))?;
    let output = runtime.run_text(plugin, &input)?;
    buffer
        .replace(range, &output)
        .map_err(|error| PluginError::Edit(error.to_string()))
}

/// Gives each runtime its own id, so a [`PluginId`] from another runtime is
/// rejected.
static NEXT_RUNTIME: AtomicU64 = AtomicU64::new(0);

/// A loaded module with its own store.
struct Loaded {
    store: Store<()>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    run: TypedFunc<(i32, i32), i64>,
}

/// The Wasmi runtime.
pub struct WasmiRuntime {
    id: u64,
    engine: Option<Engine>,
    engines_created: usize,
    plugins: Vec<Loaded>,
}

impl fmt::Debug for WasmiRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WasmiRuntime")
            .field("id", &self.id)
            .field("engines_created", &self.engines_created)
            .field("plugins", &self.plugins.len())
            .finish_non_exhaustive()
    }
}

impl Default for WasmiRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl WasmiRuntime {
    /// A runtime without an engine; the first [`load`](Runtime::load)
    /// creates it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed),
            engine: None,
            engines_created: 0,
            plugins: Vec::new(),
        }
    }

    /// How many Wasmi engines this runtime has created: 0 before the first
    /// plugin loads, then 1 (R-013).
    #[must_use]
    pub const fn engines_created(&self) -> usize {
        self.engines_created
    }

    fn engine(&mut self) -> Engine {
        if let Some(engine) = &self.engine {
            return engine.clone();
        }
        let engine = Engine::default();
        self.engines_created += 1;
        self.engine = Some(engine.clone());
        engine
    }
}

impl Runtime for WasmiRuntime {
    fn load(&mut self, wasm: &[u8]) -> Result<PluginId, PluginError> {
        // Before the engine and the module: a refused plugin loads nothing.
        Manifest::from_wasm(wasm).map_err(PluginError::Refused)?;
        let engine = self.engine();
        let module =
            Module::new(&engine, wasm).map_err(|error| PluginError::Load(error.to_string()))?;
        if let Some(import) = module.imports().next() {
            return Err(PluginError::Load(format!(
                "imports `{}` `{}`, but plugins get no host functions",
                import.module(),
                import.name()
            )));
        }
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[])
            .map_err(|error| PluginError::Load(error.to_string()))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(PluginError::MissingExport("memory"))?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "alloc")
            .map_err(|_| PluginError::MissingExport("alloc"))?;
        let run = instance
            .get_typed_func::<(i32, i32), i64>(&store, "run")
            .map_err(|_| PluginError::MissingExport("run"))?;
        self.plugins.push(Loaded {
            store,
            memory,
            alloc,
            run,
        });
        Ok(PluginId {
            runtime: self.id,
            index: self.plugins.len() - 1,
        })
    }

    fn run_text(&mut self, plugin: PluginId, input: &str) -> Result<String, PluginError> {
        if plugin.runtime != self.id {
            return Err(PluginError::UnknownPlugin);
        }
        let loaded = self
            .plugins
            .get_mut(plugin.index)
            .ok_or(PluginError::UnknownPlugin)?;
        let len = i32::try_from(input.len()).map_err(|_| PluginError::OutOfBounds)?;
        let trap = |error: wasmi::Error| PluginError::Trap(error.to_string());
        let ptr = loaded.alloc.call(&mut loaded.store, len).map_err(trap)?;
        loaded
            .memory
            .write(&mut loaded.store, offset(ptr), input.as_bytes())
            .map_err(|_| PluginError::OutOfBounds)?;
        let packed = loaded
            .run
            .call(&mut loaded.store, (ptr, len))
            .map_err(trap)?
            .cast_unsigned();
        let (out_ptr, out_len) = unpack(packed);
        // Checked before the allocation, so a huge length allocates nothing.
        let end = out_ptr
            .checked_add(out_len)
            .filter(|&end| end <= loaded.memory.data_size(&loaded.store))
            .ok_or(PluginError::OutOfBounds)?;
        let mut output = vec![0; end - out_ptr];
        loaded
            .memory
            .read(&loaded.store, out_ptr, &mut output)
            .map_err(|_| PluginError::OutOfBounds)?;
        String::from_utf8(output).map_err(|_| PluginError::InvalidUtf8)
    }
}

/// A WASM `i32` offset as an unsigned memory offset.
fn offset(value: i32) -> usize {
    value.cast_unsigned() as usize
}

/// Splits `(ptr << 32) | len` into the offset and the length.
fn unpack(packed: u64) -> (usize, usize) {
    let [p0, p1, p2, p3, l0, l1, l2, l3] = packed.to_be_bytes();
    (
        u32::from_be_bytes([p0, p1, p2, p3]) as usize,
        u32::from_be_bytes([l0, l1, l2, l3]) as usize,
    )
}

#[cfg(test)]
#[path = "../samples/manifest_section.rs"]
mod manifest_section;
#[cfg(test)]
mod tests;

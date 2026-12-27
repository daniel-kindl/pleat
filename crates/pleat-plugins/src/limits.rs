//! The resource limits of a plugin (spec R-014; `docs/abi/v1.md`, sections
//! 8.6 and 10).

use std::fmt;

use pleat_plugin_api::MESSAGE_LIMIT;
use pleat_strings::plugins as strings;

/// How much a plugin may use. `Default` gives the limits of the spec. Only
/// `message` holds for a native plugin: the host cannot stop its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The bytes of its linear memory.
    pub memory: usize,
    /// The elements of all its tables together.
    pub table_elements: usize,
    /// The fuel of one interactive call: about one unit for each WASM
    /// instruction, and some for the work that the host does for it.
    pub fuel: u64,
    /// The fuel of one background job or one render.
    pub background_fuel: u64,
    /// The bytes of one message to or from the host.
    pub message: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 64_000_000,
            table_elements: 4_096,
            fuel: 10_000_000,
            background_fuel: 1_000_000_000,
            message: MESSAGE_LIMIT,
        }
    }
}

/// A limit that a plugin exhausted, with its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// [`Limits::memory`].
    Memory(usize),
    /// [`Limits::table_elements`].
    TableElements(usize),
    /// [`Limits::fuel`].
    Fuel(u64),
    /// [`Limits::message`].
    Message(usize),
}

impl fmt::Display for Limit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&match self {
            Self::Memory(bytes) => strings::bytes_of_memory(bytes),
            Self::TableElements(count) => strings::table_elements(count),
            Self::Fuel(units) => strings::units_of_fuel(units),
            Self::Message(bytes) => strings::bytes_of_a_message(bytes),
        })
    }
}

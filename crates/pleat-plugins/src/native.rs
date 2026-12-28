//! The native adapter (`docs/abi/v1.md`, section 9): it answers the host
//! functions of a plugin's library with the running [`Call`], as the WASM
//! adapter does. The unsafe code is in `pleat-native`.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use pleat_native::{ENTRY_SYMBOL, Host, LoadError, Output, Plugin};
use pleat_plugin_api::{Refusal, Status};
use pleat_strings::plugins as strings;

use crate::PluginError;
use crate::call::{Answer, Call, stale_call};
use crate::runtime::{Function, Program, Stop};

/// Loads the library `file`, which held the trusted bytes `checked`.
pub fn load(file: &Path, checked: &[u8]) -> Result<Box<dyn Program>, PluginError> {
    let plugin = Plugin::load(file, checked).map_err(|error| match error {
        LoadError::NoEntry => PluginError::MissingExport(ENTRY_SYMBOL),
        LoadError::Table(refusal) => PluginError::Refused(refusal),
        LoadError::Load(_) | LoadError::Entry(_) => PluginError::Load(error.to_string()),
    })?;
    Ok(Box::new(Loaded { plugin }))
}

struct Loaded {
    plugin: Plugin,
}

impl Program for Loaded {
    fn call(&mut self, function: Function, call: Call) -> (Call, Result<i32, Stop>, u64) {
        let handle = call.handle();
        // The host keeps an input within the message limit.
        let length = u32::try_from(call.input_length()).unwrap_or(u32::MAX);
        let running = Rc::new(Running(RefCell::new(Some(call))));
        let host: Rc<dyn Host> = Rc::<Running>::clone(&running);
        let status = match function {
            Function::Activate => self.plugin.activate(host, handle),
            Function::Deactivate => self.plugin.deactivate(host, handle),
            Function::Invoke(kind) => self.plugin.invoke(host, handle, kind, length),
        };
        let Some(call) = running.0.take() else {
            unreachable!("only this function takes the call");
        };
        // Native code is not metered.
        (call, Ok(status), 0)
    }

    fn memory(&self) -> Option<u64> {
        None
    }
}

/// The running call of one plugin; none outside one.
struct Running(RefCell<Option<Call>>);

impl Running {
    /// Runs `answer` on the call and gives the status for the plugin.
    fn answer<T>(&self, answer: impl FnOnce(&mut Call) -> Answer<T>) -> Result<T, i32> {
        // No host function runs inside another one, so nothing else has it.
        let mut call = self
            .0
            .try_borrow_mut()
            .map_err(|_| Status::Reentrant.code())?;
        let result = call.as_mut().ok_or_else(stale_call).and_then(answer);
        result.map_err(|refusal| refusal.status().code())
    }

    fn status(&self, answer: impl FnOnce(&mut Call) -> Answer<()>) -> i32 {
        self.answer(answer).err().unwrap_or(0)
    }
}

fn copy(bytes: &[u8], output: &mut Output<'_>) {
    let length = output.copy(bytes);
    output.report(length);
}

impl Host for Running {
    fn input_read(&self, call: u64, offset: u32, output: &mut Output<'_>) -> i32 {
        self.status(|running| {
            copy(running.input_read(call, offset as usize)?, output);
            Ok(())
        })
    }

    fn output_write(&self, call: u64, data: &[u8]) -> i32 {
        self.status(|running| running.output_write(call, data))
    }

    fn error_set(&self, call: u64, message: &[u8]) -> i32 {
        self.status(|running| running.error_set(call, message))
    }

    fn error_get(&self, call: u64, output: &mut Output<'_>) -> i32 {
        self.status(|running| {
            let message = running.error_get(call)?;
            output.report(message.len());
            if message.len() > output.capacity() {
                return Err(Refusal::new(
                    Status::BufferTooSmall,
                    strings::reason::MESSAGE_DOES_NOT_FIT.to_owned(),
                ));
            }
            output.copy(message.as_bytes());
            Ok(())
        })
    }

    fn is_cancelled(&self, call: u64) -> i32 {
        let cancelled = self.answer(|running| running.is_cancelled(call));
        cancelled.map_or_else(|status| status, i32::from)
    }

    fn log(&self, call: u64, level: u32, message: &[u8]) -> i32 {
        self.status(|running| running.log(call, level, message))
    }

    fn request(&self, call: u64, kind: u32, input: Option<&[u8]>) -> Result<u32, i32> {
        let input = input.ok_or_else(|| {
            Refusal::new(
                Status::InvalidArgument,
                strings::reason::NULL_POINTER.to_owned(),
            )
        });
        let length = self.answer(|running| running.request(call, kind, input))?;
        // Every length is one of a message, so it fits.
        Ok(u32::try_from(length).unwrap_or(u32::MAX))
    }

    fn result_read(&self, call: u64, offset: u32, output: &mut Output<'_>) -> i32 {
        self.status(|running| {
            copy(running.result_read(call, offset as usize)?, output);
            Ok(())
        })
    }
}

#[cfg(test)]
mod message_tests;
#[cfg(test)]
mod tests;

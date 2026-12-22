//! The WASM adapter (`docs/abi/v1.md`, section 10): Wasmi behind the
//! [`Runtime`] trait. It checks every offset and length against the plugin's
//! memory and leaves the rest to [`Call`].

use std::ops::Range;

use pleat_plugin_api::{Refusal, Status};
use wasmi::{
    Caller, Config, Engine, Error, Extern, ExternType, Func, Instance, Memory, Module, Store,
    TypedFunc,
};

use crate::call::{Answer, Call, stale_call};
use crate::{Function, PluginError, Program, Runtime};

/// The only module a plugin may import from.
const HOST_MODULE: &str = "pleat_v1";

/// The Wasmi runtime. The first plugin that starts creates the engine
/// (R-013).
#[derive(Default)]
pub struct WasmiRuntime {
    engine: Option<Engine>,
    engines_created: usize,
    stores_created: usize,
}

impl WasmiRuntime {
    fn engine(&mut self) -> &Engine {
        self.engine.get_or_insert_with(|| {
            self.engines_created += 1;
            let mut config = Config::default();
            // No code runs before `activate`, and `memory` is the only one.
            config.allow_start_fn(false).wasm_multi_memory(false);
            Engine::new(&config)
        })
    }
}

impl Runtime for WasmiRuntime {
    fn load(&mut self, wasm: &[u8]) -> Result<Box<dyn Program>, PluginError> {
        let load_error = |error: Error| PluginError::Load(error.to_string());
        let module = Module::new(self.engine(), wasm).map_err(load_error)?;
        self.stores_created += 1;
        let mut store = Store::new(self.engine(), State::default());
        let functions = host_functions(&mut store);
        let mut imports = Vec::new();
        for import in module.imports() {
            let function = functions
                .iter()
                .find(|(name, _)| (import.module(), import.name()) == (HOST_MODULE, *name))
                .map(|&(_, function)| function)
                .filter(|function| {
                    matches!(import.ty(), ExternType::Func(ty) if *ty == function.ty(&store))
                });
            let function = function.ok_or_else(|| {
                PluginError::Refused(Refusal::new(
                    Status::Incompatible,
                    format!(
                        "it imports `{}` `{}`, which is no host function of plugin ABI 1",
                        import.module(),
                        import.name()
                    ),
                ))
            })?;
            imports.push(Extern::Func(function));
        }
        let instance = Instance::new(&mut store, &module, &imports).map_err(load_error)?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(PluginError::MissingExport("memory"))?;
        store.data_mut().memory = Some(memory);
        let entry = |name| {
            instance
                .get_typed_func::<u64, i32>(&store, name)
                .map_err(|_| PluginError::MissingExport(name))
        };
        let activate = entry("pleat_activate")?;
        let deactivate = entry("pleat_deactivate")?;
        let invoke = instance
            .get_typed_func::<(u64, u32, u32), i32>(&store, "pleat_invoke")
            .map_err(|_| PluginError::MissingExport("pleat_invoke"))?;
        Ok(Box::new(Loaded {
            store,
            activate,
            deactivate,
            invoke,
        }))
    }

    fn engines_created(&self) -> usize {
        self.engines_created
    }

    fn stores_created(&self) -> usize {
        self.stores_created
    }
}

/// What the host functions of one plugin work on.
#[derive(Default)]
struct State {
    /// Set before the first call.
    memory: Option<Memory>,
    /// The running call; none outside one, so every handle is stale then.
    call: Option<Call>,
}

/// An instance with its own store.
struct Loaded {
    store: Store<State>,
    activate: TypedFunc<u64, i32>,
    deactivate: TypedFunc<u64, i32>,
    invoke: TypedFunc<(u64, u32, u32), i32>,
}

impl Program for Loaded {
    fn call(&mut self, function: Function, call: Call) -> (Option<Call>, Result<i32, String>) {
        let handle = call.handle();
        // The host keeps an input within the message limit.
        let length = u32::try_from(call.input_length()).unwrap_or(u32::MAX);
        self.store.data_mut().call = Some(call);
        let result = match function {
            Function::Activate => self.activate.call(&mut self.store, handle),
            Function::Deactivate => self.deactivate.call(&mut self.store, handle),
            Function::Invoke(kind) => self.invoke.call(&mut self.store, (handle, kind, length)),
        };
        let call = self.store.data_mut().call.take();
        (call, result.map_err(|error| error.to_string()))
    }
}

/// The imports of section 10.
fn host_functions(store: &mut Store<State>) -> [(&'static str, Func); 8] {
    [
        (
            "input_read",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>,
                 call: u64,
                 offset: u32,
                 at: u32,
                 room: u32,
                 out: u32| {
                    copy_out(&mut caller, at, room, out, |running, buffer| {
                        Ok(copy(running.input_read(call, offset as usize)?, buffer))
                    })
                },
            ),
        ),
        (
            "output_write",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, at: u32, length: u32| {
                    with_bytes(&mut caller, at, length, |running, _| {
                        running.output_write(call)
                    })
                },
            ),
        ),
        (
            "error_set",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, at: u32, length: u32| {
                    with_bytes(&mut caller, at, length, |running, message| {
                        running.error_set(call, message)
                    })
                },
            ),
        ),
        (
            "error_get",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, at: u32, room: u32, out: u32| {
                    let mut length = 0;
                    let code = copy_out(&mut caller, at, room, out, |running, buffer| {
                        let message = running.error_get(call)?;
                        length = message.len();
                        if length <= buffer.len() {
                            copy(message.as_bytes(), buffer);
                        }
                        Ok(length)
                    });
                    if length > room as usize {
                        Status::BufferTooSmall.code()
                    } else {
                        code
                    }
                },
            ),
        ),
        (
            "is_cancelled",
            Func::wrap(&mut *store, |mut caller: Caller<'_, State>, call: u64| {
                let cancelled = running(&mut caller.data_mut().call)
                    .and_then(|running| running.is_cancelled(call));
                cancelled.map_or_else(|refusal| refusal.status().code(), i32::from)
            }),
        ),
        (
            "log",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, level: u32, at: u32, length: u32| {
                    with_bytes(&mut caller, at, length, |running, message| {
                        running.log(call, level, message)
                    })
                },
            ),
        ),
        ("request", Func::wrap(&mut *store, request)),
        (
            "result_read",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>,
                 call: u64,
                 offset: u32,
                 at: u32,
                 room: u32,
                 out: u32| {
                    copy_out(&mut caller, at, room, out, |running, buffer| {
                        Ok(copy(running.result_read(call, offset as usize)?, buffer))
                    })
                },
            ),
        ),
    ]
}

/// `request`. An exhausted limit traps the plugin (section 8.8).
fn request(
    mut caller: Caller<'_, State>,
    call: u64,
    kind: u32,
    at: u32,
    length: u32,
    out: u32,
) -> Result<i32, Error> {
    let (memory, state) = split(&mut caller);
    let answer = running(&mut state.call).and_then(|running| {
        // Before the request, so a bad place for its length has no effect.
        let out = region(memory, out, 4);
        let input = match &out {
            Ok(_) => region(memory, at, length).map(|input| &memory[input]),
            Err(refusal) => Err(refusal.clone()),
        };
        let result = running.request(call, kind, input)?;
        write_length(memory, out?, result);
        Ok(())
    });
    match (&answer, &state.call) {
        (Err(refusal), Some(call)) if call.exhausted() => Err(Error::new(refusal.to_string())),
        _ => Ok(code(answer)),
    }
}

/// Runs `read` on the plugin's buffer and tells the plugin the length that
/// it returns.
fn copy_out(
    caller: &mut Caller<'_, State>,
    at: u32,
    room: u32,
    out: u32,
    read: impl FnOnce(&mut Call, &mut [u8]) -> Answer<usize>,
) -> i32 {
    let (memory, state) = split(caller);
    code(running(&mut state.call).and_then(|running| {
        let out = region(memory, out, 4)?;
        let buffer = region(memory, at, room)?;
        let length = read(running, &mut memory[buffer])?;
        write_length(memory, out, length);
        Ok(())
    }))
}

/// Copies what `buffer` holds of `bytes` and returns how much that is.
fn copy(bytes: &[u8], buffer: &mut [u8]) -> usize {
    let length = bytes.len().min(buffer.len());
    buffer[..length].copy_from_slice(&bytes[..length]);
    length
}

/// Runs `take` on bytes of the plugin's memory.
fn with_bytes(
    caller: &mut Caller<'_, State>,
    at: u32,
    length: u32,
    take: impl FnOnce(&mut Call, &[u8]) -> Answer<()>,
) -> i32 {
    let (memory, state) = split(caller);
    code(
        running(&mut state.call)
            .and_then(|running| take(running, &memory[region(memory, at, length)?])),
    )
}

/// The plugin's memory, empty before the instance is ready, and the state.
fn split<'a>(caller: &'a mut Caller<'_, State>) -> (&'a mut [u8], &'a mut State) {
    match caller.data().memory {
        Some(memory) => memory.data_and_store_mut(&mut *caller),
        None => (&mut [], caller.data_mut()),
    }
}

fn running(call: &mut Option<Call>) -> Answer<&mut Call> {
    call.as_mut().ok_or_else(stale_call)
}

/// The place of `length` bytes at `at`, if the memory holds them.
fn region(memory: &[u8], at: u32, length: u32) -> Answer<Range<usize>> {
    let start = at as usize;
    start
        .checked_add(length as usize)
        .filter(|&end| end <= memory.len())
        .map(|end| start..end)
        .ok_or_else(|| {
            Refusal::new(
                Status::BadLength,
                format!("{length} bytes at {at} are outside the memory"),
            )
        })
}

/// Writes a length to its checked place of 4 bytes.
fn write_length(memory: &mut [u8], out: Range<usize>, length: usize) {
    // Every length is one of a message, so it fits.
    let length = u32::try_from(length).unwrap_or(u32::MAX);
    memory[out].copy_from_slice(&length.to_le_bytes());
}

fn code(answer: Answer<()>) -> i32 {
    answer.map_or_else(|refusal| refusal.status().code(), |()| 0)
}

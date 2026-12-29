//! The WASM adapter (`docs/abi/v1.md`, section 10): Wasmi behind the
//! [`Runtime`] trait. It checks every offset and length against the plugin's
//! memory, enforces the limits of R-014 and leaves the rest to [`Call`].

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pleat_plugin_api::{MAX_ERROR_LENGTH, MAX_LOG_LENGTH, Refusal, Status};
use pleat_strings::plugins as strings;
use wasmi::{
    Caller, CompilationMode, Config, Engine, Error, Extern, ExternType, Func, Instance, Memory,
    Module, ResourceLimiter, Store, TrapCode, TypedFunc,
    errors::{LimiterError, TableError},
};

use crate::PluginError;
use crate::call::{Answer, Call, fuel_for, stale_call};
use crate::limits::{Limit, Limits};
use crate::runtime::{Code, Function, Program, Runtime, Stop};

/// The only module a plugin may import from.
const HOST_MODULE: &str = "pleat_v1";

/// The fuel that each host function costs. A plugin pays for the host's work
/// too, or a loop of cheap calls could keep the host busy, and staged edits
/// could fill its memory, within a small budget.
const FUEL_PER_CALL: u64 = 100;

/// The Wasmi runtime. The first plugin that starts creates the engine
/// (R-013).
#[derive(Default)]
pub struct WasmiRuntime {
    engine: Option<Engine>,
    engines_created: usize,
    stores_created: Arc<AtomicUsize>,
}

impl WasmiRuntime {
    fn engine(&mut self) -> &Engine {
        self.engine.get_or_insert_with(|| {
            self.engines_created += 1;
            let mut config = Config::default();
            // No code runs before `activate`, and `memory` is the only one.
            config.allow_start_fn(false).wasm_multi_memory(false);
            // Compiled when it loads, so what a call costs does not depend on
            // the calls before it.
            config
                .consume_fuel(true)
                .compilation_mode(CompilationMode::Eager);
            Engine::new(&config)
        })
    }
}

impl Runtime for WasmiRuntime {
    fn compile(&mut self, wasm: &[u8]) -> Result<Arc<dyn Code>, PluginError> {
        let module = Module::new(self.engine(), wasm).map_err(|error| load_error(&error))?;
        Ok(Arc::new(Compiled {
            module,
            stores_created: Arc::clone(&self.stores_created),
        }))
    }

    fn engines_created(&self) -> usize {
        self.engines_created
    }

    fn stores_created(&self) -> usize {
        self.stores_created.load(Ordering::Relaxed)
    }
}

fn load_error(error: &Error) -> PluginError {
    PluginError::Load(error.to_string())
}

/// A module, and the runtime's count of stores.
struct Compiled {
    module: Module,
    stores_created: Arc<AtomicUsize>,
}

impl Code for Compiled {
    fn load(&self, limits: Limits) -> Result<Box<dyn Program>, PluginError> {
        let module = &self.module;
        self.stores_created.fetch_add(1, Ordering::Relaxed);
        let mut store = Store::new(module.engine(), State::new(limits));
        store.limiter(|state| &mut state.usage);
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
                    strings::reason::unknown_import(&import.module(), &import.name()),
                ))
            })?;
            imports.push(Extern::Func(function));
        }
        let instance = Instance::new(&mut store, module, &imports).map_err(|error| {
            let exhausted = store.data().usage.exhausted;
            exhausted.map_or_else(|| load_error(&error), PluginError::Limit)
        })?;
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
}

/// What the host functions of one plugin work on.
struct State {
    /// Set before the first call.
    memory: Option<Memory>,
    /// The running call; none outside one, so every handle is stale then.
    call: Option<Call>,
    usage: Usage,
}

impl State {
    const fn new(limits: Limits) -> Self {
        Self {
            memory: None,
            call: None,
            usage: Usage {
                limits,
                table_elements: 0,
                before: 0,
                exhausted: None,
            },
        }
    }
}

/// What the plugin uses of its limits. Wasmi asks before a memory or a table
/// is created or grows.
struct Usage {
    limits: Limits,
    /// The elements of all its tables together.
    table_elements: usize,
    /// What it was before the last table grew.
    before: usize,
    /// The memory or table limit that the plugin exhausted.
    exhausted: Option<Limit>,
}

impl Usage {
    /// Whether to grow from `current` to `desired`. Past the module's own
    /// `maximum`, `grow` fails in the plugin, as WASM says; past `limit`,
    /// the plugin traps.
    fn grow(
        &mut self,
        desired: usize,
        maximum: Option<usize>,
        total: usize,
        (limit, exhausted): (usize, Limit),
    ) -> Result<bool, LimiterError> {
        if maximum.is_some_and(|maximum| desired > maximum) {
            return Ok(false);
        }
        if total > limit {
            self.exhausted = Some(exhausted);
            return Err(LimiterError::ResourceLimiterDeniedAllocation);
        }
        Ok(true)
    }
}

impl ResourceLimiter for Usage {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        // There is only one memory.
        let limit = self.limits.memory;
        self.grow(desired, maximum, desired, (limit, Limit::Memory(limit)))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool, LimiterError> {
        let limit = self.limits.table_elements;
        let others = self.table_elements.saturating_sub(current);
        let total = others.saturating_add(desired);
        let limited = (limit, Limit::TableElements(limit));
        let grows = self.grow(desired, maximum, total, limited)?;
        if grows {
            self.before = std::mem::replace(&mut self.table_elements, total);
        }
        Ok(grows)
    }

    /// The table did not grow after all, for example for lack of fuel.
    fn table_grow_failed(&mut self, _error: &TableError) -> Result<(), LimiterError> {
        self.table_elements = self.before;
        Ok(())
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        // Their elements count. Wasmi allows a module 100 tables.
        usize::MAX
    }

    fn memories(&self) -> usize {
        1
    }
}

/// An instance with its own store.
struct Loaded {
    store: Store<State>,
    activate: TypedFunc<u64, i32>,
    deactivate: TypedFunc<u64, i32>,
    invoke: TypedFunc<(u64, u32, u32), i32>,
}

impl Program for Loaded {
    fn call(&mut self, function: Function, call: Call) -> (Call, Result<i32, Stop>, u64) {
        let handle = call.handle();
        // The host keeps an input within the message limit.
        let length = u32::try_from(call.input_length()).unwrap_or(u32::MAX);
        self.store.data_mut().usage.exhausted = None;
        let fuel = call.fuel_limit(&self.store.data().usage.limits);
        if let Err(error) = self.store.set_fuel(fuel) {
            return (call, Err(Stop::Trap(error.to_string())), 0);
        }
        self.store.data_mut().call = Some(call);
        #[cfg(test)]
        polls::begin(fuel);
        let result = match function {
            Function::Activate => self.activate.call(&mut self.store, handle),
            Function::Deactivate => self.deactivate.call(&mut self.store, handle),
            Function::Invoke(kind) => self.invoke.call(&mut self.store, (handle, kind, length)),
        };
        let state = self.store.data_mut();
        let Some(call) = state.call.take() else {
            unreachable!("only this function takes the call");
        };
        let exhausted = call.exhausted();
        let result = result.map_err(|error| {
            let limit = match error.as_trap_code() {
                Some(TrapCode::OutOfFuel) => Some(Limit::Fuel(fuel)),
                _ => exhausted.or(state.usage.exhausted),
            };
            limit.map_or_else(|| Stop::Trap(error.to_string()), Stop::Limit)
        });
        let left = self.store.get_fuel().unwrap_or(0).min(fuel);
        #[cfg(test)]
        polls::met(left);
        (call, result, fuel - left)
    }

    fn memory(&self) -> Option<u64> {
        let memory = self.store.data().memory?;
        u64::try_from(memory.data_size(&self.store)).ok()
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
        ("output_write", Func::wrap(&mut *store, output_write)),
        (
            "error_set",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, at: u32, length: u32| {
                    with_bytes(
                        &mut caller,
                        at,
                        length,
                        MAX_ERROR_LENGTH,
                        |running, message| running.error_set(call, message),
                    )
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
                    })?;
                    Ok::<_, Error>(if length > room as usize {
                        Status::BufferTooSmall.code()
                    } else {
                        code
                    })
                },
            ),
        ),
        (
            "is_cancelled",
            Func::wrap(&mut *store, |mut caller: Caller<'_, State>, call: u64| {
                charge(&mut caller, FUEL_PER_CALL)?;
                let cancelled = running(&mut caller.data_mut().call)
                    .and_then(|running| running.is_cancelled(call));
                Ok::<_, Error>(cancelled.map_or_else(|refusal| refusal.status().code(), i32::from))
            }),
        ),
        (
            "log",
            Func::wrap(
                &mut *store,
                |mut caller: Caller<'_, State>, call: u64, level: u32, at: u32, length: u32| {
                    with_bytes(
                        &mut caller,
                        at,
                        length,
                        MAX_LOG_LENGTH,
                        |running, message| running.log(call, level, message),
                    )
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

/// `output_write`.
fn output_write(
    mut caller: Caller<'_, State>,
    call: u64,
    at: u32,
    length: u32,
) -> Result<i32, Error> {
    let most = caller.data().usage.limits.message;
    with_bytes(&mut caller, at, length, most, |running, data| {
        running.output_write(call, data)
    })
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
    // A longer one than a message may be is refused unread, for that reason.
    let limit = caller.data().usage.limits.message;
    let read = Some(length as usize).filter(|&length| length <= limit);
    charge(
        &mut caller,
        FUEL_PER_CALL + fuel_for(read.unwrap_or(0) as u64),
    )?;
    let fuel = caller.get_fuel()?;
    let (memory, state) = split(&mut caller);
    let answer = running(&mut state.call).and_then(|running| {
        // Before the request, so a bad place for its length has no effect.
        let out = region(memory, out, 4);
        let input = match &out {
            Ok(_) => region(memory, at, length).map(|input| &memory[input]),
            Err(refusal) => Err(refusal.clone()),
        };
        running.set_fuel(fuel);
        let result = running.request(call, kind, input)?;
        write_length(memory, out?, result);
        Ok(result)
    });
    let left = match &state.call {
        Some(call) if call.exhausted().is_some() => {
            return Err(Error::new(answer.map_or_else(
                |refusal| refusal.to_string(),
                |length| length.to_string(),
            )));
        }
        Some(call) => call.fuel().ok_or(TrapCode::OutOfFuel)?,
        None => fuel,
    };
    caller.set_fuel(left)?;
    Ok(code(answer.map(drop)))
}

/// Runs `read` on the plugin's buffer and tells the plugin the length that
/// it returns.
fn copy_out(
    caller: &mut Caller<'_, State>,
    at: u32,
    room: u32,
    out: u32,
    read: impl FnOnce(&mut Call, &mut [u8]) -> Answer<usize>,
) -> Result<i32, Error> {
    charge(caller, FUEL_PER_CALL)?;
    let mut copied = 0;
    let (memory, state) = split(caller);
    let code = code(running(&mut state.call).and_then(|running| {
        let out = region(memory, out, 4)?;
        let buffer = region(memory, at, room)?;
        copied = read(running, &mut memory[buffer])?;
        write_length(memory, out, copied);
        Ok(())
    }));
    charge(caller, fuel_for(copied.min(room as usize) as u64))?;
    Ok(code)
}

/// Copies what `buffer` holds of `bytes` and returns how much that is.
fn copy(bytes: &[u8], buffer: &mut [u8]) -> usize {
    let length = bytes.len().min(buffer.len());
    buffer[..length].copy_from_slice(&bytes[..length]);
    length
}

/// Runs `take` on bytes of the plugin's memory, of which it reads at most
/// `most`. An exhausted limit traps the plugin (section 8.8).
fn with_bytes(
    caller: &mut Caller<'_, State>,
    at: u32,
    length: u32,
    most: usize,
    take: impl FnOnce(&mut Call, &[u8]) -> Answer<()>,
) -> Result<i32, Error> {
    let read = most.min(length as usize);
    charge(caller, FUEL_PER_CALL + fuel_for(read as u64))?;
    let (memory, state) = split(caller);
    let answer = running(&mut state.call)
        .and_then(|running| take(running, &memory[region(memory, at, length)?]));
    match (&state.call, answer) {
        (Some(call), Err(refusal)) if call.exhausted().is_some() => {
            Err(Error::new(refusal.to_string()))
        }
        (_, answer) => Ok(code(answer)),
    }
}

/// Takes `cost` from the plugin's fuel, or traps it if it has too little
/// left.
fn charge(caller: &mut Caller<'_, State>, cost: u64) -> Result<(), Error> {
    #[cfg(test)]
    polls::met(caller.get_fuel()?);
    let left = caller.get_fuel()?.checked_sub(cost);
    caller.set_fuel(left.ok_or(TrapCode::OutOfFuel)?)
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
                strings::reason::outside_the_memory(&length, &at),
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

/// The most fuel that a plugin used on this thread between two calls of the host. Each
/// of them tells it whether its job is cancelled.
#[cfg(test)]
pub(crate) mod polls {
    use std::cell::Cell;

    thread_local! {
        static LAST: Cell<u64> = const { Cell::new(0) };
        static MOST: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn begin(fuel: u64) {
        LAST.set(fuel);
    }

    pub(super) fn met(left: u64) {
        let used = LAST.replace(left).saturating_sub(left);
        MOST.set(MOST.get().max(used));
    }

    /// The most since the last time.
    pub fn take_most() -> u64 {
        MOST.take()
    }
}

#[cfg(test)]
mod tests {
    use wasmi::ResourceLimiter as _;
    use wasmi::errors::TableError;

    use super::Usage;
    use crate::Limits;

    #[test]
    fn a_table_that_did_not_grow_takes_no_elements() {
        let mut usage = Usage {
            limits: Limits::default(),
            table_elements: 0,
            before: 0,
            exhausted: None,
        };
        assert!(matches!(usage.table_growing(0, 3, None), Ok(true)));
        assert!(matches!(usage.table_growing(3, 7, None), Ok(true)));
        let error = TableError::GrowOutOfBounds;
        assert!(usage.table_grow_failed(&error).is_ok());
        assert_eq!(usage.table_elements, 3);
    }
}

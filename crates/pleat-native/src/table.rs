//! The function tables of the native interface (`docs/abi/v1.md`, section 9)
//! and the host functions that a plugin calls through them. Each host
//! function checks its pointers, makes slices of them and asks the running
//! call's [`Host`].
//!
//! [`Host`]: crate::Host

use std::marker::PhantomData;

use pleat_plugin_api::{ABI_VERSION, Refusal, Status};

use crate::{no_call, running};

/// The start of each table.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Header {
    magic: [u8; 4],
    version: u16,
    flags: u16,
    size: u32,
    reserved: u32,
}

/// `pleat_host_v1`.
#[repr(C)]
pub struct HostTable {
    header: Header,
    input_read: unsafe extern "C" fn(u64, u32, *mut u8, u32, *mut u32) -> i32,
    output_write: unsafe extern "C" fn(u64, *const u8, u32) -> i32,
    error_set: unsafe extern "C" fn(u64, *const u8, u32) -> i32,
    error_get: unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32,
    is_cancelled: unsafe extern "C" fn(u64) -> i32,
    log: unsafe extern "C" fn(u64, u32, *const u8, u32) -> i32,
    request: unsafe extern "C" fn(u64, u32, *const u8, u32, *mut u32) -> i32,
    result_read: unsafe extern "C" fn(u64, u32, *mut u8, u32, *mut u32) -> i32,
}

/// The size of a table as its header gives it. Tables are far below 4 GiB.
#[allow(clippy::cast_possible_truncation)]
const fn size_of_table<T>() -> u32 {
    size_of::<T>() as u32
}

/// The table that every plugin gets.
pub static HOST_TABLE: HostTable = HostTable {
    header: Header {
        magic: *b"PHST",
        version: ABI_VERSION,
        flags: 0,
        size: size_of_table::<HostTable>(),
        reserved: 0,
    },
    input_read,
    output_write,
    error_set,
    error_get,
    is_cancelled,
    log,
    request,
    result_read,
};

type Activate = unsafe extern "C" fn(u64) -> i32;
type Invoke = unsafe extern "C" fn(u64, u32, u32) -> i32;

/// `pleat_plugin_v1` as a plugin gives it: a pointer may be null.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct RawPluginTable {
    header: Header,
    activate: Option<Activate>,
    deactivate: Option<Activate>,
    invoke: Option<Invoke>,
}

/// The functions of a checked plugin table.
#[derive(Clone, Copy, Debug)]
pub struct PluginTable {
    pub activate: Activate,
    pub deactivate: Activate,
    pub invoke: Invoke,
}

/// `pleat_plugin_v1_entry_fn`.
pub type Entry = unsafe extern "C" fn(*const HostTable, *mut *const RawPluginTable) -> i32;

/// Checks the table that the entry function returned, in the order of
/// section 3.4, and copies its functions.
pub fn read_table(table: *const RawPluginTable) -> Result<PluginTable, Refusal> {
    let refuse = |status, what: &str| Refusal::new(status, format!("the plugin table {what}"));
    if table.is_null() {
        return Err(refuse(Status::InvalidArgument, "is a null pointer"));
    }
    #[allow(unsafe_code)]
    // SAFETY: the pointer is not null, and the plugin promises a table that
    // starts with a header and stays valid while the library is loaded.
    let header = unsafe { table.cast::<Header>().read_unaligned() };
    if header.magic != *b"PPLG" {
        return Err(refuse(Status::BadMagic, "has a wrong magic number"));
    }
    if header.version != ABI_VERSION {
        return Err(refuse(Status::BadVersion, "has another ABI version"));
    }
    if header.flags != 0 || header.reserved != 0 {
        return Err(refuse(
            Status::InvalidArgument,
            "has a reserved field that is not 0",
        ));
    }
    // A larger table has functions of a later API version at its end.
    if header.size < size_of_table::<RawPluginTable>() {
        return Err(refuse(Status::BadSize, "is too small"));
    }
    #[allow(unsafe_code)]
    // SAFETY: as above, and its size covers every function of version 1.
    // Any bytes are valid integers, and a null function is `None`.
    let table = unsafe { table.read_unaligned() };
    let missing = || refuse(Status::InvalidArgument, "has a function that is null");
    Ok(PluginTable {
        activate: table.activate.ok_or_else(missing)?,
        deactivate: table.deactivate.ok_or_else(missing)?,
        invoke: table.invoke.ok_or_else(missing)?,
    })
}

/// The buffer and the length that a plugin gave to be filled.
#[derive(Debug)]
pub struct Output<'a> {
    /// Null only if `capacity` is 0.
    buffer: *mut u8,
    capacity: u32,
    /// Never null.
    length: *mut u32,
    call: PhantomData<&'a mut [u8]>,
}

impl Output<'_> {
    /// `None` if a pointer is null where the ABI allows none.
    ///
    /// # Safety
    ///
    /// Until the value is gone, a `buffer` that is not null must have room
    /// for as much of `capacity` as the host has bytes to copy, and a
    /// `length` that is not null for a `u32`. Nothing else may use them.
    #[allow(unsafe_code)]
    unsafe fn new(buffer: *mut u8, capacity: u32, length: *mut u32) -> Option<Self> {
        if length.is_null() || (buffer.is_null() && capacity != 0) {
            return None;
        }
        Some(Self {
            buffer,
            capacity,
            length,
            call: PhantomData,
        })
    }

    /// How many bytes fit.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity as usize
    }

    /// Copies as much of `bytes` as fits and returns how much that is.
    pub fn copy(&mut self, bytes: &[u8]) -> usize {
        let length = bytes.len().min(self.capacity());
        if length != 0 {
            #[allow(unsafe_code)]
            // SAFETY: `length` is at most the capacity and not 0, so the
            // buffer is not null and has room for that many bytes
            // (`new`). It is the plugin's memory, so it cannot be a part of
            // `bytes`, which the host owns.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.buffer, length);
            }
        }
        length
    }

    /// Tells the plugin a length.
    pub fn report(&mut self, length: usize) {
        // Every length is one of a message, so it fits.
        report(self.length, u32::try_from(length).unwrap_or(u32::MAX));
    }
}

/// Writes to a length that is not null, as a plugin gave it.
fn report(at: *mut u32, length: u32) {
    #[allow(unsafe_code)]
    // SAFETY: the callers checked that the pointer is not null, and the
    // plugin promises that it can take a `u32` during the call.
    unsafe {
        at.write_unaligned(length);
    }
}

/// The bytes that a plugin passed; `None` for a null pointer with a length.
///
/// # Safety
///
/// A `data` that is not null must hold `length` bytes that stay unchanged
/// for `'a`.
#[allow(unsafe_code)]
unsafe fn input<'a>(data: *const u8, length: u32) -> Option<&'a [u8]> {
    if length == 0 {
        return Some(&[]);
    }
    if data.is_null() {
        return None;
    }
    // SAFETY: the pointer is not null, and the caller promises the rest. On
    // the 64-bit targets of Pleat, a `u32` is a valid length of a slice.
    Some(unsafe { std::slice::from_raw_parts(data, length as usize) })
}

/// The status of a null pointer where the ABI allows none.
const NULL: i32 = Status::InvalidArgument.code();

// The host functions. The plugin promises the ABI's rules about its pointers
// (sections 8.1 and 8.4), which are the safety conditions of `Output::new`
// and `input`. A panic in one of them ends the process: none may unwind into
// the plugin.

#[allow(unsafe_code)]
unsafe extern "C" fn input_read(
    call: u64,
    offset: u32,
    buffer: *mut u8,
    capacity: u32,
    out_length: *mut u32,
) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let output = unsafe { Output::new(buffer, capacity, out_length) };
    output.map_or(NULL, |mut output| {
        host.input_read(call, offset, &mut output)
    })
}

#[allow(unsafe_code)]
unsafe extern "C" fn output_write(call: u64, data: *const u8, length: u32) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let data = unsafe { input(data, length) };
    data.map_or(NULL, |data| host.output_write(call, data))
}

#[allow(unsafe_code)]
unsafe extern "C" fn error_set(call: u64, message: *const u8, length: u32) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let message = unsafe { input(message, length) };
    message.map_or(NULL, |message| host.error_set(call, message))
}

#[allow(unsafe_code)]
unsafe extern "C" fn error_get(
    call: u64,
    buffer: *mut u8,
    capacity: u32,
    out_length: *mut u32,
) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let output = unsafe { Output::new(buffer, capacity, out_length) };
    output.map_or(NULL, |mut output| host.error_get(call, &mut output))
}

#[allow(unsafe_code)]
unsafe extern "C" fn is_cancelled(call: u64) -> i32 {
    running().map_or_else(no_call, |host| host.is_cancelled(call))
}

#[allow(unsafe_code)]
unsafe extern "C" fn log(call: u64, level: u32, message: *const u8, length: u32) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let message = unsafe { input(message, length) };
    message.map_or(NULL, |message| host.log(call, level, message))
}

#[allow(unsafe_code)]
unsafe extern "C" fn request(
    call: u64,
    kind: u32,
    data: *const u8,
    length: u32,
    out_length: *mut u32,
) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let input = unsafe { input(data, length) };
    // A bad place for the length must keep the request from any effect.
    let input = input.filter(|_| !out_length.is_null());
    match host.request(call, kind, input) {
        Ok(length) if !out_length.is_null() => {
            report(out_length, length);
            0
        }
        Ok(_) => NULL,
        Err(status) => status,
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn result_read(
    call: u64,
    offset: u32,
    buffer: *mut u8,
    capacity: u32,
    out_length: *mut u32,
) -> i32 {
    let Some(host) = running() else {
        return no_call();
    };
    // SAFETY: the plugin's promise, above.
    let output = unsafe { Output::new(buffer, capacity, out_length) };
    output.map_or(NULL, |mut output| {
        host.result_read(call, offset, &mut output)
    })
}

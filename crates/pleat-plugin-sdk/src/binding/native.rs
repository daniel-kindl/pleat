//! The function tables of a native plugin (`docs/abi/v1.md`, section 9).

use std::ffi::c_void;
use std::sync::OnceLock;

use pleat_plugin_api::{ABI_VERSION, Status};

/// The start of each table.
#[derive(Clone, Copy)]
#[repr(C)]
struct Header {
    magic: [u8; 4],
    version: u16,
    flags: u16,
    size: u32,
    reserved: u32,
}

type Read = unsafe extern "C" fn(u64, u32, *mut u8, u32, *mut u32) -> i32;
type ErrorSet = unsafe extern "C" fn(u64, *const u8, u32) -> i32;
type ErrorGet = unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32;
type Request = unsafe extern "C" fn(u64, u32, *const u8, u32, *mut u32) -> i32;

/// `pleat_host_v1`. The functions that the SDK does not use have no type.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct HostTable {
    header: Header,
    input_read: Option<Read>,
    output_write: *const c_void,
    error_set: Option<ErrorSet>,
    error_get: Option<ErrorGet>,
    is_cancelled: *const c_void,
    log: *const c_void,
    request: Option<Request>,
    result_read: Option<Read>,
}

/// `pleat_plugin_v1`.
#[repr(C)]
pub struct PluginTable {
    header: Header,
    activate: extern "C" fn(u64) -> i32,
    deactivate: extern "C" fn(u64) -> i32,
    invoke: extern "C" fn(u64, u32, u32) -> i32,
}

/// The size of a table as its header gives it. Tables are far below 4 GiB.
#[allow(clippy::cast_possible_truncation)]
const fn size_of_table<T>() -> u32 {
    size_of::<T>() as u32
}

impl PluginTable {
    /// The table with these functions.
    #[must_use]
    pub const fn new(
        activate: extern "C" fn(u64) -> i32,
        deactivate: extern "C" fn(u64) -> i32,
        invoke: extern "C" fn(u64, u32, u32) -> i32,
    ) -> Self {
        Self {
            header: Header {
                magic: *b"PPLG",
                version: ABI_VERSION,
                flags: 0,
                size: size_of_table::<Self>(),
                reserved: 0,
            },
            activate,
            deactivate,
            invoke,
        }
    }
}

/// The host functions that the SDK uses.
struct Functions {
    input_read: Read,
    error_set: ErrorSet,
    error_get: ErrorGet,
    request: Request,
    result_read: Read,
}

/// Set by the entry function, which the host calls first. The host has one
/// table, so a second call changes nothing.
static HOST: OnceLock<Functions> = OnceLock::new();

/// The entry function: checks the host's table in the order of section 3.4,
/// keeps its functions and gives the host the plugin's table.
///
/// # Safety
///
/// `host` must be null or point to a table that starts with a header and is
/// as large as that says, and `plugin` must be null or a place for a pointer.
/// The functions of the table must be those of the ABI and stay valid.
#[allow(unsafe_code)]
pub unsafe fn enter(
    host: *const HostTable,
    plugin: *mut *const PluginTable,
    table: &'static PluginTable,
) -> i32 {
    if host.is_null() || plugin.is_null() {
        return Status::InvalidArgument.code();
    }
    // SAFETY: the pointer is not null, and the caller promises a header.
    let header = unsafe { host.cast::<Header>().read_unaligned() };
    if header.magic != *b"PHST" {
        return Status::BadMagic.code();
    }
    if header.version != ABI_VERSION {
        return Status::BadVersion.code();
    }
    if header.flags != 0 || header.reserved != 0 {
        return Status::InvalidArgument.code();
    }
    // A larger table has functions of a later API version at its end.
    if header.size < size_of_table::<HostTable>() {
        return Status::BadSize.code();
    }
    // SAFETY: as above, and its size covers every function of version 1. A
    // null function is `None`.
    let host = unsafe { host.read_unaligned() };
    let functions = || {
        Some(Functions {
            input_read: host.input_read?,
            error_set: host.error_set?,
            error_get: host.error_get?,
            request: host.request?,
            result_read: host.result_read?,
        })
    };
    let Some(functions) = functions() else {
        return Status::InvalidArgument.code();
    };
    let _ = HOST.set(functions);
    // SAFETY: the pointer is not null, and the caller promises the place.
    unsafe {
        plugin.write_unaligned(table);
    }
    0
}

/// The status of a call without a host, which only a plugin that the host did
/// not enter can make.
const NO_HOST: i32 = Status::Internal.code();

// The host functions. Their pointers must be good for the lengths beside
// them; an output pointer must be a place for a `u32`.

#[allow(unsafe_code)]
pub unsafe fn input_read(
    call: u64,
    offset: u32,
    at: *mut u8,
    capacity: u32,
    copied: *mut u32,
) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.input_read)(call, offset, at, capacity, copied) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn error_set(call: u64, message: *const u8, length: u32) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.error_set)(call, message, length) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn error_get(call: u64, at: *mut u8, capacity: u32, copied: *mut u32) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.error_get)(call, at, capacity, copied) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn request(
    call: u64,
    kind: u32,
    input: *const u8,
    length: u32,
    result: *mut u32,
) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.request)(call, kind, input, length, result) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn result_read(
    call: u64,
    offset: u32,
    at: *mut u8,
    capacity: u32,
    copied: *mut u32,
) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.result_read)(call, offset, at, capacity, copied) }
    })
}

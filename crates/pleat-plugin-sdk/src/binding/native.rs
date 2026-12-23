//! The function tables of a native plugin (`docs/abi/v1.md`, section 9).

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
type Write = unsafe extern "C" fn(u64, *const u8, u32) -> i32;
type ErrorGet = unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32;
type IsCancelled = unsafe extern "C" fn(u64) -> i32;
type Log = unsafe extern "C" fn(u64, u32, *const u8, u32) -> i32;
type Request = unsafe extern "C" fn(u64, u32, *const u8, u32, *mut u32) -> i32;

/// `pleat_host_v1`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct HostTable {
    header: Header,
    input_read: Option<Read>,
    output_write: Option<Write>,
    error_set: Option<Write>,
    error_get: Option<ErrorGet>,
    is_cancelled: Option<IsCancelled>,
    log: Option<Log>,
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

/// The host functions.
struct Functions {
    input_read: Read,
    output_write: Write,
    error_set: Write,
    error_get: ErrorGet,
    is_cancelled: IsCancelled,
    log: Log,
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
            output_write: host.output_write?,
            error_set: host.error_set?,
            error_get: host.error_get?,
            is_cancelled: host.is_cancelled?,
            log: host.log?,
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
pub unsafe fn output_write(call: u64, data: *const u8, length: u32) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.output_write)(call, data, length) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn is_cancelled(call: u64) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the function takes no pointer.
        unsafe { (host.is_cancelled)(call) }
    })
}

#[allow(unsafe_code)]
pub unsafe fn log(call: u64, level: u32, message: *const u8, length: u32) -> i32 {
    HOST.get().map_or(NO_HOST, |host| {
        // SAFETY: the caller's promise, above.
        unsafe { (host.log)(call, level, message, length) }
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

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn end(_: u64) -> i32 {
        0
    }

    extern "C" fn invoke(_: u64, _: u32, _: u32) -> i32 {
        0
    }

    static TABLE: PluginTable = PluginTable::new(end, end, invoke);

    #[allow(unsafe_code)]
    unsafe extern "C" fn read(_: u64, _: u32, _: *mut u8, _: u32, _: *mut u32) -> i32 {
        0
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn set(_: u64, _: *const u8, _: u32) -> i32 {
        0
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn cancelled(_: u64) -> i32 {
        0
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn log(_: u64, _: u32, _: *const u8, _: u32) -> i32 {
        0
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn get(_: u64, _: *mut u8, _: u32, _: *mut u32) -> i32 {
        0
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn ask(_: u64, _: u32, _: *const u8, _: u32, _: *mut u32) -> i32 {
        0
    }

    fn host() -> HostTable {
        HostTable {
            header: Header {
                magic: *b"PHST",
                version: ABI_VERSION,
                flags: 0,
                size: size_of_table::<HostTable>(),
                reserved: 0,
            },
            input_read: Some(read),
            output_write: Some(set),
            error_set: Some(set),
            error_get: Some(get),
            is_cancelled: Some(cancelled),
            log: Some(log),
            request: Some(ask),
            result_read: Some(read),
        }
    }

    /// The status of the entry function, and whether it gave the table.
    fn entered(host: *const HostTable) -> (i32, bool) {
        let mut plugin = std::ptr::null();
        #[allow(unsafe_code)]
        // SAFETY: `host` is null or a whole table, and `plugin` is a place
        // for a pointer.
        let status = unsafe { enter(host, &raw mut plugin, &TABLE) };
        (status, std::ptr::eq(plugin, &raw const TABLE))
    }

    #[test]
    fn the_entry_function_refuses_what_is_no_table_of_a_host() {
        type Change = fn(&mut HostTable);
        let cases: [(&str, Change, Status); 14] = [
            ("magic", |t| t.header.magic = *b"PPLG", Status::BadMagic),
            ("version", |t| t.header.version += 1, Status::BadVersion),
            ("flags", |t| t.header.flags = 1, Status::InvalidArgument),
            (
                "reserved",
                |t| t.header.reserved = 1,
                Status::InvalidArgument,
            ),
            ("size", |t| t.header.size -= 1, Status::BadSize),
            (
                "input_read",
                |t| t.input_read = None,
                Status::InvalidArgument,
            ),
            ("error_set", |t| t.error_set = None, Status::InvalidArgument),
            ("error_get", |t| t.error_get = None, Status::InvalidArgument),
            ("request", |t| t.request = None, Status::InvalidArgument),
            (
                "result_read",
                |t| t.result_read = None,
                Status::InvalidArgument,
            ),
            (
                "output_write",
                |t| t.output_write = None,
                Status::InvalidArgument,
            ),
            (
                "is_cancelled",
                |t| t.is_cancelled = None,
                Status::InvalidArgument,
            ),
            ("log", |t| t.log = None, Status::InvalidArgument),
            // The first rule that a table breaks counts.
            (
                "order",
                |t| {
                    t.header.version += 1;
                    t.header.size = 0;
                },
                Status::BadVersion,
            ),
        ];
        for (name, change, status) in cases {
            let mut table = host();
            change(&mut table);
            assert_eq!(entered(&raw const table), (status.code(), false), "{name}");
        }
        assert_eq!(
            entered(std::ptr::null()),
            (Status::InvalidArgument.code(), false)
        );
        let table = host();
        #[allow(unsafe_code)]
        // SAFETY: `table` is a whole table, and a null place is allowed.
        let status = unsafe { enter(&raw const table, std::ptr::null_mut(), &TABLE) };
        assert_eq!(status, Status::InvalidArgument.code());
    }

    #[test]
    fn the_entry_function_takes_a_table_and_a_larger_one() {
        let mut table = host();
        assert_eq!(entered(&raw const table), (0, true));
        // Only the size says so: the functions at its end are not read.
        table.header.size += 8;
        assert_eq!(entered(&raw const table), (0, true));
    }
}

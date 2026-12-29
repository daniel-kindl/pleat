//! Windows: the exception, and the libraries that are loaded.

use std::ops::Range;

use crash_context::CrashContext;
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, EXCEPTION_ILLEGAL_INSTRUCTION,
    EXCEPTION_IN_PAGE_ERROR, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_STACK_OVERFLOW, HMODULE,
    STATUS_FATAL_APP_EXIT, STATUS_HEAP_CORRUPTION,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{Fault, Kind};

/// What the exception says.
pub fn fault(context: &CrashContext) -> Fault {
    let kind = match context.exception_code {
        EXCEPTION_ACCESS_VIOLATION => Kind::Name(b"EXCEPTION_ACCESS_VIOLATION"),
        EXCEPTION_BREAKPOINT => Kind::Name(b"EXCEPTION_BREAKPOINT"),
        EXCEPTION_ILLEGAL_INSTRUCTION => Kind::Name(b"EXCEPTION_ILLEGAL_INSTRUCTION"),
        EXCEPTION_IN_PAGE_ERROR => Kind::Name(b"EXCEPTION_IN_PAGE_ERROR"),
        EXCEPTION_INT_DIVIDE_BY_ZERO => Kind::Name(b"EXCEPTION_INT_DIVIDE_BY_ZERO"),
        EXCEPTION_STACK_OVERFLOW => Kind::Name(b"EXCEPTION_STACK_OVERFLOW, full stack"),
        STATUS_FATAL_APP_EXIT => Kind::Name(b"SIGABRT"),
        STATUS_HEAP_CORRUPTION => Kind::Name(b"STATUS_HEAP_CORRUPTION"),
        code => Kind::Number(code.cast_unsigned()),
    };
    #[allow(unsafe_code)]
    // SAFETY: the system or `crash-handler` made it for this exception, and it is
    // there until the handler returns.
    let pointers = unsafe { context.exception_pointers.as_ref() };
    #[allow(unsafe_code)]
    // SAFETY: as above.
    let record = pointers.and_then(|pointers| unsafe { pointers.ExceptionRecord.as_ref() });
    #[allow(unsafe_code)]
    // SAFETY: as above.
    let registers = pointers.and_then(|pointers| unsafe { pointers.ContextRecord.as_ref() });
    let is_access = [EXCEPTION_ACCESS_VIOLATION, EXCEPTION_IN_PAGE_ERROR];
    let wanted = record
        .filter(|record| is_access.contains(&record.ExceptionCode) && record.NumberParameters > 1)
        // After whether it was read or written.
        .map(|record| record.ExceptionInformation[1])
        // Not an address: the processor does not say which one it was.
        .filter(|&address| address != usize::MAX);
    Fault {
        kind,
        instruction: registers.map(|registers| registers.Rip),
        wanted: wanted.map(|address| address as u64),
    }
}

/// Where the program or library is in memory that has the code at `address`.
pub fn module_at(address: usize) -> Option<Range<u64>> {
    let mut module: HMODULE = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    #[allow(unsafe_code)]
    // SAFETY: with this flag the name is an address, which the system only
    // compares, and `module` is writable.
    let found = unsafe { GetModuleHandleExW(flags, address as *const u16, &raw mut module) };
    if found == 0 {
        return None;
    }
    let mut place = MODULEINFO {
        lpBaseOfDll: std::ptr::null_mut(),
        SizeOfImage: 0,
        EntryPoint: std::ptr::null_mut(),
    };
    let size = u32::try_from(size_of::<MODULEINFO>()).ok()?;
    #[allow(unsafe_code)]
    // SAFETY: it takes nothing and cannot fail.
    let process = unsafe { GetCurrentProcess() };
    #[allow(unsafe_code)]
    // SAFETY: `place` is writable and has this size. A module that is gone is an
    // error.
    let known = unsafe { K32GetModuleInformation(process, module, &raw mut place, size) };
    let start = place.lpBaseOfDll as u64;
    (known != 0).then_some(start..start + u64::from(place.SizeOfImage))
}

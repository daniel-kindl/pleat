//! The host functions on slices. `raw` has them as the target calls them.

#[cfg(not(target_family = "wasm"))]
#[path = "binding/native.rs"]
mod raw;
#[cfg(target_family = "wasm")]
#[path = "binding/wasm.rs"]
mod raw;

#[cfg(not(target_family = "wasm"))]
pub use raw::{HostTable, PluginTable, enter};

/// A length as the ABI has it. No message is near 4 GiB; the host refuses
/// what a longer slice becomes.
fn length(slice: &[u8]) -> u32 {
    u32::try_from(slice.len()).unwrap_or(u32::MAX)
}

const fn checked(status: i32) -> Result<(), i32> {
    if status == 0 { Ok(()) } else { Err(status) }
}

/// Runs a request and returns the length of its result, or a status.
pub fn request(call: u64, kind: u32, input: &[u8]) -> Result<u32, i32> {
    let mut result = 0;
    #[allow(unsafe_code)]
    // SAFETY: the pointers are those of `input` and `result`, which live
    // during the call.
    let status =
        unsafe { raw::request(call, kind, input.as_ptr(), length(input), &raw mut result) };
    checked(status).map(|()| result)
}

/// Copies the start of the result of the last request.
pub fn result_read(call: u64, buffer: &mut [u8]) -> Result<usize, i32> {
    let (mut copied, capacity) = (0, length(buffer));
    #[allow(unsafe_code)]
    // SAFETY: the pointers are those of `buffer`, with its length, and
    // `copied`, which live during the call.
    let status =
        unsafe { raw::result_read(call, 0, buffer.as_mut_ptr(), capacity, &raw mut copied) };
    checked(status).map(|()| copied as usize)
}

/// Copies the start of the invocation's input.
pub fn input_read(call: u64, buffer: &mut [u8]) -> Result<usize, i32> {
    let (mut copied, capacity) = (0, length(buffer));
    #[allow(unsafe_code)]
    // SAFETY: as in `result_read`.
    let status =
        unsafe { raw::input_read(call, 0, buffer.as_mut_ptr(), capacity, &raw mut copied) };
    checked(status).map(|()| copied as usize)
}

/// Appends to the output of the invocation.
pub fn output_write(call: u64, data: &[u8]) -> Result<(), i32> {
    #[allow(unsafe_code)]
    // SAFETY: the pointer is that of `data`, with its length.
    let status = unsafe { raw::output_write(call, data.as_ptr(), length(data)) };
    checked(status)
}

/// Whether the host wants the call to end: 1, 0 or a status.
pub fn is_cancelled(call: u64) -> i32 {
    #[allow(unsafe_code)]
    // SAFETY: it takes no pointer.
    let answer = unsafe { raw::is_cancelled(call) };
    answer
}

/// Writes to the local log.
pub fn log(call: u64, level: u32, message: &[u8]) -> Result<(), i32> {
    #[allow(unsafe_code)]
    // SAFETY: the pointer is that of `message`, with its length.
    let status = unsafe { raw::log(call, level, message.as_ptr(), length(message)) };
    checked(status)
}

/// Copies the message of the last request that failed.
pub fn error_get(call: u64, buffer: &mut [u8]) -> Result<usize, i32> {
    let (mut copied, capacity) = (0, length(buffer));
    #[allow(unsafe_code)]
    // SAFETY: as in `result_read`.
    let status = unsafe { raw::error_get(call, buffer.as_mut_ptr(), capacity, &raw mut copied) };
    checked(status).map(|()| copied as usize)
}

/// Sets the message of the error that the call is about to return.
pub fn error_set(call: u64, message: &[u8]) -> Result<(), i32> {
    #[allow(unsafe_code)]
    // SAFETY: the pointer is that of `message`, with its length.
    let status = unsafe { raw::error_set(call, message.as_ptr(), length(message)) };
    checked(status)
}

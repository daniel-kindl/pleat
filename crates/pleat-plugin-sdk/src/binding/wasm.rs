//! The imports of a WASM plugin (`docs/abi/v1.md`, section 10). A module
//! imports only what the plugin uses.

#[allow(unsafe_code)]
#[link(wasm_import_module = "pleat_v1")]
unsafe extern "C" {
    pub fn input_read(call: u64, offset: u32, at: *mut u8, capacity: u32, copied: *mut u32) -> i32;
    pub fn output_write(call: u64, data: *const u8, length: u32) -> i32;
    pub fn error_set(call: u64, message: *const u8, length: u32) -> i32;
    pub fn error_get(call: u64, at: *mut u8, capacity: u32, copied: *mut u32) -> i32;
    pub fn is_cancelled(call: u64) -> i32;
    pub fn log(call: u64, level: u32, message: *const u8, length: u32) -> i32;
    pub fn request(call: u64, kind: u32, input: *const u8, length: u32, result: *mut u32) -> i32;
    pub fn result_read(call: u64, offset: u32, at: *mut u8, capacity: u32, copied: *mut u32)
    -> i32;
}

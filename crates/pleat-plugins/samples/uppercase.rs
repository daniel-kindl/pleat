//! The sample plugin as a native library in Rust (plan increment 9d): the
//! same command as `uppercase.wat` and `uppercase.c`, with nothing but the
//! standard library until the SDK exists (plan increment 11). `rustc` builds
//! it alone, so it is no part of the workspace: a plugin cannot speak a C
//! ABI without `unsafe`.

#![deny(warnings, unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};

const MANIFEST: &[u8] = br#"{
  "id": "example.upper",
  "name": "Upper case",
  "version": "0.1.0",
  "api": "0.1",
  "abi": 1,
  "kind": "native",
  "capabilities": ["document.read", "document.edit", "commands.register"],
  "activation": ["on_command:example.upper.run"],
  "contributes": {
    "commands": [{ "id": "example.upper.run", "title": "Upper case selection" }]
  }
}
"#;
/// The manifest blob: a header, the span of the JSON, and the JSON.
const BLOB: usize = 24 + MANIFEST.len();

#[used]
#[unsafe(link_section = ".pleatmd")]
static BLOB_BYTES: [u8; BLOB] = blob();

const fn blob() -> [u8; BLOB] {
    let mut blob = [0; BLOB];
    let words = [
        *b"PLMD",
        [1, 0, 0, 0],
        (BLOB as u32).to_le_bytes(),
        [0; 4],
        [24, 0, 0, 0],
        (MANIFEST.len() as u32).to_le_bytes(),
    ];
    let mut at = 0;
    while at < BLOB {
        blob[at] = if at < 24 {
            words[at / 4][at % 4]
        } else {
            MANIFEST[at - 24]
        };
        at += 1;
    }
    blob
}

#[repr(C)]
struct Header {
    magic: [u8; 4],
    version: u16,
    flags: u16,
    size: u32,
    reserved: u32,
}

/// `pleat_host_v1`; the functions that the plugin does not use have no type.
#[repr(C)]
struct Host {
    header: Header,
    input_read: unsafe extern "C" fn(u64, u32, *mut u8, u32, *mut u32) -> i32,
    output_write: *const c_void,
    error_set: unsafe extern "C" fn(u64, *const u8, u32) -> i32,
    error_get: unsafe extern "C" fn(u64, *mut u8, u32, *mut u32) -> i32,
    is_cancelled: *const c_void,
    log: *const c_void,
    request: unsafe extern "C" fn(u64, u32, *const u8, u32, *mut u32) -> i32,
    result_read: unsafe extern "C" fn(u64, u32, *mut u8, u32, *mut u32) -> i32,
}

#[repr(C)]
struct Plugin {
    header: Header,
    activate: extern "C" fn(u64) -> i32,
    deactivate: extern "C" fn(u64) -> i32,
    invoke: extern "C" fn(u64, u32, u32) -> i32,
}

static PLUGIN: Plugin = Plugin {
    header: Header {
        magic: *b"PPLG",
        version: 1,
        flags: 0,
        size: size_of::<Plugin>() as u32,
        reserved: 0,
    },
    activate,
    deactivate,
    invoke,
};
static HOST: AtomicPtr<Host> = AtomicPtr::new(std::ptr::null_mut());

/// # Safety
///
/// The host calls it once, with its table and a place for the plugin's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleat_plugin_v1_entry(
    host: *const c_void,
    plugin: *mut *const c_void,
) -> i32 {
    HOST.store(host.cast_mut().cast(), Ordering::Release);
    // SAFETY: the host gives a valid place.
    unsafe { *plugin = (&raw const PLUGIN).cast() };
    0
}

fn host() -> &'static Host {
    // SAFETY: the host calls the entry function first, and its table stays
    // valid until the library is unloaded.
    unsafe { &*HOST.load(Ordering::Acquire) }
}

/// Reads all bytes that `read` gives, at most `room`.
fn pull(room: usize, read: impl Fn(*mut u8, u32, *mut u32) -> i32) -> Result<Vec<u8>, i32> {
    let mut bytes = vec![0; room];
    let mut length = 0;
    match read(bytes.as_mut_ptr(), room as u32, &mut length) {
        0 => {
            bytes.truncate(length as usize);
            Ok(bytes)
        }
        status => Err(status),
    }
}

/// Runs a request and returns its result. On an error, passes the host's
/// message on.
fn ask(call: u64, kind: u32, input: &[u8]) -> Result<Vec<u8>, i32> {
    let mut length = 0;
    // SAFETY: the pointers are valid for the call.
    let status =
        unsafe { (host().request)(call, kind, input.as_ptr(), input.len() as u32, &mut length) };
    if status == 0 {
        // SAFETY: `pull` gives a buffer of that capacity.
        return pull(length as usize, |at, room, out| unsafe {
            (host().result_read)(call, 0, at, room, out)
        });
    }
    // SAFETY: as above.
    let message = pull(4096, |at, room, out| unsafe {
        (host().error_get)(call, at, room, out)
    });
    if let Ok(message) = message {
        // SAFETY: the pointer and the length are those of `message`.
        unsafe { (host().error_set)(call, message.as_ptr(), message.len() as u32) };
    }
    Err(status)
}

extern "C" fn activate(call: u64) -> i32 {
    let command = br#"{"point":"command","id":"example.upper.run","title":"Upper case selection"}"#;
    ask(call, 0x0201, command).err().unwrap_or(0)
}

extern "C" fn deactivate(_call: u64) -> i32 {
    0
}

extern "C" fn invoke(call: u64, _kind: u32, input_length: u32) -> i32 {
    uppercase(call, input_length as usize).err().unwrap_or(0)
}

fn word(record: &[u8], at: usize) -> u64 {
    record[at..at + 8]
        .iter()
        .rev()
        .fold(0, |word, &byte| word << 8 | u64::from(byte))
}

/// Uppercases the selection, one text chunk after the other.
fn uppercase(call: u64, input_length: usize) -> Result<(), i32> {
    // SAFETY: `pull` gives a buffer of that capacity.
    let command = pull(input_length, |at, room, out| unsafe {
        (host().input_read)(call, 0, at, room, out)
    })?;
    // The selection's anchor and head come in either order.
    let (anchor, head) = (word(&command, 32), word(&command, 40));
    let (mut start, end) = (anchor.min(head), anchor.max(head));
    while start < end {
        let mut range = b"PRNG\x01\0\0\0\x30\0\0\0\0\0\0\0".to_vec();
        // The document, and revision 0 for the current one.
        for field in [word(&command, 16), 0, start, end] {
            range.extend(field.to_le_bytes());
        }
        let chunk = ask(call, 0x0101, &range)?;
        let (chunk_start, chunk_end) = (word(&chunk, 32), word(&chunk, 40));
        let text = (word(&chunk, 56) & 0xffff_ffff) as usize;
        let length = (word(&chunk, 56) >> 32) as usize;
        // An edit of one entry has the text at the same offset.
        let mut edit = b"PEDT".to_vec();
        edit.extend(&chunk[4..32]);
        for field in [1, chunk_start, chunk_end, word(&chunk, 56)] {
            edit.extend(field.to_le_bytes());
        }
        edit.extend(chunk[text..text + length].to_ascii_uppercase());
        ask(call, 0x0102, &edit)?;
        start = chunk_end;
    }
    Ok(())
}

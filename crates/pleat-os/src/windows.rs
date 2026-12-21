//! Windows: `QueryPerformanceCounter`, `SendInput`, `ReplaceFileW` and
//! `MoveFileExW`.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};

use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, ReplaceFileW,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_X,
};

pub fn mono_now_ns() -> Option<u64> {
    let mut ticks = 0;
    #[allow(unsafe_code)]
    // SAFETY: `ticks` is a valid, writable i64 for the whole call.
    let counted = unsafe { QueryPerformanceCounter(&raw mut ticks) } != 0;
    let mut frequency = 0;
    #[allow(unsafe_code)]
    // SAFETY: `frequency` is a valid, writable i64 for the whole call.
    let known = unsafe { QueryPerformanceFrequency(&raw mut frequency) } != 0;
    if !counted || !known || frequency <= 0 || ticks < 0 {
        return None;
    }
    let nanos = i128::from(ticks) * 1_000_000_000 / i128::from(frequency);
    u64::try_from(nanos).ok()
}

pub struct Injector;

impl Injector {
    #[allow(clippy::unnecessary_wraps)]
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }

    #[allow(clippy::unused_self)]
    pub fn type_key(&mut self) -> Result<u64, String> {
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        let size =
            i32::try_from(std::mem::size_of::<INPUT>()).map_err(|error| error.to_string())?;
        let count = u32::try_from(inputs.len()).map_err(|error| error.to_string())?;
        let input = mono_now_ns().ok_or("the performance counter cannot be read")?;
        #[allow(unsafe_code)]
        // SAFETY: `inputs` holds `count` valid INPUT values of `size` bytes
        // and outlives the call.
        let sent = unsafe { SendInput(count, inputs.as_ptr(), size) };
        if sent != count {
            if sent == 1 {
                // Only the press went through: release X, or it stays down.
                let release = [key(KEYEVENTF_KEYUP)];
                #[allow(unsafe_code)]
                // SAFETY: `release` holds one valid INPUT value of `size`
                // bytes and outlives the call.
                let _ = unsafe { SendInput(1, release.as_ptr(), size) };
            }
            return Err(format!(
                "SendInput took {sent} of {count} events: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(input)
    }
}

fn key(flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_X,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// The path as a NUL-terminated UTF-16 string, as the wide Win32 calls take.
/// The path as a NUL-terminated UTF-16 string in the extended form
/// (`\\?\C:\...` or `\\?\UNC\server\...`), which the wide calls take
/// past `MAX_PATH` without the long-path opt-in.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let absolute: Vec<u16> = std::path::absolute(path)?
        .as_os_str()
        .encode_wide()
        .collect();
    let text = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let mut extended = if absolute.starts_with(&text(r"\\?\")) {
        absolute
    } else if let Some(share) = absolute.strip_prefix(text(r"\\").as_slice()) {
        [text(r"\\?\UNC\").as_slice(), share].concat()
    } else {
        [text(r"\\?\").as_slice(), &absolute].concat()
    };
    extended.push(0);
    Ok(extended)
}

pub fn replace_file(target: &Path, replacement: &Path, backup: &Path) -> io::Result<()> {
    let target = wide(target)?;
    let replacement = wide(replacement)?;
    let backup = wide(backup)?;
    #[allow(unsafe_code)]
    // SAFETY: the three names are NUL-terminated UTF-16 buffers that live
    // until the call returns. The exclude and reserved arguments are null,
    // which ReplaceFileW allows.
    let replaced = unsafe {
        ReplaceFileW(
            target.as_ptr(),
            replacement.as_ptr(),
            backup.as_ptr(),
            0,
            ptr::null(),
            ptr::null(),
        )
    } != 0;
    if replaced {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn move_new_file(from: &Path, to: &Path) -> io::Result<()> {
    let from = wide(from)?;
    let to = wide(to)?;
    #[allow(unsafe_code)]
    // SAFETY: both names are NUL-terminated UTF-16 buffers that live until
    // the call returns.
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0;
    if moved {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A protected access list: full access for the file's owner and for the
/// system, nothing inherited from the folder.
const PRIVATE_FILE: &str = "D:P(A;;FA;;;OW)(A;;FA;;;SY)";

pub fn create_private_file(path: &Path) -> io::Result<File> {
    let sddl: Vec<u16> = PRIVATE_FILE.encode_utf16().chain(Some(0)).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    #[allow(unsafe_code)]
    // SAFETY: `sddl` is a NUL-terminated UTF-16 string that lives until the
    // call returns; `descriptor` is a valid place for the returned pointer,
    // and the size output may be null.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor,
            ptr::null_mut(),
        )
    } != 0;
    if !converted {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(u32::MAX),
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let name = wide(path)?;
    #[allow(unsafe_code)]
    // SAFETY: `name` is a NUL-terminated UTF-16 string and `attributes`
    // points to the descriptor converted above; both live until the call
    // returns. The template handle may be null.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            0,
            &raw const attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    let created = if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(handle)
    };
    #[allow(unsafe_code)]
    // SAFETY: `descriptor` was allocated by the conversion above with
    // LocalAlloc, is freed once, and is not used after this.
    unsafe {
        LocalFree(descriptor);
    }
    let handle = created?;
    #[allow(unsafe_code)]
    // SAFETY: `handle` is a valid file handle that CreateFileW just
    // returned; the File becomes its only owner and closes it.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub fn file_id(file: &File) -> io::Result<(u32, u64)> {
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    #[allow(unsafe_code)]
    // SAFETY: the handle belongs to `file`, which stays open for the call;
    // `information` is a valid, writable struct of the expected type.
    let read =
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut information) } != 0;
    if !read {
        return Err(io::Error::last_os_error());
    }
    let index =
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow);
    Ok((information.dwVolumeSerialNumber, index))
}

pub fn file_id_at(path: &Path) -> io::Result<(u32, u64)> {
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    file_id(&file)
}

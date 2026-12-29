//! Windows: `QueryPerformanceCounter`, `SendInput`, `ReplaceFileW`,
//! `MoveFileExW` and named pipes.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{
    ERROR_PIPE_CONNECTED, ERROR_SUCCESS, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Globalization::lstrlenW;
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED,
    FILE_READ_ATTRIBUTES, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, PIPE_ACCESS_DUPLEX, ReplaceFileW, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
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

/// Memory that a Win32 call allocated with `LocalAlloc`, freed once.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: the pointer came from a call that allocates with
        // LocalAlloc and passes the ownership on; this is its only owner.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// The security descriptor that the string form `sddl` describes.
fn descriptor(sddl: &str) -> io::Result<Local> {
    let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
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
    if converted {
        Ok(Local(descriptor))
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Attributes of a new object with `descriptor`, which must outlive them.
fn attributes(descriptor: &Local) -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(u32::MAX),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    }
}

pub fn create_private_file(path: &Path) -> io::Result<File> {
    let descriptor = descriptor(PRIVATE_FILE)?;
    let attributes = attributes(&descriptor);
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
    owned_file(handle)
}

/// The new file or pipe `handle`, or the error of the call that failed to
/// create it.
fn owned_file(handle: windows_sys::Win32::Foundation::HANDLE) -> io::Result<File> {
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    #[allow(unsafe_code)]
    // SAFETY: `handle` is a valid handle that the caller just created; the
    // File becomes its only owner and closes it.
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

pub fn path_of(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0_u16; 512];
    loop {
        let size = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // With the letter of the drive (VOLUME_NAME_DOS, which is 0 too).
        let flags = FILE_NAME_NORMALIZED;
        #[allow(unsafe_code)]
        // SAFETY: the handle belongs to `file`, which stays open for the call;
        // `buffer` has room for `size` characters.
        let length = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), size, flags)
        };
        // The length, or the size that the buffer needs if it is too small.
        let length = usize::try_from(length).map_err(io::Error::other)?;
        match buffer.get(..length) {
            Some([]) => return Err(io::Error::last_os_error()),
            Some(path) if length < buffer.len() => return Ok(OsString::from_wide(path).into()),
            _ => buffer.resize(length + 1, 0),
        }
    }
}

pub fn file_id_at(path: &Path) -> io::Result<(u32, u64)> {
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    file_id(&file)
}

/// The bytes a pipe holds before a write waits for the reader.
const PIPE_BUFFER: u32 = 16 * 1024;

fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

pub fn create_pipe(name: &str, first: bool) -> io::Result<File> {
    // The user by name, not as OW: an elevated process's objects belong to
    // the Administrators group unless the descriptor names the owner.
    let user = own_user()?;
    let descriptor = descriptor(&format!("O:{user}D:P(A;;GA;;;{user})"))?;
    let attributes = attributes(&descriptor);
    let path: Vec<u16> = pipe_path(name).encode_utf16().chain(Some(0)).collect();
    let first = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    #[allow(unsafe_code)]
    // SAFETY: `path` is a NUL-terminated UTF-16 string and `attributes`
    // points to the descriptor above; both live until the call returns.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUFFER,
            PIPE_BUFFER,
            0,
            &raw const attributes,
        )
    };
    owned_file(handle)
}

pub fn wait_for_client(pipe: &File) -> io::Result<()> {
    #[allow(unsafe_code)]
    // SAFETY: the handle belongs to `pipe`, which stays open for the call. It
    // was created without FILE_FLAG_OVERLAPPED, so the overlapped argument
    // is null.
    let connected = unsafe { ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) } != 0;
    if connected {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    // The client came between the creation of the pipe and this call.
    if error.raw_os_error().map(i32::cast_unsigned) == Some(ERROR_PIPE_CONNECTED) {
        Ok(())
    } else {
        Err(error)
    }
}

pub fn bytes_waiting(pipe: &File) -> io::Result<u32> {
    let mut waiting = 0;
    #[allow(unsafe_code)]
    // SAFETY: the handle belongs to `pipe`, which stays open for the call;
    // no data is copied, so the buffer is null with size 0; `waiting` is
    // writable, and the outputs not asked for may be null.
    let looked = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            &raw mut waiting,
            ptr::null_mut(),
        )
    } != 0;
    if looked {
        Ok(waiting)
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn open_pipe(name: &str) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(pipe_path(name))
}

pub fn is_own_pipe(pipe: &File) -> io::Result<bool> {
    let mut owner: PSID = ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    #[allow(unsafe_code)]
    // SAFETY: the handle belongs to `pipe`, which stays open for the call;
    // `owner` and `descriptor` are valid places for the returned pointers,
    // and the outputs not asked for may be null.
    let status = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    // `owner` points into the descriptor: free it after the last use.
    let _descriptor = Local(descriptor);
    if owner.is_null() {
        return Ok(false);
    }
    Ok(sid_text(owner)? == own_user()?)
}

/// The security identifier of this process's user, as text (`S-1-5-...`).
fn own_user() -> io::Result<String> {
    let mut token = ptr::null_mut();
    #[allow(unsafe_code)]
    // SAFETY: GetCurrentProcess takes no argument and returns a constant
    // that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    #[allow(unsafe_code)]
    // SAFETY: `process` is this process; `token` is a valid place for the
    // returned handle.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } != 0;
    if !opened {
        return Err(io::Error::last_os_error());
    }
    #[allow(unsafe_code)]
    // SAFETY: `token` is the valid handle just opened; this is its only
    // owner and closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // A TOKEN_USER and its identifier, at most 68 bytes, in u64s for the
    // alignment of the pointer in it.
    let mut buffer = [0_u64; 32];
    let mut size = 0;
    #[allow(unsafe_code)]
    // SAFETY: `buffer` is writable for the given number of bytes, `size` is
    // writable, and `token` is open; all live until the call returns.
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            u32::try_from(size_of_val(&buffer)).unwrap_or(0),
            &raw mut size,
        )
    } != 0;
    if !read {
        return Err(io::Error::last_os_error());
    }
    #[allow(unsafe_code)]
    // SAFETY: the call above filled `buffer` with a TOKEN_USER, for which it
    // is large and aligned enough.
    let user = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read() };
    // The identifier is in `buffer`, which lives until the end of this
    // function.
    sid_text(user.User.Sid)
}

/// The security identifier as text. `sid` must point to a valid one, from
/// one of the calls above.
fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = ptr::null_mut();
    #[allow(unsafe_code)]
    // SAFETY: `sid` points to a valid identifier, as the callers in this
    // module ensure; `text` is a valid place for the returned pointer.
    let converted = unsafe { ConvertSidToStringSidW(sid, &raw mut text) } != 0;
    if !converted {
        return Err(io::Error::last_os_error());
    }
    let owned = Local(text.cast());
    #[allow(unsafe_code)]
    // SAFETY: the call above returned a NUL-terminated string.
    let length = unsafe { lstrlenW(text) };
    let length = usize::try_from(length).map_err(io::Error::other)?;
    #[allow(unsafe_code)]
    // SAFETY: the string has `length` characters before its NUL and lives
    // until `owned` is dropped, after the copy below.
    let characters = unsafe { std::slice::from_raw_parts(text, length) };
    let copied = String::from_utf16_lossy(characters);
    drop(owned);
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::{
        bytes_waiting, create_pipe, is_own_pipe, open_pipe, own_user, path_of, wait_for_client,
    };

    #[test]
    fn an_open_file_says_where_it_is() -> std::io::Result<()> {
        let short = std::env::temp_dir().join(format!("pleat-os-path-{}", std::process::id()));
        std::fs::create_dir_all(&short)?;
        let short = short.canonicalize()?;
        // Longer than the first buffer.
        let long = (0..4).fold(short.clone(), |path, _| path.join("a".repeat(200)));
        std::fs::create_dir_all(&long)?;
        for place in [&short, &long] {
            let file = place.join("file");
            assert_eq!(path_of(&std::fs::File::create(&file)?)?, file);
        }
        std::fs::remove_dir_all(short)
    }

    #[test]
    fn a_pipe_is_this_users_and_has_one_first_instance() -> std::io::Result<()> {
        assert!(own_user()?.starts_with("S-1-"), "{}", own_user()?);
        let name = format!("pleat-os-test-{}", std::process::id());
        assert_eq!(
            open_pipe(&name).err().map(|error| error.kind()),
            Some(std::io::ErrorKind::NotFound)
        );
        let pipe = create_pipe(&name, true)?;
        assert!(create_pipe(&name, true).is_err());
        let client = open_pipe(&name)?;
        wait_for_client(&pipe)?;
        assert!(is_own_pipe(&client)?);
        assert_eq!(bytes_waiting(&pipe)?, 0);
        std::io::Write::write_all(&mut &client, b"abc")?;
        assert_eq!(bytes_waiting(&pipe)?, 3);
        // The end of the last instance releases the name.
        drop(client);
        // What was sent can still be read; then the pipe is broken.
        assert_eq!(bytes_waiting(&pipe)?, 3);
        std::io::Read::read_exact(&mut &pipe, &mut [0; 3])?;
        assert_eq!(
            bytes_waiting(&pipe).err().map(|error| error.kind()),
            Some(std::io::ErrorKind::BrokenPipe)
        );
        drop(pipe);
        drop(create_pipe(&name, true)?);
        Ok(())
    }
}

//! Loads a library from bytes that were checked before. `dlopen` and
//! `LoadLibrary` take a path and read the file again, so another file could
//! take its place in between; each system needs its own way to rule that
//! out (R-025).

use std::path::Path;

use crate::table::Entry;
use crate::{ENTRY_SYMBOL, LoadError};

/// A loaded library, which nothing unloads.
#[cfg(any(target_os = "linux", windows))]
pub struct Library(std::mem::ManuallyDrop<libloading::Library>);

#[cfg(any(target_os = "linux", windows))]
impl Library {
    /// The plugin's entry function.
    pub fn entry(&self) -> Result<Entry, LoadError> {
        #[allow(unsafe_code)]
        // SAFETY: the ABI gives the symbol of this name the type `Entry`.
        // The library stays loaded, so the function may outlive `self`.
        let entry = unsafe { self.0.get::<Option<Entry>>(ENTRY_SYMBOL.as_bytes()) };
        entry
            .ok()
            .and_then(|entry| *entry)
            .ok_or(LoadError::NoEntry)
    }
}

#[cfg(any(target_os = "linux", windows))]
fn failed(what: &str, error: &dyn std::error::Error) -> LoadError {
    // libloading keeps what the system says in the source.
    let reason = error
        .source()
        .map_or_else(|| error.to_string(), ToString::to_string);
    LoadError::Load(format!("{what}: {reason}"))
}

/// Loads a sealed copy of `checked` in memory, so the file at `_file` no
/// longer matters. Each load is a new copy with its own state.
#[cfg(target_os = "linux")]
pub fn load(_file: &Path, checked: &[u8]) -> Result<Library, LoadError> {
    use std::io::Write;
    use std::mem::ManuallyDrop;
    use std::os::fd::AsRawFd;

    let copy_failed = |error: std::io::Error| failed("cannot copy the library", &error);
    let mut copy = memory_file().map_err(copy_failed)?;
    copy.write_all(checked).map_err(copy_failed)?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    #[allow(unsafe_code)]
    // SAFETY: `copy` is an open memory file; F_ADD_SEALS takes an int.
    let sealed = unsafe { libc::fcntl(copy.as_raw_fd(), libc::F_ADD_SEALS, seals) };
    if sealed == -1 {
        return Err(copy_failed(std::io::Error::last_os_error()));
    }
    let path = format!("/proc/self/fd/{}", copy.as_raw_fd());
    #[allow(unsafe_code)]
    // SAFETY: this runs the library's load-time code. The caller loads only
    // what the user trusts to run in this process.
    let library = unsafe { libloading::Library::new(path) };
    let library = library.map_err(|error| failed("the library cannot load", &error))?;
    // The loader knows a library by its path: with the number of this file
    // free again, the next library would get this one's code.
    let _ = ManuallyDrop::new(copy);
    Ok(Library(ManuallyDrop::new(library)))
}

/// An empty file in memory that can be sealed.
#[cfg(target_os = "linux")]
fn memory_file() -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;

    let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
    // Nobody can run the file as a program, which some systems insist on.
    // Kernels before 6.3 do not know the flag.
    for flags in [flags | libc::MFD_NOEXEC_SEAL, flags] {
        #[allow(unsafe_code)]
        // SAFETY: the name is a NUL-terminated string.
        let file = unsafe { libc::memfd_create(c"pleat-plugin".as_ptr(), flags) };
        if file != -1 {
            #[allow(unsafe_code)]
            // SAFETY: `file` is a new descriptor that nothing else owns.
            return Ok(unsafe { std::fs::File::from_raw_fd(file) });
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EINVAL) {
            return Err(error);
        }
    }
    Err(std::io::Error::last_os_error())
}

/// Opens `file` to read while nobody can write, rename or delete it. `new` is
/// the handle that wrote it, if it is new. One of the handles is open all the
/// time, so nobody can delete the file. Somebody could write to it before the
/// last one opens: the caller compares the content after that.
#[cfg(windows)]
pub fn hold(file: &Path, new: Option<std::fs::File>) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;

    const SHARE_READ: u32 = 1;
    const SHARE_WRITE: u32 = 2;

    let open = |share| {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).share_mode(share).open(file)
    };
    let Some(new) = new else {
        return open(SHARE_READ);
    };
    // It has to allow the handle that wrote the file.
    let between = open(SHARE_READ | SHARE_WRITE)?;
    drop(new);
    let held = open(SHARE_READ);
    drop(between);
    held
}

/// Loads `file`, or a copy of `checked` if the file is not that any more or if
/// this process loaded it before, so each load has its own state. An open handle keeps everybody from writing, renaming
/// or deleting the loaded file, after another look at its content.
#[cfg(windows)]
pub fn load(file: &Path, checked: &[u8]) -> Result<Library, LoadError> {
    use std::io::Read;
    use std::mem::ManuallyDrop;

    use libloading::os::windows::{
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, Library as WindowsLibrary,
    };

    let read_failed = |error: std::io::Error| failed("cannot read the library", &error);
    // Without links, so none can lead elsewhere later.
    let file = crate::image::resolved(file).map_err(read_failed)?;
    let (file, new) = crate::image::own_file(&file, checked)
        .map_err(|error| failed("cannot copy the library", &error))?;
    let mut held = hold(&file, new).map_err(read_failed)?;
    let mut content = Vec::new();
    held.read_to_end(&mut content).map_err(read_failed)?;
    if content != checked {
        return Err(LoadError::Load(
            "the library changed on disk after Pleat checked it: restart Pleat".to_owned(),
        ));
    }
    // Not the current folder and not PATH: only the plugin's own folder and
    // the system's have libraries that it may need.
    let folders = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    #[allow(unsafe_code)]
    // SAFETY: this runs the library's load-time code. The caller loads only
    // what the user trusts to run in this process.
    let library = unsafe { WindowsLibrary::load_with_flags(&file, folders) };
    let library = library.map_err(|error| failed("the library cannot load", &error))?;
    drop(held);
    Ok(Library(ManuallyDrop::new(library.into())))
}

/// There is no such system for native plugins (R-003).
#[cfg(not(any(target_os = "linux", windows)))]
pub enum Library {}

#[cfg(not(any(target_os = "linux", windows)))]
impl Library {
    pub fn entry(&self) -> Result<Entry, LoadError> {
        match *self {}
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn load(_file: &Path, _checked: &[u8]) -> Result<Library, LoadError> {
    Err(LoadError::Load(
        "native plugins need Linux or Windows".to_owned(),
    ))
}

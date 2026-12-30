//! OS calls of Pleat that have no safe API: the monotonic clock that the
//! benchmark harness and the editor share, OS-level key injection (uinput on
//! Linux, `SendInput` on Windows; plan increment 4d), replacing a file on
//! Windows and keeping its access list on Linux (plan increment 8b), who is at
//! the other end of a local connection (plan increment 8f), and the report of a
//! fault that ends the process (plan increment 14h).
//!
//! This is the only crate of the workspace that may use `unsafe` (project
//! exception in `AGENTS.md`). Each unsafe block does one FFI call and states
//! why it is sound.

// Not in a build of `cargo fuzz`: `crash-handler` and AddressSanitizer both take the
// place of `pthread_create`, and then no thread starts.
#[cfg(all(any(target_os = "linux", windows), not(fuzzing)))]
pub mod fault;
#[cfg(not(all(any(target_os = "linux", windows), not(fuzzing))))]
#[path = "fault/other.rs"]
pub mod fault;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

/// The monotonic clock that separate processes share, in nanoseconds from an
/// unspecified start: `CLOCK_MONOTONIC` on Linux, which `std::time::Instant`
/// also reads, and `QueryPerformanceCounter` on Windows, which `Instant`
/// also reads. `None` where the clock cannot be read or on other systems.
#[must_use]
pub fn mono_now_ns() -> Option<u64> {
    #[cfg(any(target_os = "linux", windows))]
    {
        platform::mono_now_ns()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Replaces the existing file `target` with `replacement`, in one step:
/// `ReplaceFileW`, which keeps the target's attributes, security
/// descriptor and creation time, as a save should. The old file goes to
/// `backup`, so that a failure in the middle never deletes it.
///
/// # Errors
///
/// The OS error, for example when the target is read-only or in use. With
/// `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2` (1177) the old file is at `backup`;
/// otherwise both files keep their names.
#[cfg(windows)]
pub fn replace_file(
    target: &std::path::Path,
    replacement: &std::path::Path,
    backup: &std::path::Path,
) -> std::io::Result<()> {
    platform::replace_file(target, replacement, backup)
}

/// Open flags that make opening a file return at once and leave the
/// process's terminal alone: `O_NONBLOCK | O_NOCTTY`. A save opens the file
/// it replaces with them, so a FIFO swapped in for it cannot block.
#[cfg(target_os = "linux")]
pub const OPEN_WITHOUT_WAITING: i32 = libc::O_NONBLOCK | libc::O_NOCTTY;

/// Open flags for a folder: [`OPEN_WITHOUT_WAITING`] and `O_DIRECTORY`, so
/// anything but a folder fails at once.
#[cfg(target_os = "linux")]
pub const OPEN_FOLDER_WITHOUT_WAITING: i32 = OPEN_WITHOUT_WAITING | libc::O_DIRECTORY;

/// An open flag that refuses a link in place of the last name of a path.
#[cfg(target_os = "linux")]
pub const OPEN_WITHOUT_LINK: i32 = libc::O_NOFOLLOW;

/// Open flags for a folder that is only a place to look up names from. It need
/// not be readable, and reading it takes another open.
#[cfg(target_os = "linux")]
pub const OPEN_FOLDER_AS_PLACE: i32 = libc::O_PATH | libc::O_DIRECTORY;

/// Open flags for whatever the last name of a path is, also a link itself. It is
/// not read and waits for nothing.
#[cfg(target_os = "linux")]
pub const OPEN_PLACE_WITHOUT_LINK: i32 = libc::O_PATH | libc::O_NOFOLLOW;

/// Gives `to` the POSIX access list of `from`: a save's temporary file
/// takes the old file's named-user and named-group entries, which its mode
/// cannot carry. When `from` has none, `to` loses any it inherited from its
/// folder's default list.
///
/// # Errors
///
/// The OS error when the list cannot be read or set. A file without one, or
/// on a file system without them, is not an error.
#[cfg(target_os = "linux")]
pub fn copy_access_list(from: &std::fs::File, to: &std::fs::File) -> std::io::Result<()> {
    platform::copy_access_list(from, to)
}

/// Creates the new file `path` for writing, readable and writable by its
/// owner and the system only, whatever the folder's inherited permissions
/// say: the temporary file of a save that replaces a private document.
///
/// # Errors
///
/// The OS error, also when a file at `path` exists.
#[cfg(windows)]
pub fn create_private_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    platform::create_private_file(path)
}

/// The volume serial number and the file id of an open file: which file it
/// is. NTFS file ids carry a sequence number, so a file made later in its
/// place gets another id.
///
/// # Errors
///
/// The OS error.
#[cfg(windows)]
pub fn file_id(file: &std::fs::File) -> std::io::Result<(u32, u64)> {
    platform::file_id(file)
}

/// Where an open file or folder is now, without a link on the way:
/// `GetFinalPathNameByHandleW`. It is spelled as `std::fs::canonicalize` does.
///
/// # Errors
///
/// The OS error.
#[cfg(windows)]
pub fn path_of(file: &std::fs::File) -> std::io::Result<std::path::PathBuf> {
    platform::path_of(file)
}

/// The volume serial number and the file id of the file at `path` itself:
/// a symbolic link or other reparse point there is not followed, so it has
/// its own id, never the id of the file it points to.
///
/// # Errors
///
/// The OS error.
#[cfg(windows)]
pub fn file_id_at(path: &std::path::Path) -> std::io::Result<(u32, u64)> {
    platform::file_id_at(path)
}

/// Moves `from` to the new path `to` and flushes the move to disk:
/// `MoveFileExW` with `MOVEFILE_WRITE_THROUGH`. It does not replace a file
/// at `to`.
///
/// # Errors
///
/// The OS error, also when a file at `to` exists.
#[cfg(windows)]
pub fn move_new_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    platform::move_new_file(from, to)
}

/// Whether the process at the other end of `stream` runs as this process's
/// user: `SO_PEERCRED`, which the kernel fills in when the connection is
/// made, or for the connecting side when the other one starts to listen.
///
/// # Errors
///
/// The OS error.
#[cfg(target_os = "linux")]
pub fn is_own_user(stream: &std::os::unix::net::UnixStream) -> std::io::Result<bool> {
    platform::is_own_user(stream)
}

/// Creates an instance of the named pipe `\\.\pipe\<name>`, which only
/// the current user can open, and only from this machine. With `first`, it
/// fails when the pipe exists already, whoever created it: the first
/// instance is a lock, which the OS releases when the process ends. The
/// pipe holds 16 KiB in each direction before a write waits for the reader.
///
/// # Errors
///
/// The OS error: access denied when the pipe exists.
#[cfg(windows)]
pub fn create_pipe(name: &str, first: bool) -> std::io::Result<std::fs::File> {
    platform::create_pipe(name, first)
}

/// Waits until a client opens this instance of a pipe.
///
/// # Errors
///
/// The OS error, also when a client came and went already.
#[cfg(windows)]
pub fn wait_for_client(pipe: &std::fs::File) -> std::io::Result<()> {
    platform::wait_for_client(pipe)
}

/// How many bytes wait to be read from `pipe`, without waiting for one.
///
/// # Errors
///
/// The OS error: a broken pipe when the other end is closed and everything
/// was read.
#[cfg(windows)]
pub fn bytes_waiting(pipe: &std::fs::File) -> std::io::Result<u32> {
    platform::bytes_waiting(pipe)
}

/// Opens the named pipe `\\.\pipe\<name>` as a client. Its server can
/// learn who this process is, but not act as this user.
///
/// # Errors
///
/// The OS error: not found when no process holds the pipe, access denied
/// when another user does, and `ERROR_PIPE_BUSY` (231) while every instance
/// has a client.
#[cfg(windows)]
pub fn open_pipe(name: &str) -> std::io::Result<std::fs::File> {
    platform::open_pipe(name)
}

/// Whether the current user owns `pipe`, as opened by [`open_pipe`]:
/// [`create_pipe`] makes the user the owner, and no other user can.
///
/// # Errors
///
/// The OS error.
#[cfg(windows)]
pub fn is_own_pipe(pipe: &std::fs::File) -> std::io::Result<bool> {
    platform::is_own_pipe(pipe)
}

/// Types the X key through the OS, as a keyboard would. The keys go to the
/// window with keyboard focus, whatever it is.
pub struct Injector {
    #[cfg(any(target_os = "linux", windows))]
    inner: platform::Injector,
}

impl Injector {
    /// Creates the injector. On Linux this creates a virtual keyboard through
    /// `/dev/uinput` and waits until the compositor can have picked it up.
    ///
    /// # Errors
    ///
    /// A message when the device cannot be created, for example without
    /// write access to `/dev/uinput`, or on other systems.
    pub fn new() -> Result<Self, String> {
        #[cfg(any(target_os = "linux", windows))]
        {
            Ok(Self {
                inner: platform::Injector::new()?,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Err("OS-level key injection needs Linux or Windows".to_owned())
        }
    }

    /// Presses and releases X once. Returns the input time on the clock of
    /// [`mono_now_ns`], taken right before the press is handed to the OS.
    ///
    /// # Errors
    ///
    /// A message when the OS does not take the key or the clock cannot be
    /// read.
    pub fn type_key(&mut self) -> Result<u64, String> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.inner.type_key()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Err("OS-level key injection needs Linux or Windows".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mono_now_ns;

    #[test]
    fn the_shared_clock_is_monotonic_and_matches_instant() {
        let Some(first) = mono_now_ns() else {
            return;
        };
        let start = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let second = mono_now_ns().unwrap_or(0);
        assert!(second >= first);
        // The same clock as Instant: the two spans agree within 5 ms.
        assert!((second - first).abs_diff(elapsed) < 5_000_000);
    }

    #[cfg(windows)]
    #[test]
    fn the_id_at_a_link_is_the_links_own() -> std::io::Result<()> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let folder =
            std::env::temp_dir().join(format!("pleat-os-id-{}-{nanos}", std::process::id()));
        // Created here, never reused: the test deletes only what it made.
        std::fs::create_dir(&folder)?;
        let file = folder.join("file.txt");
        let link = folder.join("link.txt");
        std::fs::write(&file, "text")?;
        match std::os::windows::fs::symlink_file(&file, &link) {
            // Symbolic links need Developer Mode or an elevated process.
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                std::fs::remove_dir_all(&folder)?;
                return Ok(());
            }
            result => result?,
        }
        let file_id = super::file_id(&std::fs::File::open(&file)?)?;
        assert_eq!(super::file_id_at(&file)?, file_id);
        assert_ne!(super::file_id_at(&link)?, file_id);
        std::fs::remove_dir_all(&folder)
    }
}

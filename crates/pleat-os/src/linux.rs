//! Linux: `clock_gettime`, a uinput virtual keyboard, a file's access list
//! and the user of a socket's peer.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use pleat_strings::os as strings;

/// `_IOW('U', 100, int)` and `_IOW('U', 101, int)` from `linux/uinput.h`.
const UI_SET_EVBIT: libc::Ioctl = 0x4004_5564;
const UI_SET_KEYBIT: libc::Ioctl = 0x4004_5565;
/// `_IOW('U', 3, struct uinput_setup)`: 92 bytes on every Linux target.
const UI_DEV_SETUP: libc::Ioctl = 0x405c_5503;
/// `_IO('U', 1)` and `_IO('U', 2)`.
const UI_DEV_CREATE: libc::Ioctl = 0x5501;
const UI_DEV_DESTROY: libc::Ioctl = 0x5502;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const SYN_REPORT: u16 = 0;
const KEY_X: u16 = 45;
const BUS_USB: u16 = 3;
/// A new input device reaches the compositor through udev and libinput,
/// which takes a moment; keys before that are lost.
const SETTLE: Duration = Duration::from_secs(1);

const _: () = assert!(std::mem::size_of::<libc::uinput_setup>() == 92);
/// The 64-bit layout of `struct input_event`, which [`event`] writes.
const _: () = assert!(std::mem::size_of::<libc::input_event>() == 24);

pub fn mono_now_ns() -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    #[allow(unsafe_code)]
    // SAFETY: `time` is a valid, writable `timespec` for the whole call.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) };
    if status != 0 {
        return None;
    }
    let seconds = u64::try_from(time.tv_sec).ok()?;
    let nanos = u64::try_from(time.tv_nsec).ok()?;
    seconds.checked_mul(1_000_000_000)?.checked_add(nanos)
}

pub struct Injector {
    device: File,
}

impl Injector {
    pub fn new() -> Result<Self, String> {
        let device = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|error| format!("/dev/uinput: {error}"))?;
        let fd = device.as_raw_fd();
        ioctl_int(fd, UI_SET_EVBIT, EV_KEY, "UI_SET_EVBIT")?;
        ioctl_int(fd, UI_SET_KEYBIT, KEY_X, "UI_SET_KEYBIT")?;
        let mut setup = libc::uinput_setup {
            id: libc::input_id {
                bustype: BUS_USB,
                vendor: 0x1209,
                product: 0x0001,
                version: 1,
            },
            name: [0; libc::UINPUT_MAX_NAME_SIZE],
            ff_effects_max: 0,
        };
        for (slot, byte) in setup.name.iter_mut().zip(b"pleat-bench keyboard") {
            *slot = libc::c_char::from_ne_bytes([*byte]);
        }
        #[allow(unsafe_code)]
        // SAFETY: `fd` is the open uinput device and `setup` a valid
        // `uinput_setup` that outlives the call, as UI_DEV_SETUP expects.
        let status = unsafe { libc::ioctl(fd, UI_DEV_SETUP, &raw const setup) };
        check(status, "UI_DEV_SETUP")?;
        #[allow(unsafe_code)]
        // SAFETY: `fd` is the open uinput device; UI_DEV_CREATE takes no
        // argument.
        let status = unsafe { libc::ioctl(fd, UI_DEV_CREATE) };
        check(status, "UI_DEV_CREATE")?;
        std::thread::sleep(SETTLE);
        Ok(Self { device })
    }

    pub fn type_key(&mut self) -> Result<u64, String> {
        let press = [event(EV_KEY, KEY_X, 1), event(EV_SYN, SYN_REPORT, 0)].concat();
        let release = [event(EV_KEY, KEY_X, 0), event(EV_SYN, SYN_REPORT, 0)].concat();
        let input = mono_now_ns().ok_or("the monotonic clock cannot be read")?;
        self.device
            .write_all(&press)
            .and_then(|()| self.device.write_all(&release))
            .map_err(|error| format!("/dev/uinput: {error}"))?;
        Ok(input)
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: `device` is still open; UI_DEV_DESTROY takes no argument.
        // A failure leaves the device to be removed when the file closes.
        let _ = unsafe { libc::ioctl(self.device.as_raw_fd(), UI_DEV_DESTROY) };
    }
}

fn ioctl_int(fd: libc::c_int, request: libc::Ioctl, value: u16, name: &str) -> Result<(), String> {
    #[allow(unsafe_code)]
    // SAFETY: `fd` is the open uinput device; these requests take an int by
    // value.
    let status = unsafe { libc::ioctl(fd, request, libc::c_int::from(value)) };
    check(status, name)
}

fn check(status: libc::c_int, name: &str) -> Result<(), String> {
    if status < 0 {
        Err(format!(
            "/dev/uinput {name}: {}",
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

/// One `struct input_event` in its 64-bit layout: a zero time, which the
/// kernel fills in, then type, code and value.
fn event(kind: u16, code: u16, value: i32) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    bytes.extend_from_slice(&kind.to_ne_bytes());
    bytes.extend_from_slice(&code.to_ne_bytes());
    bytes.extend_from_slice(&value.to_ne_bytes());
    bytes
}

/// The extended attribute that holds a file's POSIX access list.
const ACCESS_LIST: &std::ffi::CStr = c"system.posix_acl_access";

pub fn copy_access_list(from: &File, to: &File) -> std::io::Result<()> {
    use std::io::Error;
    let none =
        |error: &Error| matches!(error.raw_os_error(), Some(libc::ENODATA | libc::EOPNOTSUPP));
    #[allow(unsafe_code)]
    // SAFETY: the name is a NUL-terminated string; a null buffer of size 0
    // asks only for the value's size, and nothing is written.
    let size = unsafe {
        libc::fgetxattr(
            from.as_raw_fd(),
            ACCESS_LIST.as_ptr(),
            std::ptr::null_mut(),
            0,
        )
    };
    let Ok(size) = usize::try_from(size) else {
        let error = Error::last_os_error();
        // No access list, or a file system without them: `to` must not
        // keep one it inherited from its folder's default list either.
        return if none(&error) {
            remove_access_list(to)
        } else {
            Err(error)
        };
    };
    let mut value = vec![0_u8; size];
    #[allow(unsafe_code)]
    // SAFETY: `value` is a writable buffer of `value.len()` bytes that lives
    // until the call returns; the name is a NUL-terminated string.
    let read = unsafe {
        libc::fgetxattr(
            from.as_raw_fd(),
            ACCESS_LIST.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    let read = usize::try_from(read).map_err(|_| Error::last_os_error())?;
    value.truncate(read);
    #[allow(unsafe_code)]
    // SAFETY: `value` holds `value.len()` initialized bytes and lives until
    // the call returns; the name is a NUL-terminated string.
    let set = unsafe {
        libc::fsetxattr(
            to.as_raw_fd(),
            ACCESS_LIST.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
        )
    };
    if set == 0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}

/// Removes the access list of `file`, if it has one.
fn remove_access_list(file: &File) -> std::io::Result<()> {
    #[allow(unsafe_code)]
    // SAFETY: the name is a NUL-terminated string that lives until the call
    // returns.
    let removed = unsafe { libc::fremovexattr(file.as_raw_fd(), ACCESS_LIST.as_ptr()) };
    if removed == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENODATA | libc::EOPNOTSUPP) => Ok(()),
        _ => Err(error),
    }
}

pub fn is_own_user(stream: &std::os::unix::net::UnixStream) -> std::io::Result<bool> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: libc::uid_t::MAX,
        gid: libc::gid_t::MAX,
    };
    let expected = size_of::<libc::ucred>();
    let mut size = libc::socklen_t::try_from(expected).map_err(std::io::Error::other)?;
    #[allow(unsafe_code)]
    // SAFETY: the descriptor belongs to `stream`, which stays open for the
    // call; `peer` is a writable `ucred` of `size` bytes, and `size` is
    // writable; both live until the call returns.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &raw mut size,
        )
    };
    if status != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if usize::try_from(size) != Ok(expected) {
        return Err(std::io::Error::other(strings::PEER_CUT_OFF));
    }
    #[allow(unsafe_code)]
    // SAFETY: geteuid takes no argument, has no precondition and cannot fail.
    let own = unsafe { libc::geteuid() };
    Ok(peer.uid == own)
}

#[cfg(test)]
mod tests {
    use super::{EV_KEY, Injector, KEY_X, event};

    /// Creates the virtual keyboard and removes it, without typing. Needs
    /// write access to `/dev/uinput`, so it runs only on request:
    /// `cargo test -p pleat-os -- --ignored`.
    #[test]
    #[ignore = "needs /dev/uinput"]
    fn creates_and_removes_the_keyboard_without_typing() {
        match Injector::new() {
            Ok(injector) => drop(injector),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_peer_of_this_process_is_the_own_user() -> std::io::Result<()> {
        // Another user's peer: scripts/other-user-check.sh.
        let (one, two) = std::os::unix::net::UnixStream::pair()?;
        assert!(super::is_own_user(&one)?);
        assert!(super::is_own_user(&two)?);
        Ok(())
    }

    #[test]
    fn event_has_the_kernel_layout() {
        let bytes = event(EV_KEY, KEY_X, 1);
        assert_eq!(bytes.len(), std::mem::size_of::<libc::input_event>());
        assert_eq!(&bytes[..16], &[0; 16]);
        assert_eq!(&bytes[16..18], &EV_KEY.to_ne_bytes());
        assert_eq!(&bytes[18..20], &KEY_X.to_ne_bytes());
        assert_eq!(&bytes[20..], &1_i32.to_ne_bytes());
    }
}

//! The report of a fault that ends the process and is no panic (plan increment
//! 14h): a wrong access, a full stack, an abort.
//!
//! A file is open from the start. The handler writes numbers and constants to
//! it, never what a register or the stack holds, since that can be text of a
//! document. It allocates nothing and takes no lock, as the fault can have come
//! while the process held any of them. `crash-handler` takes one around it.
//! What the file has are bytes for a developer, not texts for the user.

use std::fs::File;
use std::io::{self, Write as _};
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crash_context::CrashContext;
use crash_handler::{CrashEventResult, CrashHandler};

#[cfg(target_os = "linux")]
#[path = "fault/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "fault/windows.rs"]
mod platform;

/// The file of this process. It stays open, and so does its lock.
static REPORT: OnceLock<File> = OnceLock::new();

/// Whether a thread writes the fault or has written it. A second fault comes
/// from the first one.
static IS_WRITTEN: AtomicBool = AtomicBool::new(false);

/// How the line with the fault begins, after a line break. A file without it has
/// only its beginning.
pub const FAULT: &[u8] = b"fault: ";

/// More than the longest report.
const LONGEST: usize = 256;

/// What happened.
struct Fault {
    kind: Kind,
    /// Where the code was.
    instruction: Option<u64>,
    /// The address of a wrong access.
    wanted: Option<u64>,
}

/// What kind of a fault it was.
#[derive(Clone, Copy)]
enum Kind {
    Name(&'static [u8]),
    /// One without a name here, as the system counts it.
    Number(u32),
}

/// From now on, a fault of this process goes to `file`, and then the process
/// ends as without this. Only the first call does anything. It is for the main
/// thread: on Linux, each other thread gets a stack of its own for the handler
/// when it starts.
///
/// # Errors
///
/// The system takes no handler.
pub fn report_to(file: File) -> io::Result<()> {
    if REPORT.set(file).is_err() {
        return Ok(());
    }
    add_module("pleat", report_to as *const () as usize);
    #[allow(unsafe_code)]
    // SAFETY: `on_crash` does what is allowed in a broken process: it reads what
    // it is given, and writes from its own stack to a file that is open.
    let event = unsafe { crash_handler::make_crash_event(on_crash) };
    let handler = CrashHandler::attach(event).map_err(io::Error::other)?;
    // It stops when it is dropped.
    let _ = ManuallyDrop::new(handler);
    Ok(())
}

/// Notes in the report where the program or library is that has the code at
/// `address`, so that the address of a fault tells in which one it was. Does
/// nothing without a report.
pub fn add_module(name: &str, address: usize) {
    let Some(mut file) = REPORT.get() else {
        return;
    };
    if let Some(place) = platform::module_at(address) {
        // The report is a help, and nobody waits for it.
        let _ = file.write_all(&module_line(name, &place));
    }
}

/// One line, whatever is in the name.
fn module_line(name: &str, place: &std::ops::Range<u64>) -> Vec<u8> {
    let place = format!("{:#x}-{:#x}", place.start, place.end);
    let name = name.escape_debug().to_string();
    [b"module: ", place.as_bytes(), b" ", name.as_bytes(), b"\n"].concat()
}

/// Runs in the broken process.
fn on_crash(context: &CrashContext) -> CrashEventResult {
    if let Some(mut file) = REPORT.get()
        && !IS_WRITTEN.swap(true, Ordering::Relaxed)
    {
        let mut buffer = [0; LONGEST];
        // Nobody is left to tell.
        let _ = file.write_all(written(&platform::fault(context), &mut buffer));
    }
    // What was there before goes on: the message of Rust about a full stack, the
    // report of the system, and the end.
    CrashEventResult::Handled(false)
}

/// The lines about `fault`, in `buffer`.
fn written<'a>(fault: &Fault, buffer: &'a mut [u8; LONGEST]) -> &'a [u8] {
    let mut rest = &mut buffer[..];
    // They fit.
    let _ = write(fault, &mut rest);
    let left = rest.len();
    &buffer[..LONGEST - left]
}

fn write(fault: &Fault, to: &mut impl io::Write) -> io::Result<()> {
    // Also after a line that the process did not finish.
    to.write_all(b"\n")?;
    to.write_all(FAULT)?;
    match fault.kind {
        Kind::Name(name) => to.write_all(name)?,
        Kind::Number(number) => write!(to, "{number:#x}")?,
    }
    for (name, address) in [
        (&b"\ninstruction: "[..], fault.instruction),
        (b"\nwanted: ", fault.wanted),
    ] {
        if let Some(address) = address {
            to.write_all(name)?;
            write!(to, "{address:#x}")?;
        }
    }
    to.write_all(b"\n")
}

#[cfg(test)]
mod tests {
    use super::{Fault, Kind, LONGEST, module_line, platform, written};

    #[test]
    fn a_fault_has_its_kind_and_its_addresses() {
        let fault = Fault {
            kind: Kind::Name(b"SIGSEGV"),
            instruction: Some(0x7f00_1234),
            wanted: Some(0x10),
        };
        assert_eq!(
            written(&fault, &mut [0; LONGEST]),
            b"\nfault: SIGSEGV\ninstruction: 0x7f001234\nwanted: 0x10\n"
        );
    }

    #[test]
    fn a_fault_without_a_name_or_an_address_has_what_there_is() {
        let fault = Fault {
            kind: Kind::Number(0xc000_0409),
            instruction: None,
            wanted: None,
        };
        assert_eq!(written(&fault, &mut [0; LONGEST]), b"\nfault: 0xc0000409\n");
    }

    #[test]
    fn the_longest_report_fits() {
        let fault = Fault {
            kind: Kind::Name(b"EXCEPTION_ILLEGAL_INSTRUCTION"),
            instruction: Some(u64::MAX),
            wanted: Some(u64::MAX),
        };
        assert!(written(&fault, &mut [0; LONGEST]).ends_with(b"\nwanted: 0xffffffffffffffff\n"));
    }

    /// Else a file could have the name of a fault that did not happen.
    #[test]
    fn a_name_stays_on_its_line() {
        assert_eq!(
            module_line("a\nfault: b.so", &(0x10..0x20)),
            b"module: 0x10-0x20 a\\nfault: b.so\n"
        );
    }

    #[test]
    fn the_place_of_this_program_has_its_code() {
        let code = module_line as *const () as usize;
        let place = platform::module_at(code);
        assert!(place.is_some_and(|place| place.contains(&(code as u64))));
        assert!(platform::module_at(1).is_none());
    }
}

//! There is no report on a system for which Pleat is not built (R-003), and in a
//! build of `cargo fuzz`.

use std::fs::File;
use std::io;

/// How the line with the fault begins.
pub const FAULT: &[u8] = b"fault: ";

/// Does nothing here.
///
/// # Errors
///
/// Always.
pub fn report_to(_file: File) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Does nothing here.
pub const fn add_module(_name: &str, _address: usize) {}

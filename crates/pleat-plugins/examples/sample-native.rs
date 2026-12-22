//! Compiles the native sample plugin `samples/uppercase.c` to the library
//! that the prototype loads (plan increment 9d). Usage:
//! `cargo run -p pleat-plugins --example sample-native -- <out.so|out.dll>`.
//! An example, so `cc` stays a dev dependency.

#[path = "../samples/compile.rs"]
mod compile;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(out), None) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: sample-native <out>");
        return ExitCode::from(2);
    };
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/uppercase.c");
    // The compiler gets a path with a folder.
    let built = std::path::absolute(Path::new(&out))
        .map_err(|error| error.to_string())
        .and_then(|out| compile::c_library(&source, &out));
    if let Err(error) = built {
        eprintln!("sample-native: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

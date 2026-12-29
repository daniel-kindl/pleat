//! Compiles the sample plugin in C11, `examples/c-plugin/uppercase.c` (plan
//! increments 9d and 11e), for the prototype to load: to a WASM module if the
//! file to write ends in `.wasm`, which needs clang, otherwise to a native
//! library. A file with the name `fault` gets the plugin that ends Pleat with a
//! fault, `samples/fault.c`, for the smoke suite (plan increment 14h). Usage:
//! `cargo run -p pleat-plugins --example sample-c -- <out.wasm|out.so|out.dll>`.
//! An example, so `cc` stays a dev dependency.

#[path = "../samples/compile.rs"]
mod compile;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(out), None) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: sample-c <out.wasm|out.so|out.dll>");
        return ExitCode::from(2);
    };
    let source = if Path::new(&out)
        .file_stem()
        .is_some_and(|name| name == "fault")
    {
        "samples/fault.c"
    } else {
        "../../examples/c-plugin/uppercase.c"
    };
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source);
    // The compiler gets a path with a folder.
    let built = std::path::absolute(Path::new(&out))
        .map_err(|error| error.to_string())
        .and_then(|out| {
            if out.extension().is_some_and(|extension| extension == "wasm") {
                compile::c_module(&source, &out)
            } else {
                compile::c_library(&source, &out)
            }
        });
    if let Err(error) = built {
        eprintln!("sample-c: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

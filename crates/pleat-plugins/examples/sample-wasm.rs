//! Compiles a sample plugin to the WASM file that the prototype loads (plan
//! increments 4c, 9a and 11c2): `uppercase`, with the golden manifest of the
//! ABI document, or `lines`, which has a panel. The name of the file says
//! which. Usage:
//! `cargo run -p pleat-plugins --example sample-wasm -- <folder>/uppercase.wasm`.
//! An example, so `wat` stays a dev dependency and out of the release binary.

#[path = "../samples/manifest_section.rs"]
mod manifest_section;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(out), None) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: sample-wasm <folder>/<uppercase|lines>.wasm");
        return ExitCode::from(2);
    };
    let out = Path::new(&out);
    let (source, manifest) = match out.file_name().and_then(|name| name.to_str()) {
        Some("uppercase.wasm") => (
            include_str!("../samples/uppercase.wat"),
            include_str!("../../../docs/abi/golden/manifest.json"),
        ),
        Some("lines.wasm") => (
            include_str!("../samples/lines.wat"),
            include_str!("../samples/lines.json"),
        ),
        _ => {
            eprintln!(
                "sample-wasm: {} names no sample: uppercase.wasm or lines.wasm",
                out.display()
            );
            return ExitCode::from(2);
        }
    };
    let wasm = match wat::parse_str(source) {
        Ok(wasm) => manifest_section::with_section(wasm, &manifest_section::blob(manifest)),
        Err(error) => {
            eprintln!("sample-wasm: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = std::fs::write(out, wasm) {
        eprintln!("sample-wasm: cannot write {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

//! Compiles the sample plugin `samples/uppercase.wat`, with the golden
//! manifest of the ABI document, to the WASM file that the prototype loads
//! (plan increments 4c and 9a). Usage:
//! `cargo run -p pleat-plugins --example sample-wasm -- <out.wasm>`.
//! An example, so `wat` stays a dev dependency and out of the release binary.

#[path = "../samples/manifest_section.rs"]
mod manifest_section;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(out), None) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: sample-wasm <out.wasm>");
        return ExitCode::from(2);
    };
    let wasm = match wat::parse_str(include_str!("../samples/uppercase.wat")) {
        Ok(wasm) => manifest_section::with_section(
            wasm,
            &manifest_section::blob(include_str!("../../../docs/abi/golden/manifest.json")),
        ),
        Err(error) => {
            eprintln!("sample-wasm: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = std::fs::write(&out, wasm) {
        eprintln!("sample-wasm: cannot write {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

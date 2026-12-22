//! Builds native libraries for the tests and the `sample-native` example,
//! with the C compiler that `cc` finds and with `rustc`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(mut command: Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("cannot run {}: {error}", command.get_program().display()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{} failed:\n{}{}",
        command.get_program().display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Compiles one strict C11 file to the library `out`, with `pleat_abi.h`.
/// Its folder also gets what else the compiler writes.
pub fn c_library(source: &Path, out: &Path) -> Result<(), String> {
    let target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let include = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../include");
    let folder = out.parent().ok_or("the library has no folder")?;
    let compiler = cc::Build::new()
        .target(target)
        .host(target)
        .opt_level(2)
        .out_dir(folder)
        .cargo_metadata(false)
        // So a plugin needs no Visual C++ runtime of the machine.
        .static_crt(true)
        .try_get_compiler()
        .map_err(|error| error.to_string())?;
    let mut command = compiler.to_command();
    if compiler.is_like_msvc() {
        command
            .args(["/std:c11", "/W4", "/WX", "/LD", "/I"])
            .arg(include)
            .arg(source)
            .arg(format!("/Fo{}\\", folder.display()))
            .arg(format!("/Fe{}", out.display()));
    } else {
        command
            .args(["-std=c11", "-Wall", "-Wextra", "-Wshadow"])
            .args(["-Werror", "-pedantic"])
            .args(["-shared", "-fPIC", "-fvisibility=hidden", "-pthread", "-I"])
            .arg(include)
            .arg(source)
            .arg("-o")
            .arg(out);
    }
    run(command)
}

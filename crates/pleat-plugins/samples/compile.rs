//! Compiles plugins in C11 for the tests and the examples `sample-native` and
//! `sample-wasm`: native libraries with the C compiler that `cc` finds, and
//! WASM modules with clang.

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

/// The folder of `pleat_abi.h` and `pleat_plugin.h`.
fn include() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../include")
}

/// Compiles one strict C11 file to the library `out`, with `pleat_abi.h`.
/// Its folder also gets what else the compiler writes.
pub fn c_library(source: &Path, out: &Path) -> Result<(), String> {
    let target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    let include = include();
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

/// Compiles one strict C11 file to the WASM module `out`, with the options of
/// `docs/plugin-guide.md`. Needs clang; the linker is the one that comes with
/// the Rust toolchain.
pub fn c_module(source: &Path, out: &Path) -> Result<(), String> {
    let rustc = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .map_err(|error| format!("cannot run rustc: {error}"))?;
    let libraries = String::from_utf8_lossy(&rustc.stdout);
    let linker = Path::new(libraries.trim())
        .with_file_name("bin")
        .join(format!("gcc-ld/wasm-ld{}", std::env::consts::EXE_SUFFIX));
    let mut fuse = std::ffi::OsString::from("-fuse-ld=");
    fuse.push(linker);
    let mut command = Command::new("clang");
    command
        .args(["--target=wasm32", "-mcpu=mvp", "-mbulk-memory"])
        .args(["-std=c11", "-Wall", "-Wextra", "-Wshadow"])
        .args(["-Werror", "-pedantic"])
        .args(["-O2", "-ffreestanding", "-nostdlib", "-Wl,--no-entry"])
        .arg(fuse)
        .arg("-I")
        .arg(include())
        .arg(source)
        .arg("-o")
        .arg(out);
    run(command)
}

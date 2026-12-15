//! Generates the `fixtures-v1` benchmark fixtures and their SHA-256 manifest.
//!
//! Usage: `pleat-fixtures [--out <dir>] [--seed <u64>]`. Defaults:
//! `target/fixtures` (relative to the working directory) and seed 1.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use pleat_fixtures::{DEFAULT_SEED, PROTOCOL_FIXTURES, generate_all};

const USAGE: &str = "usage: pleat-fixtures [--out <dir>] [--seed <u64>]";

fn main() -> ExitCode {
    match run(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing useful remains to do if stderr is closed.
            let _ = writeln!(io::stderr(), "pleat-fixtures: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut out = PathBuf::from("target/fixtures");
    let mut seed = DEFAULT_SEED;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = args.next().ok_or(USAGE)?.into(),
            "--seed" => {
                let value = args.next().ok_or(USAGE)?;
                seed = value
                    .parse()
                    .map_err(|_| format!("invalid seed {value:?}\n{USAGE}"))?;
            }
            "-h" | "--help" => {
                writeln!(io::stdout(), "{USAGE}").map_err(|error| error.to_string())?;
                return Ok(());
            }
            _ => return Err(format!("unknown argument {arg:?}\n{USAGE}")),
        }
    }
    let manifest = generate_all(&PROTOCOL_FIXTURES, &out, seed)
        .map_err(|error| format!("{}: {error}", out.display()))?;
    let text = std::fs::read_to_string(&manifest).map_err(|error| error.to_string())?;
    write!(io::stdout(), "{text}").map_err(|error| error.to_string())?;
    writeln!(io::stdout(), "manifest: {}", manifest.display()).map_err(|error| error.to_string())
}

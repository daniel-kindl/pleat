//! Pins the release key (R-038a): the one of `docs/trust/release-key.pub`, a
//! public key file of minisign. Until the owner has made it, a build has none.
//! Nothing else, such as a variable of the environment, can set it.

use std::error::Error;
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("../../docs/trust");
    // The folder, so that a new key file counts too.
    writeln!(
        std::io::stdout(),
        "cargo:rerun-if-changed={}",
        folder.display()
    )?;
    let key = match std::fs::read_to_string(folder.join("release-key.pub")) {
        Ok(text) => {
            let key = text.lines().nth(1).map(str::trim);
            // What an Ed25519 key of minisign looks like.
            let key = key.filter(|key| {
                key.len() == 56
                    && key.starts_with("RW")
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte))
            });
            let key = key.ok_or("docs/trust/release-key.pub is no minisign public key file")?;
            format!("Some(\"{key}\")")
        }
        Err(error) if error.kind() == ErrorKind::NotFound => "None".to_owned(),
        Err(error) => return Err(error.into()),
    };
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    std::fs::write(out.join("release_key.rs"), key)?;
    Ok(())
}

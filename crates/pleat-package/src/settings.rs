//! The `pleat.toml` of the archive.

use std::fmt::Write as _;
use std::path::Path;

use pleat_plugins::{Digest, Kind, Manifest};

const HEAD: &str = "\
# The settings of Pleat. The keys and their values:
# https://github.com/daniel-kindl/pleat/blob/main/docs/configuration.md
#
# The tables below are the plugins that come with Pleat. To turn one off, set
# its mode to \"disabled\", or delete its file from the folder plugins.
";

/// The text of a `pleat.toml` that trusts every plugin in `folder`, with all
/// that each one asks for.
///
/// # Errors
///
/// Says which file cannot be read or is no bundled plugin.
pub fn of(folder: &Path) -> Result<String, String> {
    let failed =
        |path: &Path, error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let mut plugins = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|error| failed(folder, &error))? {
        let path = entry.map_err(|error| failed(folder, &error))?.path();
        let file = std::fs::read(&path).map_err(|error| failed(&path, &error))?;
        let manifest = Manifest::from_file(&file).map_err(|error| failed(&path, &error))?;
        if manifest.kind != Kind::Wasm {
            // It would need `native_trusted`, which nobody has decided on.
            return Err(failed(&path, &"a bundled plugin must be a WASM module"));
        }
        plugins.push((manifest, Digest::of(&file)));
    }
    if plugins.is_empty() {
        return Err(failed(folder, &"there is no plugin"));
    }
    plugins.sort_by(|(one, _), (other, _)| one.id.cmp(&other.id));
    let mut text = HEAD.to_owned();
    for (manifest, digest) in &plugins {
        text.push_str(&table(manifest, digest));
    }
    Ok(text)
}

fn table(manifest: &Manifest, digest: &Digest) -> String {
    // An identifier and the name of a capability need no escapes.
    let grants: Vec<String> = manifest
        .capabilities
        .iter()
        .map(|capability| format!("\"{capability}\""))
        .collect();
    // Nothing else starts a plugin without a trigger.
    let mode = if manifest.activation.is_empty() {
        "eager"
    } else {
        "lazy"
    };
    let mut text = String::new();
    // Writing to a string does not fail.
    let _ = write!(
        text,
        "\n[plugins.\"{}\"]\nmode = \"{mode}\"\ndigest = \"{digest}\"\ngrants = [{}]\n",
        manifest.id,
        grants.join(", ")
    );
    text
}

#[cfg(test)]
#[path = "../../pleat-plugins/samples/manifest_section.rs"]
mod manifest_section;

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use std::path::PathBuf;

    use pleat_plugins::{Digest, Grants, Mode};

    use super::manifest_section::{blob, with_section};

    /// An empty folder of one test, gone with the value.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("pleat-package-{name}-{}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        /// Adds a plugin and gives its bytes.
        fn plugin(&self, file: &str, id: &str, capabilities: &str, activation: &str) -> Vec<u8> {
            let manifest = format!(
                r#"{{"id": "{id}", "name": "A", "version": "1.0.0", "api": "0.3", "abi": 1,
                "kind": "wasm", "capabilities": [{capabilities}], "activation": [{activation}]}}"#
            );
            let bytes = with_section(b"\0asm\x01\0\0\0".to_vec(), &blob(&manifest));
            std::fs::write(self.0.join(file), &bytes).unwrap();
            bytes
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn each_plugin_may_do_what_it_asks_for_and_no_more() {
        let folder = Folder::new("grants");
        let panel = folder.plugin(
            "a.wasm",
            "pleat.panel",
            r#""document.read", "ui.render""#,
            "",
        );
        let colors = folder.plugin(
            "b.wasm",
            "pleat.colors",
            r#""document.read""#,
            r#""on_extension:rs""#,
        );
        let text = super::of(&folder.0).unwrap();
        // Read as Pleat reads it.
        let reading = pleat_config::read(text.as_bytes()).unwrap();
        assert_eq!(reading.warnings, []);
        let plugins = reading.settings.plugins;
        assert_eq!(
            plugins.keys().collect::<Vec<_>>(),
            ["pleat.colors", "pleat.panel"]
        );
        let expected = |mode, file: &[u8], grants: &[&str]| pleat_plugins::Settings {
            mode,
            digest: Some(Digest::of(file)),
            grants: Grants::new(grants.iter().copied()).unwrap(),
            ..pleat_plugins::Settings::default()
        };
        // No trigger starts the panel, so it starts with the window.
        assert_eq!(
            plugins["pleat.panel"],
            expected(Mode::Eager, &panel, &["document.read", "ui.render"])
        );
        assert_eq!(
            plugins["pleat.colors"],
            expected(Mode::Lazy, &colors, &["document.read"])
        );
    }

    #[test]
    fn a_file_that_is_no_plugin_stops_the_archive() {
        let folder = Folder::new("strange");
        assert!(
            super::of(&folder.0)
                .unwrap_err()
                .ends_with("there is no plugin")
        );
        folder.plugin("a.wasm", "pleat.panel", "", "");
        std::fs::write(folder.0.join("notes.txt"), "text").unwrap();
        assert!(super::of(&folder.0).unwrap_err().contains("notes.txt"));
    }
}

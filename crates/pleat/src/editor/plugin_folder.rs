//! The installed plugins (plan increment 12b, spec R-024a): the files in
//! `plugins/` of the installation folder, each run as its table in
//! `pleat.toml` says.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pleat_config::Settings;
use pleat_plugins::{Mode, PluginFile, PluginHost, Quarantine};

/// Names another folder: see [`crate::data::installed`].
const FOLDER_ENV: &str = "PLEAT_PLUGIN_FOLDER";
const NAME: &str = "plugins";

/// The installed plugins.
pub struct Installed {
    /// None has started. What is wrong with one is in the diagnostics.
    pub host: PluginHost,
    /// The files that cannot be read.
    pub unreadable: Vec<String>,
    /// The tables of `pleat.toml` without a plugin. The cause may be one that
    /// cannot be read or that the host refused.
    pub missing: Vec<String>,
}

pub fn installed(settings: &Settings, quarantine: &Quarantine) -> Installed {
    let (files, unreadable) = match crate::data::installed(FOLDER_ENV, Path::new(NAME)) {
        Ok(folder) => read(&folder),
        Err(error) => (
            Vec::new(),
            vec![format!("cannot find the plugins: {error}")],
        ),
    };
    let mut missing = Vec::new();
    let installed = RefCell::new(BTreeSet::new());
    let host = PluginHost::new(files, &settings.policy(), quarantine, |id| {
        installed.borrow_mut().insert(id.to_owned());
        settings.plugins.get(id).cloned()
    });
    let installed = installed.into_inner();
    for (id, plugin) in &settings.plugins {
        if plugin.mode != Mode::Disabled && !installed.contains(id) {
            missing.push(format!(
                "{id}: pleat.toml has a table for it, but no plugin in `{NAME}` has this identifier"
            ));
        }
    }
    Installed {
        host,
        unreadable,
        missing,
    }
}

/// Reads the plugins in `folder`, in the order of their names, and says which
/// files it cannot read. A folder that does not exist has none.
fn read(folder: &Path) -> (Vec<PluginFile>, Vec<String>) {
    let (mut files, mut problems) = (Vec::new(), Vec::new());
    let failed =
        |path: &Path, error: &io::Error| format!("cannot read {}: {error}", path.display());
    let paths = match fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>) {
        Ok(entries) => entries.iter().map(fs::DirEntry::path).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            problems.push(failed(folder, &error));
            Vec::new()
        }
    };
    let mut paths: Vec<PathBuf> = paths.into_iter().filter(|path| is_plugin(path)).collect();
    paths.sort();
    for path in paths {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                problems.push(failed(&path, &error));
                continue;
            }
        };
        let mut signed = path.clone().into_os_string();
        signed.push(".minisig");
        let signed = PathBuf::from(signed);
        let signature = match fs::read(&signed) {
            Ok(signature) => Some(signature),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    problems.push(failed(&signed, &error));
                }
                None
            }
        };
        let name = path.file_name().unwrap_or_default();
        files.push(PluginFile {
            name: name.display().to_string(),
            bytes,
            signature,
            path,
        });
    }
    (files, problems)
}

/// Whether the name is one of a WASM module or of a library of this system. The
/// folder may have other files, such as the images of a plugin.
fn is_plugin(path: &Path) -> bool {
    let kinds = ["wasm", std::env::consts::DLL_EXTENSION];
    path.extension().is_some_and(|extension| {
        kinds
            .iter()
            .any(|kind| extension.eq_ignore_ascii_case(kind))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use pleat_plugins::Quarantine;

    use super::{Files, changed, installed, read};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("pleat-plugins-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_folder_that_is_not_there_has_no_plugins() {
        let (files, problems) = read(&Folder::new("none").0);
        assert!(files.is_empty() && problems.is_empty());
    }

    #[test]
    fn only_plugins_are_read_with_their_signatures() -> std::io::Result<()> {
        let folder = Folder::new("read");
        let library = format!("c.{}", std::env::consts::DLL_EXTENSION);
        fs::create_dir(&folder.0)?;
        for name in ["b.WASM", "a.wasm", "a.wasm.minisig", &library, "a.png"] {
            fs::write(folder.0.join(name), name)?;
        }
        // It cannot be read as a file, and the others can.
        fs::create_dir(folder.0.join("d.wasm"))?;
        let (files, problems) = read(&folder.0);
        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["a.wasm", "b.WASM", &library]);
        assert_eq!(files[0].bytes, b"a.wasm");
        assert_eq!(files[0].path, folder.0.join("a.wasm"));
        assert_eq!(files[0].signature.as_deref(), Some(&b"a.wasm.minisig"[..]));
        assert_eq!(files[1].signature, None);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("d.wasm"), "{problems:?}");
        Ok(())
    }

    #[test]
    fn a_replaced_or_deleted_file_is_named_until_it_is_back() -> std::io::Result<()> {
        let folder = Folder::new("changed");
        fs::create_dir(&folder.0)?;
        for name in ["a.wasm", "a.wasm.minisig", "b.wasm"] {
            fs::write(folder.0.join(name), name)?;
        }
        let (files, _) = read(&folder.0);
        assert!(changed(&files).is_empty());
        // Of the same size, and a file that is new in the folder.
        fs::write(folder.0.join("a.wasm"), "A.wasm")?;
        fs::write(folder.0.join("c.wasm"), "c.wasm")?;
        assert_eq!(changed(&files), ["a.wasm"]);
        fs::write(folder.0.join("a.wasm"), "a.wasm")?;
        fs::write(folder.0.join("a.wasm.minisig"), "other")?;
        fs::remove_file(folder.0.join("b.wasm"))?;
        assert_eq!(changed(&files), ["a.wasm", "b.wasm"]);
        fs::remove_file(folder.0.join("a.wasm.minisig"))?;
        fs::write(folder.0.join("b.wasm"), "b.wasm")?;
        // A signature that appears counts too.
        fs::write(folder.0.join("b.wasm.minisig"), "new")?;
        assert_eq!(changed(&files), ["a.wasm", "b.wasm"]);
        fs::remove_file(folder.0.join("b.wasm.minisig"))?;
        fs::write(folder.0.join("a.wasm.minisig"), "a.wasm.minisig")?;
        assert!(changed(&files).is_empty());
        Ok(())
    }

    #[test]
    fn a_table_without_a_plugin_is_said() {
        let mut settings = pleat_config::Settings::default();
        for flag in ["plugins.a.mode=eager", "plugins.b.mode=disabled"] {
            assert_eq!(settings.set(flag), Ok(None));
        }
        let missing = installed(&Files::default(), &settings, &Quarantine::default()).missing;
        assert_eq!(missing.len(), 1);
        assert!(missing[0].starts_with("a: "), "{missing:?}");
    }
}

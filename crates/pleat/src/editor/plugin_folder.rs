//! The installed plugins (plan increment 12b, spec R-024a): the files in
//! `plugins/` of the installation folder, each run as its table in
//! `pleat.toml` says. Pleat reads them once: a file that is replaced waits for a
//! restart (plan increment 12c2, R-027).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::strings;
use gpui::{App, Global};
use pleat_config::Settings;
use pleat_files::external::{holds, opens};
use pleat_plugins::{Mode, PluginFile, PluginHost, Quarantine};

/// Names another folder: see [`crate::data::installed`].
const FOLDER_ENV: &str = "PLEAT_PLUGIN_FOLDER";
const NAME: &str = "plugins";

/// The files of the plugins as this process read them, the same for all windows.
#[derive(Default)]
pub struct Files {
    plugins: Arc<Vec<PluginFile>>,
    /// What cannot be read.
    unreadable: Vec<String>,
    /// The names of the ones that are not as they were.
    changed: Vec<String>,
}

impl Global for Files {}

/// Reads the plugins, unless a window did before, and follows their files.
pub fn read_once(cx: &mut App) {
    if cx.has_global::<Files>() {
        return;
    }
    let folder = crate::data::installed(FOLDER_ENV, Path::new(NAME));
    let (files, unreadable) = match &folder {
        Ok(folder) => read(folder),
        Err(error) => (Vec::new(), vec![strings::cannot_find_plugins(error)]),
    };
    let files = Arc::new(files);
    cx.set_global(Files {
        plugins: Arc::clone(&files),
        unreadable,
        changed: Vec::new(),
    });
    let Some(root) = folder
        .ok()
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_owned)
    else {
        return;
    };
    if files.is_empty() {
        return;
    }
    let paths = files.iter().map(|file| &file.path);
    let watched = paths
        .flat_map(|path| [path.clone(), signature(path)])
        .collect();
    let tell = |changed, cx: &mut App| {
        if cx.global::<Files>().changed != changed {
            // This tells the windows.
            cx.global_mut::<Files>().changed = changed;
        }
    };
    crate::follow::follow(watched, root, move || changed(&files), tell, cx).detach();
}

/// What every window shows about files that are not as they were.
pub fn notice(cx: &App) -> Option<String> {
    let changed = &cx.try_global::<Files>()?.changed;
    let names = changed.join(", ");
    (!changed.is_empty()).then(|| strings::restart_for_new_files(&NAME, &names))
}

/// The names of the plugins whose file or signature is not as it was read.
fn changed(files: &[PluginFile]) -> Vec<String> {
    let is_as_before = |file: &&PluginFile| {
        let signed = signature(&file.path);
        let same = file
            .signature
            .as_ref()
            .map_or_else(|| !opens(&signed), |signature| holds(&signed, signature));
        same && holds(&file.path, &file.bytes)
    };
    let changed = files.iter().filter(|file| !is_as_before(file));
    changed.map(|file| file.name.clone()).collect()
}

/// The path of the signature of the plugin at `path`.
fn signature(path: &Path) -> PathBuf {
    let mut signed = path.to_owned().into_os_string();
    signed.push(".minisig");
    PathBuf::from(signed)
}

/// The installed plugins.
pub struct Installed {
    /// None has started. What is wrong with one is in the diagnostics.
    pub host: PluginHost,
    /// The files that cannot be read.
    pub unreadable: Vec<String>,
    /// The plugins with a table in `pleat.toml` and no file. It is no problem:
    /// the user may delete a plugin (R-002). None if a file did not say which
    /// plugin it is, because it could be that one.
    pub missing: Vec<String>,
}

/// The plugins without a file that the log names already.
#[derive(Default)]
struct Told(BTreeSet<String>);

impl Global for Told {}

/// Writes an entry for each of `missing`, one for the process: each window reads
/// the plugins.
pub fn log_missing(missing: &[String], cx: &mut App) {
    for id in missing {
        if cx.default_global::<Told>().0.insert(id.clone()) {
            crate::log::info(
                "a plugin of the settings has no file",
                &[("plugin", crate::log::Field::Name(id))],
            );
        }
    }
}

pub fn installed(files: &Files, settings: &Settings, quarantine: &Quarantine) -> Installed {
    let mut missing = Vec::new();
    // One for each file that says which plugin it is.
    let installed = RefCell::new(Vec::new());
    let host = PluginHost::new(
        files.plugins.to_vec(),
        &settings.policy(),
        quarantine,
        |id| {
            installed.borrow_mut().push(id.to_owned());
            settings.plugins.get(id).cloned()
        },
    );
    let installed = installed.into_inner();
    let all_known = files.unreadable.is_empty() && installed.len() == files.plugins.len();
    for (id, plugin) in &settings.plugins {
        if all_known && plugin.mode != Mode::Disabled && !installed.contains(id) {
            missing.push(id.clone());
        }
    }
    Installed {
        host,
        unreadable: files.unreadable.clone(),
        missing,
    }
}

/// Reads the plugins in `folder`, in the order of their names, and says which
/// files it cannot read. A folder that does not exist has none.
fn read(folder: &Path) -> (Vec<PluginFile>, Vec<String>) {
    let (mut files, mut problems) = (Vec::new(), Vec::new());
    let failed = |path: &Path, error: &io::Error| {
        // Pleat reads them once.
        strings::cannot_read_plugin(&path.display(), error)
    };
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
        let bytes = match read_file(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                problems.push(failed(&path, &error));
                continue;
            }
        };
        let signed = signature(&path);
        let signature = match read_file(&signed) {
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

/// Not of a pipe, which could block.
fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    pleat_files::external::read(path).map(|(bytes, _)| bytes)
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
#[path = "../../../pleat-plugins/samples/manifest_section.rs"]
mod manifest_section;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    use pleat_plugins::{PluginFile, Quarantine};

    use super::manifest_section::{blob, with_section};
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
        let advice = "; restart Pleat to try again";
        assert!(problems[0].ends_with(advice), "{problems:?}");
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
        assert_eq!(changed(&files), Vec::<String>::new());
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
        assert_eq!(changed(&files), Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_table_without_a_plugin_is_named_unless_it_is_disabled() {
        let mut settings = pleat_config::Settings::default();
        for flag in ["plugins.a.mode=eager", "plugins.b.mode=disabled"] {
            assert_eq!(settings.set(flag), Ok(None));
        }
        let missing = installed(&Files::default(), &settings, &Quarantine::default()).missing;
        assert_eq!(missing, ["a"]);
        let file = |bytes: Vec<u8>| PluginFile {
            name: "a.wasm".to_owned(),
            path: PathBuf::from("a.wasm"),
            bytes,
            signature: None,
        };
        // Two files of another plugin say that they are not this one.
        let manifest = r#"{"id": "example.other", "name": "A", "version": "1.0.0", "api": "0.4",
            "abi": 1, "kind": "wasm", "capabilities": [], "activation": []}"#;
        let other = file(with_section(b"\0asm\x01\0\0\0".to_vec(), &blob(manifest)));
        let others = Files {
            plugins: Arc::new(vec![other.clone(), other]),
            ..Files::default()
        };
        let missing = installed(&others, &settings, &Quarantine::default()).missing;
        assert_eq!(missing, ["a"]);
        // The file of the plugin may be the one that says nothing.
        let unreadable = Files {
            unreadable: vec!["cannot read a.wasm".to_owned()],
            ..Files::default()
        };
        let refused = Files {
            plugins: Arc::new(vec![file(b"no plugin".to_vec())]),
            ..Files::default()
        };
        for files in [unreadable, refused] {
            let missing = installed(&files, &settings, &Quarantine::default()).missing;
            assert!(missing.is_empty(), "{missing:?}");
        }
    }
}

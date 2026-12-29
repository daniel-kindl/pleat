//! The manifest of a release (spec R-038a): the SHA-256 of each file of the
//! portable archive, or of each archive of the release page, signed with
//! minisign. `pleat-package` writes it and `pleat --verify` checks it.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use minisign_verify::{Error, PublicKey, Signature};
use pleat_strings::plugins as strings;
use toml::{Table, Value};

use crate::Digest;

/// The manifest in the folder of Pleat.
pub const MANIFEST: &str = "release-manifest.toml";

/// Its signature.
pub const SIGNATURE: &str = "release-manifest.toml.minisig";

/// The settings, which are the user's to change.
pub const SETTINGS: &str = "pleat.toml";

/// The release key of this build, if it has one.
pub const RELEASE_KEY: Option<&str> = include!(concat!(env!("OUT_DIR"), "/release_key.rs"));

/// What a manifest calls the system that this Pleat is built for.
pub const SYSTEM: &str = if cfg!(windows) {
    "windows-x64"
} else {
    "linux-x64"
};

/// The only format that this Pleat writes and reads.
const FORMAT: i64 = 1;

/// No manifest and no signature comes near this.
const MAX_LENGTH: u64 = 1024 * 1024;

/// The files of a release with their SHA-256.
#[derive(Debug, PartialEq, Eq)]
pub struct Manifest {
    version: String,
    commit: String,
    /// What the files are built for. The list of the archives has none.
    system: Option<String>,
    /// Each file, by its path from the folder, with `/` between the parts.
    files: BTreeMap<String, Digest>,
}

/// Why nothing of a manifest counts.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// This build has no release key.
    NoKey,
    /// The manifest is not there or cannot be read.
    NoManifest,
    /// The signature is not there or cannot be read.
    NoSignature,
    /// The signature is not in minisign's format, or of a kind that Pleat
    /// does not accept.
    MalformedSignature,
    /// The release key did not make the signature.
    UnknownKey,
    /// The signature is not one of this manifest.
    Changed,
    /// A format of another Pleat.
    UnknownFormat(i64),
    /// The signed text is not a manifest.
    Malformed,
    /// A path that could name a file outside the folder.
    BadPath(String),
    /// It lists the archives of a release, or the files for another system, and
    /// so not the program that asks.
    OtherFiles,
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoKey => strings::NO_RELEASE_KEY,
            Self::NoManifest => strings::NO_RELEASE_MANIFEST,
            Self::NoSignature => strings::NO_RELEASE_SIGNATURE,
            Self::MalformedSignature => strings::MALFORMED_RELEASE_SIGNATURE,
            Self::UnknownKey => strings::UNKNOWN_RELEASE_KEY,
            Self::Changed => strings::CHANGED_RELEASE_MANIFEST,
            Self::UnknownFormat(format) => {
                return formatter.write_str(&strings::unknown_release_format(format));
            }
            Self::Malformed => strings::MALFORMED_RELEASE_MANIFEST,
            Self::OtherFiles => strings::OTHER_RELEASE_FILES,
            Self::BadPath(path) => {
                return formatter.write_str(&strings::bad_release_path(&path.escape_debug()));
            }
        };
        formatter.write_str(text)
    }
}

/// Why a file is not the one of the release.
#[derive(Debug, PartialEq, Eq)]
pub enum FileProblem {
    /// It has another SHA-256.
    Changed,
    /// It is not there.
    Missing,
    /// There is a folder or something else.
    NotAFile,
    /// It is, or is in, a link to a place outside the folder.
    Outside,
    /// It cannot be read.
    Unreadable(String),
}

impl fmt::Display for FileProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Changed => strings::RELEASE_FILE_CHANGED,
            Self::Missing => strings::RELEASE_FILE_MISSING,
            Self::NotAFile => strings::RELEASE_FILE_NOT_A_FILE,
            Self::Outside => strings::RELEASE_FILE_OUTSIDE,
            Self::Unreadable(error) => {
                return formatter.write_str(&strings::release_file_unreadable(error));
            }
        };
        formatter.write_str(text)
    }
}

/// What an installation has, compared with its signed manifest.
#[derive(Debug)]
pub struct Checked {
    /// The version of Pleat that was signed.
    pub version: String,
    /// The commit that it was built from.
    pub commit: String,
    /// How many files the manifest lists.
    pub files: usize,
    /// Each listed file that is not as signed.
    pub problems: Vec<(String, FileProblem)>,
    /// What `plugins` has beside the release. Nothing has checked it.
    pub added_plugins: Vec<String>,
}

/// Checks the files in `folder` against its manifest, which `key`, the second
/// line of a minisign public key file, must have signed for an installation on
/// `system`. It only reads.
///
/// # Errors
///
/// The manifest cannot be trusted or understood, so no file was looked at.
pub fn check(folder: &Path, key: Option<&str>, system: &str) -> Result<Checked, Refusal> {
    let key = key
        .and_then(|key| PublicKey::from_base64(key).ok())
        .ok_or(Refusal::NoKey)?;
    let manifest = read_small(&folder.join(MANIFEST)).ok_or(Refusal::NoManifest)?;
    let signature = read_small(&folder.join(SIGNATURE)).ok_or(Refusal::NoSignature)?;
    // Before anything looks at what the manifest says.
    check_signature(&manifest, &signature, &key)?;
    let manifest = Manifest::read(&manifest)?;
    manifest.check_system(system)?;
    let root = fs::canonicalize(folder).map_err(|_| Refusal::NoManifest)?;
    let problems = manifest
        .files
        .iter()
        .filter_map(|(path, digest)| {
            let problem = check_file(&root, path, *digest).err()?;
            Some((path.clone(), problem))
        })
        .collect();
    Ok(Checked {
        added_plugins: added_plugins(&root, &manifest),
        files: manifest.files.len(),
        version: manifest.version,
        commit: manifest.commit,
        problems,
    })
}

/// The bytes of a small file. A pipe or a device could never end.
fn read_small(path: &Path) -> Option<Vec<u8>> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MAX_LENGTH + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_LENGTH).then_some(bytes)
}

fn check_signature(manifest: &[u8], signature: &[u8], key: &PublicKey) -> Result<(), Refusal> {
    let text = std::str::from_utf8(signature).map_err(|_| Refusal::MalformedSignature)?;
    let signature = Signature::decode(text).map_err(|_| Refusal::MalformedSignature)?;
    // Not the older signatures of the file itself, as for plugins.
    key.verify(manifest, &signature, false)
        .map_err(|error| match error {
            Error::UnexpectedKeyId => Refusal::UnknownKey,
            Error::UnexpectedAlgorithm => Refusal::MalformedSignature,
            _ => Refusal::Changed,
        })
}

fn check_file(root: &Path, path: &str, digest: Digest) -> Result<(), FileProblem> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => FileProblem::Missing,
        _ => FileProblem::Unreadable(error.to_string()),
    };
    let mut file = root.to_path_buf();
    file.extend(path.split('/'));
    // Where the links lead.
    let file = fs::canonicalize(file).map_err(failed)?;
    if !file.starts_with(root) {
        return Err(FileProblem::Outside);
    }
    if !fs::metadata(&file).map_err(failed)?.is_file() {
        return Err(FileProblem::NotAFile);
    }
    let found = File::open(&file).and_then(Digest::read).map_err(failed)?;
    if found == digest {
        Ok(())
    } else {
        Err(FileProblem::Changed)
    }
}

/// The entries of `plugins` that the manifest does not list.
fn added_plugins(root: &Path, manifest: &Manifest) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root.join("plugins")) else {
        return Vec::new();
    };
    let mut added: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| format!("plugins/{}", entry.file_name().to_string_lossy()))
        .filter(|path| !manifest.files.contains_key(path))
        .collect();
    added.sort_unstable();
    added
}

/// Whether `path` names a file below the folder, on each system: `\` and `:`
/// are parts of a path on Windows only.
fn is_below(path: &str) -> bool {
    !path.contains(|character: char| matches!(character, '\\' | ':') || character.is_control())
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The text of the key `name`.
fn text(table: &mut Table, name: &str) -> Result<String, Refusal> {
    match table.remove(name) {
        Some(Value::String(text)) => Ok(text),
        _ => Err(Refusal::Malformed),
    }
}

impl Manifest {
    fn read(bytes: &[u8]) -> Result<Self, Refusal> {
        let source = std::str::from_utf8(bytes).map_err(|_| Refusal::Malformed)?;
        let mut table: Table = toml::from_str(source).map_err(|_| Refusal::Malformed)?;
        // First: another format can have other keys.
        match table.remove("format") {
            Some(Value::Integer(FORMAT)) => {}
            Some(Value::Integer(format)) => return Err(Refusal::UnknownFormat(format)),
            _ => return Err(Refusal::Malformed),
        }
        let version = text(&mut table, "version")?;
        let commit = text(&mut table, "commit")?;
        let system = table.contains_key("system");
        let system = system.then(|| text(&mut table, "system")).transpose()?;
        let Some(Value::Array(entries)) = table.remove("files") else {
            return Err(Refusal::Malformed);
        };
        if !table.is_empty() || entries.is_empty() {
            return Err(Refusal::Malformed);
        }
        let mut files = BTreeMap::new();
        for entry in entries {
            let Value::Table(mut entry) = entry else {
                return Err(Refusal::Malformed);
            };
            let path = text(&mut entry, "path")?;
            let digest = text(&mut entry, "sha256")?;
            let digest = digest.parse().map_err(|_| Refusal::Malformed)?;
            if !is_below(&path) {
                return Err(Refusal::BadPath(path));
            }
            if !entry.is_empty() || files.insert(path, digest).is_some() {
                return Err(Refusal::Malformed);
            }
        }
        Ok(Self {
            version,
            commit,
            system,
            files,
        })
    }

    /// The same key signs the list of the archives and the files for each system.
    /// None of these says anything about the files of this one.
    fn check_system(&self, system: &str) -> Result<(), Refusal> {
        if self.system.as_deref() == Some(system) {
            Ok(())
        } else {
            Err(Refusal::OtherFiles)
        }
    }
}

/// The text of the file: the same manifest gives the same bytes.
impl fmt::Display for Manifest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let quoted = |text: &str| Value::String(text.to_owned()).to_string();
        let mut out = format!("format = {FORMAT}\n");
        writeln!(out, "version = {}", quoted(&self.version))?;
        writeln!(out, "commit = {}", quoted(&self.commit))?;
        if let Some(system) = &self.system {
            writeln!(out, "system = {}", quoted(system))?;
        }
        for (path, digest) in &self.files {
            write!(
                out,
                "\n[[files]]\npath = {}\nsha256 = \"{digest}\"\n",
                quoted(path)
            )?;
        }
        formatter.write_str(&out)
    }
}

/// The manifest of the files of an archive, which is in `folder`: all but the
/// settings, the manifest and its signature.
///
/// # Errors
///
/// A file cannot be read, or has no place in a release.
pub fn of_folder(
    folder: &Path,
    version: &str,
    commit: &str,
    system: &str,
) -> Result<Manifest, String> {
    let failed =
        |path: &Path, error: io::Error| strings::release_file_failed(&path.display(), &error);
    let mut files = BTreeMap::new();
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        for entry in fs::read_dir(&folder).map_err(|error| failed(&folder, error))? {
            let entry = entry.map_err(|error| failed(&folder, error))?;
            let path = entry.path();
            let refused = || strings::release_entry_refused(&path.display());
            let name = entry.file_name().into_string().map_err(|_| refused())?;
            if prefix.is_empty() && [MANIFEST, SIGNATURE, SETTINGS].contains(&name.as_str()) {
                continue;
            }
            let name = format!("{prefix}{name}");
            // Of the entry, so not of where a link leads.
            let kind = entry.file_type().map_err(|error| failed(&path, error))?;
            if kind.is_dir() {
                folders.push((path, format!("{name}/")));
            } else if kind.is_file() && is_below(&name) {
                let digest = File::open(&path).and_then(Digest::read);
                files.insert(name, digest.map_err(|error| failed(&path, error))?);
            } else {
                return Err(refused());
            }
        }
    }
    Ok(Manifest {
        version: version.to_owned(),
        commit: commit.to_owned(),
        system: Some(system.to_owned()),
        files,
    })
}

/// The manifest of the release page, which lists the archives by their names.
///
/// # Errors
///
/// A file cannot be read, or two have the same name.
pub fn of_archives(archives: &[PathBuf], version: &str, commit: &str) -> Result<Manifest, String> {
    let mut files = BTreeMap::new();
    for path in archives {
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name
            .filter(|name| is_below(name))
            .ok_or_else(|| strings::release_entry_refused(&path.display()))?;
        let digest = File::open(path)
            .and_then(Digest::read)
            .map_err(|error| strings::release_file_failed(&path.display(), &error))?;
        if files.insert(name.to_owned(), digest).is_some() {
            return Err(strings::release_name_twice(&name));
        }
    }
    Ok(Manifest {
        version: version.to_owned(),
        commit: commit.to_owned(),
        system: None,
        files,
    })
}

#[cfg(test)]
mod tests;

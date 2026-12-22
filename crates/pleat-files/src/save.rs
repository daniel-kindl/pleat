//! Atomic save (spec R-009, plan increment 8b): the bytes go to a new
//! temporary file in the target's folder, which is flushed to disk and then
//! renamed over the target in one step. A crash at any point leaves either
//! the old file or the new one complete, never a mix.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::external::{Change, Known, Stamp, change};

/// The steps of a save, for the test hook that stops a save between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The temporary file exists and holds the bytes, not yet flushed.
    Written,
    /// The temporary file is flushed to disk; the target is unchanged.
    Flushed,
    /// The temporary file replaced the target.
    Renamed,
}

/// The temporary files of one process, numbered so that two saves never
/// pick the same name.
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// The suffix of every temporary file a save creates. A leftover one, after
/// a crash, is never the document: its name differs from the target's.
pub(crate) const TEMPORARY_SUFFIX: &str = ".pleat-save";

/// What a save requires of the file just before it replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Required {
    /// Nothing: the caller chose to replace whatever is there.
    Nothing,
    /// As known, or gone: a deleted file is written again.
    KnownOrGone(Known),
    /// Exactly as known.
    Known(Known),
}

impl Required {
    /// Whether the file at `target` is as required.
    fn is_met(self, target: &Path) -> io::Result<bool> {
        Ok(match self {
            Self::Nothing => true,
            Self::KnownOrGone(known) => change(known, Stamp::at(target)?) != Change::Changed,
            Self::Known(known) => change(known, Stamp::at(target)?) == Change::None,
        })
    }
}

/// Saves `bytes` to `path` atomically, keeping the file's permissions. A
/// symbolic link stays a link: the file it points to is replaced.
///
/// Returns the saved file's stamp, to tell a later external change from
/// this save.
///
/// # Errors
///
/// Fails without changing the file when the file is read-only or not
/// writable for this user, the folder is not writable, the disk is full or
/// another write error occurs. The error names the reason; the temporary
/// file is removed.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    save_with(path, bytes, &mut |_| Ok(()))
}

/// [`save`] over a file the document knows as `expected`: when the file
/// changed on disk since, it is not replaced, and the error is one that
/// [`crate::external::is_changed_on_disk`] recognizes (R-011). The file is
/// looked at just before the replace, after the bytes are on disk, so a
/// write by someone else during the save is not overwritten; one in the
/// instant between that look and the rename still is, as no rename can
/// depend on the file it replaces.
///
/// # Errors
///
/// As [`save`], and when the file changed on disk.
pub fn save_checked(path: &Path, bytes: &[u8], expected: Known) -> io::Result<Stamp> {
    save_steps(
        path,
        bytes,
        false,
        Required::KnownOrGone(expected),
        &mut |_| Ok(()),
    )
}

/// [`save_checked`] for a save that nobody asked for, an autosave: a file
/// that was deleted since counts as changed too, and is not written again.
/// Only an explicit save does that.
///
/// The limit of [`save_checked`] holds here too: a write or a delete by
/// someone else in the instant between the last look and the rename is not
/// seen.
///
/// # Errors
///
/// As [`save_checked`], and when the file is gone.
pub fn save_unattended(path: &Path, bytes: &[u8], expected: Known) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::Known(expected), &mut |_| {
        Ok(())
    })
}

/// [`save`] for a file only this user may read, even when it is new: a
/// recovery checkpoint, which holds a document's text. Without `private`,
/// a new file gets the folder's default permissions.
pub(crate) fn save_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    save_steps(path, bytes, true, Required::Nothing, &mut |_| Ok(())).map(|_| ())
}

/// [`save`], calling `hook` after each step. An error from the hook stops
/// the save there, as a crash would, but removes the temporary file.
pub(crate) fn save_with(
    path: &Path,
    bytes: &[u8],
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::Nothing, hook)
}

/// [`save_checked`], calling `hook` after each step.
#[cfg(test)]
pub(crate) fn save_checked_with(
    path: &Path,
    bytes: &[u8],
    expected: Known,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::KnownOrGone(expected), hook)
}

/// [`save_unattended`], calling `hook` after each step.
#[cfg(test)]
pub(crate) fn save_unattended_with(
    path: &Path,
    bytes: &[u8],
    expected: Known,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::Known(expected), hook)
}

fn save_steps(
    path: &Path,
    bytes: &[u8],
    private: bool,
    required: Required,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<Stamp> {
    let target = resolve(path)?;
    let existing = open_existing(&target)?;
    let existed = existing.is_some();
    if private && existed {
        // Replacing would keep that file's permissions: whoever made it could
        // read the private text.
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a private file must be new, and this one exists",
        ));
    }
    let (temporary, file) = create_temporary(&target, existed || private)?;
    let written = write_temporary(file, bytes, existing.as_ref(), hook);
    // The old file's handle is not needed past this point. (On Windows it
    // was closed in `open_existing`, so ReplaceFileW finds nobody holding
    // the file.)
    #[cfg(target_os = "linux")]
    drop(existing);
    let result = written
        .and_then(|(file, identity)| {
            // The saved file's stamp, from the written file itself: a stat
            // of the path after the rename would take in a write by someone
            // else that lands in between. Neither the rename nor
            // ReplaceFileW changes the time or the size.
            let stamp = Stamp::of_file(&file)?;
            if !required.is_met(&target)? {
                return Err(crate::external::changed_on_disk());
            }
            // A link pointed elsewhere meanwhile: the save would go to the
            // file it pointed to, no longer the path's.
            if resolve(path).ok().as_deref() != Some(target.as_path()) {
                return Err(crate::external::changed_on_disk());
            }
            // Windows moves only a file nobody holds. Its file ids carry a
            // sequence number, so a file made later never gets this one's.
            #[cfg(windows)]
            drop(file);
            check_identity(
                &temporary,
                identity,
                "another process replaced the save's temporary file; nothing was saved",
            )?;
            replace(&temporary, &target, existed)?;
            check_identity(
                &target,
                identity,
                "another process replaced the saved file right after the save",
            )?;
            // Held open until here on Unix, so that no other file could get
            // its inode between the checks.
            #[cfg(unix)]
            drop(file);
            Ok(stamp)
        })
        .and_then(|stamp| hook(Step::Renamed).map(|()| stamp));
    match result {
        // Someone else deleting the file is no failed replace: an unattended
        // save stopped before it.
        Err(error)
            if existed && !target.exists() && !crate::external::is_changed_on_disk(&error) =>
        {
            // The OS removed the old file without putting the new one in its
            // place: the temporary file holds the only copy of the text.
            Err(io::Error::new(
                error.kind(),
                format!("{error}; the text is in {}", temporary.display()),
            ))
        }
        Err(error) => {
            // Best effort: the error that stopped the save matters more.
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
        Ok(stamp) => Ok(stamp),
    }
}

/// The file to replace: the target of a symbolic link, else `path`.
pub(crate) fn resolve(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A rename over a link whose file is missing would replace the
            // link with a file.
            if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the symbolic link points to a missing file",
                ))
            } else {
                Ok(path.to_path_buf())
            }
        }
        Err(error) => Err(error),
    }
}

/// The file a save replaces, opened once: its handle, not its path again,
/// gives the metadata and the access list, so another process that swaps
/// the file meanwhile cannot make the save block or copy the wrong file.
struct Existing {
    #[cfg(target_os = "linux")]
    file: File,
    #[cfg(unix)]
    metadata: fs::Metadata,
}

/// Opens the existing target, or None for a new file. Fails unless it is a
/// regular file this user may write: a rename needs write access to the
/// folder only, so it would replace a file the user may not write, a
/// read-only one included.
fn open_existing(target: &Path) -> io::Result<Option<Existing>> {
    let read_only = || io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only");
    let mut options = OpenOptions::new();
    // Opening for writing neither truncates nor changes the file.
    options.read(true).write(true);
    // A FIFO or a terminal must neither block the open nor become the
    // process's terminal.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(pleat_os::OPEN_WITHOUT_WAITING);
    }
    let file = match options.open(target) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let bits = fs::metadata(target).is_ok_and(|metadata| metadata.permissions().readonly());
            return Err(if bits { read_only() } else { error });
        }
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "it is not a regular file",
        ));
    }
    // Root may open a read-only file for writing; it stays read-only.
    if metadata.permissions().readonly() {
        return Err(read_only());
    }
    Ok(Some(Existing {
        #[cfg(target_os = "linux")]
        file,
        #[cfg(unix)]
        metadata,
    }))
}

/// The folder of `target`, where the temporary file goes so the rename
/// stays on one file system.
fn folder_of(target: &Path) -> &Path {
    match target.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// Creates a new temporary file next to `target`. Its name is short and
/// does not repeat the document's, so a name at the file system's length
/// limit still leaves room for it. When `private`, as when it replaces an
/// existing file, only the owner may read it until it takes the file's
/// permissions: a crash must not leave a private text readable by others.
fn create_temporary(target: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    loop {
        let number = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = folder_of(target).join(format!(
            ".pleat-{}-{number}{TEMPORARY_SUFFIX}",
            std::process::id()
        ));
        if same_name(&temporary, target) {
            // A document may carry a temporary file's name; writing it in
            // place would not be atomic.
            continue;
        }
        match create_new(&temporary, private) {
            Ok(file) => return Ok((temporary, file)),
            // A leftover of an earlier crash of a process with the same id.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

/// Whether the two paths may name one file in one folder: compared without
/// case, since NTFS and other file systems ignore it.
fn same_name(a: &Path, b: &Path) -> bool {
    match (a.file_name(), b.file_name()) {
        (Some(a), Some(b)) => {
            a.to_string_lossy().to_uppercase() == b.to_string_lossy().to_uppercase()
        }
        _ => false,
    }
}

#[cfg(unix)]
fn create_new(path: &Path, private: bool) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if private {
        options.mode(0o600);
    }
    options.open(path)
}

/// A private file gets an owner-only access list. `ReplaceFileW` then gives
/// the new file the old file's access list.
#[cfg(windows)]
fn create_new(path: &Path, private: bool) -> io::Result<File> {
    if private {
        pleat_os::create_private_file(path)
    } else {
        OpenOptions::new().write(true).create_new(true).open(path)
    }
}

/// Writes the bytes, gives the file the target's mode and flushes it.
fn write_temporary(
    mut file: File,
    bytes: &[u8],
    existing: Option<&Existing>,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<(File, Identity)> {
    file.write_all(bytes)?;
    hook(Step::Written)?;
    // On Unix this keeps the owner, the group, the access list and the
    // mode, in that order: the file stays private (0600) until the last
    // step gives it the old file's access. On Windows ReplaceFileW keeps
    // the attributes and the access list.
    #[cfg(unix)]
    if let Some(existing) = existing {
        let metadata = &existing.metadata;
        keep_owner(&file, metadata)?;
        #[cfg(target_os = "linux")]
        pleat_os::copy_access_list(&existing.file, &file).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("the file's access list cannot be kept: {error}"),
            )
        })?;
        // Last: changing the owner can clear the set-id bits.
        file.set_permissions(metadata.permissions())?;
        // Linux drops the set-group-id bit, without an error, for a user
        // outside the file's group.
        keep_mode(&file, metadata)?;
    }
    #[cfg(not(unix))]
    let _ = existing;
    file.sync_all()?;
    let identity = identity(&file)?;
    hook(Step::Flushed)?;
    Ok((file, identity))
}

/// Which file the temporary file is: its device and inode on Unix, its
/// volume and file id on Windows. In a folder other users may write to,
/// another process could put its own file at the temporary path before the
/// rename, or at the target right after it.
#[cfg(unix)]
type Identity = (u64, u64);

#[cfg(unix)]
fn identity(file: &File) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(unix)]
fn identity_at(path: &Path) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
type Identity = (u32, u64);

#[cfg(windows)]
fn identity(file: &File) -> io::Result<Identity> {
    pleat_os::file_id(file)
}

#[cfg(windows)]
fn identity_at(path: &Path) -> io::Result<Identity> {
    pleat_os::file_id_at(path)
}

/// Fails unless the file at `path` is the temporary file this save wrote.
fn check_identity(path: &Path, identity: Identity, message: &str) -> io::Result<()> {
    if identity_at(path)? == identity {
        Ok(())
    } else {
        Err(io::Error::other(message.to_owned()))
    }
}

/// Gives the temporary file the old file's owner and group. The mode alone
/// would grant its owner and group bits to the writer instead. When they
/// cannot be kept (another user's file, or a group the user is not in;
/// only root may give a file away), the save fails rather than change who
/// may read the file: Save As writes a copy of the user's own.
#[cfg(unix)]
fn keep_owner(file: &File, metadata: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let current = file.metadata()?;
    let owner = (current.uid() != metadata.uid()).then_some(metadata.uid());
    let group = (current.gid() != metadata.gid()).then_some(metadata.gid());
    if owner.is_none() && group.is_none() {
        return Ok(());
    }
    std::os::unix::fs::fchown(file, owner, group).map_err(|error| {
        let whose = if owner.is_some() {
            format!("the file belongs to user {}", metadata.uid())
        } else {
            format!("the file's group {} cannot be kept", metadata.gid())
        };
        io::Error::new(error.kind(), format!("{whose}: {error}"))
    })
}

/// Fails unless the temporary file has the old file's mode, all twelve
/// bits.
#[cfg(unix)]
fn keep_mode(file: &File, metadata: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let wanted = metadata.permissions().mode() & 0o7777;
    let got = file.metadata()?.permissions().mode() & 0o7777;
    if got == wanted {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("the file's mode {wanted:o} cannot be kept (it would be {got:o})"),
        ))
    }
}

/// Renames `temporary` over `target` and flushes the rename to disk.
#[cfg(unix)]
fn replace(temporary: &Path, target: &Path, _existing: bool) -> io::Result<()> {
    // Opened before the rename: a folder that may be written but not read
    // fails here, while the file is still the old one. It must be a folder,
    // and opening it must not wait (a FIFO put in its place).
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(pleat_os::OPEN_FOLDER_WITHOUT_WAITING);
    }
    let folder = options.open(folder_of(target))?;
    fs::rename(temporary, target)?;
    // The rename is durable once the folder's entry is on disk.
    folder.sync_all().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("the file was saved, but flushing its folder to disk failed: {error}"),
        )
    })
}

/// `ReplaceFileW` reports this when it moved the old file to the backup
/// name but could not move the new one into place.
#[cfg(windows)]
const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1177;

/// Replaces an existing target with `ReplaceFileW`, which keeps its
/// attributes; moves to a new one with `MoveFileExW`, flushed to disk.
#[cfg(windows)]
fn replace(temporary: &Path, target: &Path, existing: bool) -> io::Result<()> {
    if !existing {
        return pleat_os::move_new_file(temporary, target);
    }
    // With a backup name, a failed replace leaves both files under their
    // own names, or the old one under the backup name; without one, it
    // can delete the old file and keep the new one elsewhere.
    let backup = PathBuf::from(format!("{}.backup{TEMPORARY_SUFFIX}", temporary.display()));
    match pleat_os::replace_file(target, temporary, &backup) {
        Ok(()) => {
            // A leftover backup is a copy of the old file, never the document.
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(error) if error.raw_os_error() == Some(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2) => {
            match pleat_os::move_new_file(&backup, target) {
                Ok(()) => Err(error),
                Err(_) => Err(io::Error::new(
                    error.kind(),
                    format!("{error}; the old file is now {}", backup.display()),
                )),
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::{Step, TEMPORARY_SUFFIX, same_name, save, save_with};

    /// A new, empty folder for one test. It is created here, never reused: a
    /// folder that exists already is an error, so a test never deletes what
    /// it did not make.
    fn folder(name: &str) -> io::Result<PathBuf> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let folder = std::env::temp_dir().join(format!(
            "pleat-save-{}-{nanos}-{number}-{name}",
            std::process::id()
        ));
        fs::create_dir(&folder)?;
        Ok(folder)
    }

    /// The temporary files left in `folder`.
    fn temporaries(folder: &Path) -> io::Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.to_string_lossy().ends_with(TEMPORARY_SUFFIX) {
                found.push(path);
            }
        }
        Ok(found)
    }

    #[test]
    fn a_save_replaces_the_file_and_leaves_no_temporary_file() -> io::Result<()> {
        let folder = folder("replace")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        save(&file, b"new")?;
        assert_eq!(fs::read(&file)?, b"new");
        save(&folder.join("b.txt"), b"created")?;
        assert_eq!(fs::read(folder.join("b.txt"))?, b"created");
        assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_save_stopped_before_the_rename_keeps_the_old_file() -> io::Result<()> {
        let folder = folder("stopped")?;
        let file = folder.join("a.txt");
        for stop in [Step::Written, Step::Flushed] {
            fs::write(&file, b"old")?;
            let result = save_with(&file, b"new", &mut |step| {
                if step == stop {
                    Err(io::Error::other("stopped"))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err());
            assert_eq!(fs::read(&file)?, b"old", "stopped after {stop:?}");
            assert_eq!(
                temporaries(&folder)?,
                Vec::<PathBuf>::new(),
                "stopped after {stop:?}"
            );
        }
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_save_reports_each_step_in_order() -> io::Result<()> {
        let folder = folder("steps")?;
        let mut steps = Vec::new();
        save_with(&folder.join("a.txt"), b"x", &mut |step| {
            steps.push(step);
            Ok(())
        })?;
        assert_eq!(steps, [Step::Written, Step::Flushed, Step::Renamed]);
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_read_only_file_is_not_replaced() -> io::Result<()> {
        let folder = folder("read-only")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let mut permissions = fs::metadata(&file)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions.clone())?;
        let error = save(&file, b"new").err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read(&file)?, b"old");
        assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
        // Save As to a writable path then succeeds.
        save(&folder.join("b.txt"), b"new")?;
        assert_eq!(fs::read(folder.join("b.txt"))?, b"new");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions)?;
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_missing_folder_fails_with_the_reason() -> io::Result<()> {
        let folder = folder("missing")?;
        let error = save(&folder.join("no-such-folder").join("a.txt"), b"x")
            .err()
            .map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::NotFound));
        fs::remove_dir_all(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_mode_and_the_symbolic_link() -> io::Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = folder("mode")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
        let link = folder.join("link.txt");
        symlink(&file, &link)?;
        save(&link, b"new")?;
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::read(&file)?, b"new");
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
        fs::remove_dir_all(folder)
    }

    /// A folder the process cannot write to. Root writes anyway, so the test
    /// says so and checks nothing there; CI runs it as a normal user.
    #[cfg(unix)]
    #[test]
    fn a_folder_without_write_permission_fails_with_the_reason() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("no-write")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555))?;
        let probe = fs::write(folder.join("probe"), b"");
        let result = save(&file, b"new");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
        if probe.is_ok() {
            eprintln!("not checked: this process writes to read-only folders (root)");
        } else {
            let error = result.err().map(|error| error.kind());
            assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
            assert_eq!(fs::read(&file)?, b"old");
        }
        fs::remove_dir_all(folder)
    }

    /// A full disk: `PLEAT_FULL_DISK_DIR` names a small, otherwise empty
    /// file system (CI mounts a 1 MiB tmpfs). Without it the test says so.
    #[test]
    fn a_full_disk_fails_and_keeps_the_old_file() -> io::Result<()> {
        let Some(folder) = std::env::var_os("PLEAT_FULL_DISK_DIR").map(PathBuf::from) else {
            eprintln!("not checked: set PLEAT_FULL_DISK_DIR to a small file system");
            return Ok(());
        };
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let result = save(&file, &vec![b'x'; 4 << 20]);
        let error = result.err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::StorageFull));
        assert_eq!(fs::read(&file)?, b"old");
        assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
        fs::remove_file(file)
    }

    /// Runs this test binary again with one test and the environment `env`:
    /// the child does the save, so it can crash or be killed for real, and
    /// starts with no temporary file numbered yet.
    fn child(test: &str, env: &[(&str, &Path)]) -> io::Result<std::process::Child> {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command
            .args([test, "--exact", "--nocapture", "--test-threads=1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        for (name, value) in env {
            command.env(name, value);
        }
        command.spawn()
    }

    /// The child of [`a_crash_at_each_step_leaves_one_complete_file`]: saves
    /// `new` and aborts the process after the step `PLEAT_CRASH_AT` names.
    #[test]
    fn crash_child() {
        let (Some(file), Some(at)) = (
            std::env::var_os("PLEAT_CRASH_FILE"),
            std::env::var("PLEAT_CRASH_AT").ok(),
        ) else {
            return;
        };
        let _ = save_with(Path::new(&file), b"new", &mut |step| {
            if format!("{step:?}") == at {
                std::process::abort();
            }
            Ok(())
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_crash_at_each_step_leaves_one_complete_file() -> io::Result<()> {
        let folder = folder("crash")?;
        let file = folder.join("a.txt");
        for (at, expected) in [
            ("Written", &b"old"[..]),
            ("Flushed", b"old"),
            ("Renamed", b"new"),
        ] {
            fs::write(&file, b"old")?;
            let status = child(
                "save::tests::crash_child",
                &[
                    ("PLEAT_CRASH_FILE", &file),
                    ("PLEAT_CRASH_AT", Path::new(at)),
                ],
            )?
            .wait()?;
            {
                use std::os::unix::process::ExitStatusExt;
                assert_eq!(status.signal(), Some(6), "the child did not abort at {at}");
            }
            assert_eq!(fs::read(&file)?, expected, "crash at {at}");
            // A leftover temporary file is never the document, and the next
            // save still works.
            for temporary in temporaries(&folder)? {
                assert_ne!(temporary, file);
            }
            save(&file, b"after")?;
            assert_eq!(fs::read(&file)?, b"after");
        }
        fs::remove_dir_all(folder)
    }

    /// The two texts the kill loop saves in turn, large enough that a kill
    /// often lands inside a write.
    fn loop_text(which: u8) -> Vec<u8> {
        vec![b'a' + which; 1 << 20]
    }

    /// The child of [`a_kill_at_any_time_leaves_one_complete_file`]: saves
    /// the two texts in turn until it is killed.
    #[test]
    fn save_loop_child() {
        let Some(file) = std::env::var_os("PLEAT_LOOP_FILE") else {
            return;
        };
        let texts = [loop_text(0), loop_text(1)];
        for round in 0.. {
            if save(Path::new(&file), &texts[(round + 1) % 2]).is_err() {
                return;
            }
            if round == 0 {
                // The parent kills only after this line: a save completed.
                // Standard output is the pipe the parent reads.
                #[allow(clippy::print_stdout)]
                {
                    println!("pleat-saved");
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_kill_at_any_time_leaves_one_complete_file() -> io::Result<()> {
        use std::io::BufRead;
        use std::os::unix::process::ExitStatusExt;
        let folder = folder("kill")?;
        let file = folder.join("a.txt");
        fs::write(&file, loop_text(0))?;
        let texts = [loop_text(0), loop_text(1)];
        let mut seen = [false, false];
        // A fixed sequence of delays from 0 to 39 ms, so a failure repeats.
        let mut state: u64 = 0x5eed;
        for round in 0..40 {
            let mut saver = child(
                "save::tests::save_loop_child",
                &[("PLEAT_LOOP_FILE", &file)],
            )?;
            let output = saver
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("no stdout"))?;
            // libtest prints the test's name on the same line first.
            let completed = io::BufReader::new(output)
                .lines()
                .any(|line| line.is_ok_and(|line| line.ends_with("pleat-saved")));
            assert!(completed, "round {round}: the child never completed a save");
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let delay = (state >> 33) % 40;
            std::thread::sleep(std::time::Duration::from_millis(delay));
            saver.kill()?;
            let status = saver.wait()?;
            assert_eq!(
                status.signal(),
                Some(9),
                "round {round}: the child was not killed"
            );
            let text = fs::read(&file)?;
            let which = texts.iter().position(|candidate| *candidate == text);
            let Some(which) = which else {
                panic!(
                    "round {round}: the file is neither text ({} bytes)",
                    text.len()
                );
            };
            seen[which] = true;
        }
        // Both texts were on disk at some kill: the child kept saving.
        assert_eq!(seen, [true, true]);
        fs::remove_dir_all(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_file_is_private_until_it_takes_the_mode() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("private")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        let mut modes = Vec::new();
        save_with(&file, b"new", &mut |step| {
            if step == Step::Written {
                for temporary in temporaries(&folder)? {
                    modes.push(fs::metadata(temporary)?.permissions().mode() & 0o777);
                }
            }
            Ok(())
        })?;
        assert_eq!(modes, [0o600]);
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o644);
        fs::remove_dir_all(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_missing_file_is_not_replaced() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let folder = folder("dangling")?;
        let link = folder.join("link.txt");
        symlink(folder.join("missing.txt"), &link)?;
        let error = save(&link, b"new").err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::NotFound));
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        fs::remove_dir_all(folder)
    }

    /// A file whose owner may not write it, though its group may, so it is
    /// not read-only by its bits, in a folder the owner may write. Root
    /// writes anyway, so the test says so and checks nothing there.
    #[cfg(unix)]
    #[test]
    fn a_file_this_user_may_not_write_is_not_replaced() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("not-writable")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o464))?;
        if fs::OpenOptions::new().write(true).open(&file).is_ok() {
            eprintln!("not checked: this process writes files it has no write bit for (root)");
        } else {
            let error = save(&file, b"new").err().map(|error| error.kind());
            assert_eq!(error, Some(io::ErrorKind::PermissionDenied));
            assert_eq!(fs::read(&file)?, b"old");
        }
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        fs::remove_dir_all(folder)
    }

    /// A folder that may be written and entered but not read: the save
    /// fails before the rename. Root reads anyway; the test says so.
    #[cfg(unix)]
    #[test]
    fn a_folder_without_read_permission_fails_before_the_rename() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("no-read")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o300))?;
        let readable = fs::File::open(&folder).is_ok();
        let result = save(&file, b"new");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
        if readable {
            eprintln!("not checked: this process reads folders it has no read bit for (root)");
        } else {
            assert!(result.is_err());
            assert_eq!(fs::read(&file)?, b"old");
            assert_eq!(temporaries(&folder)?, Vec::<PathBuf>::new());
        }
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_name_at_the_length_limit_still_saves() -> io::Result<()> {
        let folder = folder("long-name")?;
        // 255 bytes, the limit of ext4 and NTFS for one name.
        let file = folder.join(format!("{}.txt", "n".repeat(251)));
        save(&file, b"new")?;
        save(&file, b"newer")?;
        assert_eq!(fs::read(&file)?, b"newer");
        fs::remove_dir_all(folder)
    }

    /// The temporary file of a save over an existing file has a protected,
    /// owner-only access list, whatever the folder grants. `icacls` lists
    /// it; the names are those of an English Windows, as on CI.
    #[cfg(windows)]
    #[test]
    fn a_temporary_file_is_private_until_it_replaces_the_file() -> io::Result<()> {
        let folder = folder("private")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let mut listings = Vec::new();
        save_with(&file, b"new", &mut |step| {
            if step == Step::Written {
                for temporary in temporaries(&folder)? {
                    let output = std::process::Command::new("icacls")
                        .arg(&temporary)
                        .output()?;
                    listings.push(String::from_utf8_lossy(&output.stdout).into_owned());
                }
            }
            Ok(())
        })?;
        assert_eq!(listings.len(), 1);
        // icacls prints the path first; only the entries matter.
        let listing = listings[0].replace(&folder.display().to_string(), "");
        let listing = &listing;
        assert!(listing.contains("OWNER RIGHTS:(F)"), "{listing}");
        for broad in ["Users", "Everyone", "Authenticated Users"] {
            assert!(!listing.contains(broad), "{listing}");
        }
        assert_eq!(fs::read(&file)?, b"new");
        fs::remove_dir_all(folder)
    }

    #[test]
    fn names_that_differ_only_in_case_are_the_same() {
        let temporary = Path::new(".pleat-7-0.pleat-save");
        assert!(same_name(temporary, Path::new("/x/.PLEAT-7-0.PLEAT-SAVE")));
        // U+017F, the long s, is an upper-case S on NTFS too.
        assert!(same_name(
            temporary,
            Path::new(".pleat-7-0.pleat-\u{17f}ave")
        ));
        assert!(!same_name(temporary, Path::new(".pleat-7-1.pleat-save")));
    }

    /// The child of [`a_document_named_like_a_temporary_file_is_saved_atomically`]:
    /// a fresh process, so the first temporary number is 0. Saves to the
    /// exact name of number 0, then to number 2 in upper case, and panics if
    /// the document exists before its rename (it was written in place).
    #[test]
    fn temporary_name_child() {
        let Some(folder) = std::env::var_os("PLEAT_NAME_FOLDER").map(PathBuf::from) else {
            return;
        };
        let id = std::process::id();
        for name in [
            format!(".pleat-{id}-0{TEMPORARY_SUFFIX}"),
            format!(".pleat-{id}-2{TEMPORARY_SUFFIX}").to_uppercase(),
        ] {
            let file = folder.join(name);
            let mut existed = Vec::new();
            let saved = save_with(&file, b"new", &mut |step| {
                if step == Step::Written {
                    existed.push(file.exists());
                }
                Ok(())
            });
            assert!(saved.is_ok(), "{saved:?}");
            assert_eq!(existed, [false], "{} was written in place", file.display());
        }
    }

    #[test]
    fn a_document_named_like_a_temporary_file_is_saved_atomically() -> io::Result<()> {
        let folder = folder("temporary-name")?;
        let status = child(
            "save::tests::temporary_name_child",
            &[("PLEAT_NAME_FOLDER", &folder)],
        )?
        .wait()?;
        assert!(status.success(), "the child failed: {status}");
        fs::remove_dir_all(folder)
    }

    /// A named-user entry of a POSIX access list survives a save. Needs
    /// `setfacl` and a file system with access lists; else it says so.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_save_keeps_the_access_list() -> io::Result<()> {
        use std::process::Command;
        let folder = folder("acl")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let set = Command::new("setfacl")
            .args(["-m", "u:nobody:r,g::-"])
            .arg(&file)
            .status();
        if !set.is_ok_and(|status| status.success()) {
            eprintln!("not checked: setfacl is missing or the file system has no access lists");
            return fs::remove_dir_all(folder);
        }
        let list = |path: &Path| -> io::Result<String> {
            let output = Command::new("getfacl")
                .args(["--omit-header", "--absolute-names"])
                .arg(path)
                .output()?;
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        };
        let before = list(&file)?;
        save(&file, b"new")?;
        assert_eq!(list(&file)?, before);
        assert!(before.contains("user:nobody:r--"), "{before}");
        fs::remove_dir_all(folder)
    }

    /// A file of a group other than the user's primary one keeps its group.
    /// Needs a user in a second group (CI's runner is); else it says so.
    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_group() -> io::Result<()> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let folder = folder("group")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let primary = fs::metadata(&file)?.gid();
        let output = std::process::Command::new("id").arg("-G").output()?;
        let other = String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .filter_map(|group| group.parse::<u32>().ok())
            .find(|&group| group != primary);
        let Some(other) = other else {
            eprintln!("not checked: this user is in one group only");
            return fs::remove_dir_all(folder);
        };
        std::os::unix::fs::chown(&file, None, Some(other))?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
        save(&file, b"new")?;
        assert_eq!(fs::metadata(&file)?.gid(), other);
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
        fs::remove_dir_all(folder)
    }

    /// A file without an access list stays without one, though the folder
    /// has a default list that a new file would inherit.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_save_does_not_inherit_the_folders_access_list() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let folder = folder("default-acl")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
        let set = Command::new("setfacl")
            .args(["-d", "-m", "u:nobody:r"])
            .arg(&folder)
            .status();
        if !set.is_ok_and(|status| status.success()) {
            eprintln!("not checked: setfacl is missing or the file system has no access lists");
            return fs::remove_dir_all(folder);
        }
        save(&file, b"new")?;
        let output = Command::new("getfacl")
            .args(["--omit-header", "--absolute-names"])
            .arg(&file)
            .output()?;
        let list = String::from_utf8_lossy(&output.stdout);
        assert!(!list.contains("nobody"), "{list}");
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
        fs::remove_dir_all(folder)
    }

    /// Another user's file keeps its owner when root saves it. A normal
    /// user cannot give a file away, so there the save fails instead; that
    /// case needs a second user and is not checked here.
    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_owner() -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let folder = folder("owner")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        if std::os::unix::fs::chown(&file, Some(65_534), None).is_err() {
            eprintln!("not checked: only root can give a file to another user");
            return fs::remove_dir_all(folder);
        }
        save(&file, b"new")?;
        assert_eq!(fs::metadata(&file)?.uid(), 65_534);
        assert_eq!(fs::read(&file)?, b"new");
        fs::remove_dir_all(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_is_refused_without_blocking() -> io::Result<()> {
        let folder = folder("fifo")?;
        let fifo = folder.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status()?;
        assert!(made.success());
        let error = save(&fifo, b"new").err().map(|error| error.kind());
        assert_eq!(error, Some(io::ErrorKind::InvalidInput));
        fs::remove_dir_all(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_set_id_and_sticky_bits() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("set-id")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o2640))?;
        save(&file, b"new")?;
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o7777, 0o2640);
        fs::remove_dir_all(folder)
    }

    /// Another process puts its own file at the temporary path before the
    /// rename: the save fails and the document stays the old one.
    #[cfg(unix)]
    #[test]
    fn a_swapped_temporary_file_is_not_installed() -> io::Result<()> {
        let folder = folder("swapped")?;
        let file = folder.join("a.txt");
        fs::write(&file, b"old")?;
        let decoy = folder.join("decoy");
        let result = save_with(&file, b"new", &mut |step| {
            if step == Step::Flushed {
                fs::write(&decoy, b"theirs")?;
                for temporary in temporaries(&folder)? {
                    fs::rename(&decoy, temporary)?;
                }
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&file)?, b"old");
        fs::remove_dir_all(folder)
    }
}

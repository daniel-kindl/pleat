//! Atomic save (spec R-009, plan increment 8b): the bytes go to a new
//! temporary file in the target's folder, which is flushed to disk and then
//! renamed over the target in one step. A crash at any point leaves either
//! the old file or the new one complete, never a mix.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::external::{Change, Known, Stamp, change};
use pleat_strings::files as strings;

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
    /// The same as [`Self::KnownOrGone`], and no link: Pleat made the file.
    Own(Known),
}

impl Required {
    /// The file that a save to `path` replaces.
    fn target(self, path: &Path) -> io::Result<PathBuf> {
        if !matches!(self, Self::Own(_)) {
            return resolve(path);
        }
        match fs::symlink_metadata(path) {
            Ok(metadata) if !metadata.is_file() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                strings::NOT_A_REGULAR_FILE,
            )),
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(path.to_path_buf()),
        }
    }

    /// Whether the file at `target` is as required.
    fn is_met(self, target: &Path) -> io::Result<bool> {
        Ok(match self {
            Self::Nothing => true,
            Self::KnownOrGone(known) | Self::Own(known) => {
                change(known, Stamp::at(target)?) != Change::Changed
            }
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

/// [`save_checked`] for a file that nobody but Pleat makes: nothing else that is
/// at `path`, also a link, is followed or replaced.
///
/// The limit of [`save_checked`] holds here too: what someone else puts there in
/// the instant between the last look and the rename is replaced, but not
/// followed.
///
/// # Errors
///
/// As [`save_checked`], and when there is something else than a regular file.
pub fn save_own(path: &Path, bytes: &[u8], expected: Known) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::Own(expected), &mut |_| Ok(()))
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

/// [`save_own`], calling `hook` after each step.
#[cfg(all(test, unix))]
pub(crate) fn save_own_with(
    path: &Path,
    bytes: &[u8],
    expected: Known,
    hook: &mut dyn FnMut(Step) -> io::Result<()>,
) -> io::Result<Stamp> {
    save_steps(path, bytes, false, Required::Own(expected), hook)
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
    let target = required.target(path)?;
    let existing = open_existing(&target)?;
    let existed = existing.is_some();
    if private && existed {
        // Replacing would keep that file's permissions: whoever made it could
        // read the private text.
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            strings::PRIVATE_FILE_EXISTS,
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
            if required.target(path).ok().as_deref() != Some(target.as_path()) {
                return Err(crate::external::changed_on_disk());
            }
            // Windows moves only a file nobody holds. Its file ids carry a
            // sequence number, so a file made later never gets this one's.
            #[cfg(windows)]
            drop(file);
            check_identity(&temporary, identity, strings::TEMPORARY_FILE_REPLACED)?;
            replace(&temporary, &target, existed)?;
            check_identity(&target, identity, strings::SAVED_FILE_REPLACED)?;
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
                strings::text_is_in(&error, &temporary.display()),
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
                    strings::LINK_TO_NOTHING,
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
    let read_only = || io::Error::new(io::ErrorKind::PermissionDenied, strings::FILE_IS_READ_ONLY);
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
            strings::NOT_A_REGULAR_FILE,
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
        pleat_os::copy_access_list(&existing.file, &file)
            .map_err(|error| io::Error::new(error.kind(), strings::access_list_lost(&error)))?;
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
            strings::belongs_to(&metadata.uid())
        } else {
            strings::group_lost(&metadata.gid())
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
            strings::mode_lost(&format!("{wanted:o}"), &format!("{got:o}")),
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
    folder
        .sync_all()
        .map_err(|error| io::Error::new(error.kind(), strings::saved_but_not_flushed(&error)))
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
                    strings::old_file_is_now(&error, &backup.display()),
                )),
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;

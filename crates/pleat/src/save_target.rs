//! Where a save goes and in which format (plan increment 8a, spec R-008):
//! the document's file and encoding, and the Save as UTF-8 offer that a
//! refused save leaves. Kept apart from the view so the rules are tested
//! without a window.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pleat_files::external::{Change, Known, Stamp, change, is_changed_on_disk};
use pleat_files::{FileFormat, Unrepresentable};

/// Why a save wrote nothing.
#[derive(Debug)]
pub enum SaveError {
    /// The format cannot represent the text; the file was not touched.
    Unrepresentable(Unrepresentable),
    /// Writing the file failed.
    Write(io::Error),
    /// The file changed on disk since it was opened or last saved, and the
    /// save was not an explicit overwrite: the file was not touched
    /// (R-011).
    Conflict,
}

/// The number of a document. No other one of this process has it, so that the
/// answer of a dialog or of a plugin asked for another one is recognized.
#[derive(Clone, Copy, Debug)]
struct Number(u64);

impl Default for Number {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// The file a document saves to, its format and the pending offer.
#[derive(Debug, Default)]
pub struct SaveTarget {
    path: Option<PathBuf>,
    format: FileFormat,
    /// Where a save went that the format could not represent. Save as
    /// UTF-8 goes there: after Save As, that is not the document's path.
    utf8_offer: Option<PathBuf>,
    /// Whether the refused save was an explicit overwrite of a file that
    /// changed on disk (Alt+O): Save as UTF-8 then overwrites it too.
    utf8_overwrite: bool,
    document: Number,
    /// What the document knows of its file, to tell an external change.
    known: Known,
}

impl SaveTarget {
    /// A document read from `path`, whose file was as `known` then, or a
    /// new one without a path.
    pub fn new(path: Option<PathBuf>, format: FileFormat, known: Known) -> Self {
        Self {
            path,
            format,
            known,
            ..Self::default()
        }
    }

    /// The document now knows its file as `known`: after a reload, or when
    /// the file was deleted.
    pub fn set_known(&mut self, known: Known) {
        self.known = known;
    }

    /// How the file differs from what the document knows; None without a
    /// path.
    ///
    /// # Errors
    ///
    /// Fails when the file exists but cannot be looked at.
    pub fn file_change(&self) -> io::Result<Option<Change>> {
        self.path
            .as_deref()
            .map(|path| Ok(change(self.known, Stamp::at(path)?)))
            .transpose()
    }

    /// Whether the file did not exist when the document last knew it.
    pub fn is_absent(&self) -> bool {
        matches!(self.known, Known::Absent)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub const fn format(&self) -> FileFormat {
        self.format
    }

    /// Identifies the current document; see [`Self::is_current`].
    pub const fn document(&self) -> u64 {
        self.document.0
    }

    /// Whether `document`, from [`Self::document`], is still the one shown.
    pub const fn is_current(&self, document: u64) -> bool {
        self.document.0 == document
    }

    /// Another document was opened from `path` in `format`; its file was
    /// as `known` then.
    pub fn opened(&mut self, path: PathBuf, format: FileFormat, known: Known) {
        self.path = Some(path);
        self.format = format;
        self.known = known;
        self.utf8_offer = None;
        self.document = Number::default();
    }

    /// Recovered edits replace the document: they save to `path`, if any,
    /// in `format`. Their file may have changed since they were made, so a
    /// plain save over an existing file is a conflict.
    pub fn recovered(&mut self, path: Option<PathBuf>, format: FileFormat) {
        self.path = path;
        self.format = format;
        self.known = Known::Unknown;
        self.utf8_offer = None;
        self.document = Number::default();
    }

    /// A save to `path` was refused because the format cannot represent the
    /// text: Save as UTF-8 now goes there.
    pub fn refused(&mut self, path: PathBuf, overwrite: bool) {
        self.utf8_offer = Some(path);
        self.utf8_overwrite = overwrite;
    }

    /// Whether Save as UTF-8 answers an explicit overwrite.
    pub fn utf8_overwrite(&self) -> bool {
        self.utf8_offer.is_some() && self.utf8_overwrite
    }

    /// The offer is gone: the user cancelled it or changed the text.
    pub fn withdraw_offer(&mut self) {
        self.utf8_offer = None;
    }

    /// Where Save as UTF-8 writes: where the refused save went, while the
    /// offer stands. None when there is no offer to answer.
    pub fn utf8_destination(&self) -> Option<PathBuf> {
        self.utf8_offer.clone()
    }

    /// Encodes `text` in `format` and writes it to `path`, which with
    /// `format` then becomes the document's. A failed save changes neither,
    /// so the next save still goes where the document is. The write is
    /// atomic ([`pleat_files::save`]): the file is the old one or the new
    /// one, never a mix.
    ///
    /// A save to the document's own file whose file changed on disk is
    /// refused, unless `overwrite`: the user chose to replace it, by
    /// Overwrite or by picking the file in Save As (R-011). A deleted file
    /// is no conflict: the save writes it again.
    ///
    /// # Errors
    ///
    /// Fails before touching the file if `format` cannot represent the
    /// text or the file changed, and when the write fails.
    pub fn save(
        &mut self,
        path: PathBuf,
        format: FileFormat,
        text: &str,
        overwrite: bool,
    ) -> Result<(), SaveError> {
        let bytes = pleat_files::encode(text, format).map_err(SaveError::Unrepresentable)?;
        let saved = if !overwrite && self.path.as_ref() == Some(&path) {
            pleat_files::save_checked(&path, &bytes, self.known)
        } else {
            pleat_files::save(&path, &bytes)
        };
        let stamp = saved.map_err(write_error)?;
        self.path = Some(path);
        self.format = format;
        self.known = Known::Present(stamp);
        self.utf8_offer = None;
        Ok(())
    }

    /// Saves `text` to the document's own file, without anyone asking for
    /// it; None without a path, and for recovered edits, which the user
    /// keeps by saving them. It writes only while the file is as the
    /// document knows it: a file that changed or was deleted waits for the
    /// user (R-011). A pending Save as UTF-8 offer stays as it is.
    pub fn autosave(&mut self, text: &str) -> Option<Result<(), SaveError>> {
        let path = self.path.as_deref()?;
        if self.known == Known::Unknown {
            return None;
        }
        let saved = pleat_files::encode(text, self.format)
            .map_err(SaveError::Unrepresentable)
            .and_then(|bytes| {
                pleat_files::save_unattended(path, &bytes, self.known).map_err(write_error)
            });
        Some(saved.map(|stamp| self.known = Known::Present(stamp)))
    }
}

/// Tells a save that found the file changed from one that failed.
fn write_error(error: io::Error) -> SaveError {
    if is_changed_on_disk(&error) {
        SaveError::Conflict
    } else {
        SaveError::Write(error)
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use pleat_files::external::Known;
    use pleat_files::{FileFormat, TextEncoding};

    use super::{SaveError, SaveTarget};

    const SHIFT_JIS: FileFormat = FileFormat {
        encoding: TextEncoding::ShiftJis,
        bom: false,
    };

    fn shift_jis_file() -> SaveTarget {
        SaveTarget::new(Some(PathBuf::from("a.txt")), SHIFT_JIS, Known::Absent)
    }

    #[test]
    fn save_as_utf8_answers_an_overwrite_as_an_overwrite() {
        let mut target = SaveTarget::default();
        target.refused(PathBuf::from("b.txt"), true);
        assert!(target.utf8_overwrite());
        target.refused(PathBuf::from("b.txt"), false);
        assert!(!target.utf8_overwrite());
        target.refused(PathBuf::from("b.txt"), true);
        target.withdraw_offer();
        assert!(!target.utf8_overwrite());
    }

    #[test]
    fn save_as_utf8_goes_where_the_refused_save_went() {
        let mut target = shift_jis_file();
        // Save As to b.txt is refused: F8 must not write a.txt.
        target.refused(PathBuf::from("b.txt"), false);
        assert_eq!(target.utf8_destination(), Some(PathBuf::from("b.txt")));
    }

    #[test]
    fn an_edit_or_cancel_withdraws_the_offer() {
        let mut target = shift_jis_file();
        target.refused(PathBuf::from("b.txt"), false);
        target.withdraw_offer();
        // F8 then has nothing to answer, and writes no file.
        assert_eq!(target.utf8_destination(), None);
    }

    #[test]
    fn without_a_refused_save_there_is_no_offer() {
        assert_eq!(shift_jis_file().utf8_destination(), None);
        assert_eq!(SaveTarget::default().utf8_destination(), None);
    }

    /// A fresh folder for one test.
    fn folder(name: &str) -> io::Result<PathBuf> {
        let folder =
            std::env::temp_dir().join(format!("pleat-save-target-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    #[test]
    fn a_failed_write_keeps_the_path_and_format() -> io::Result<()> {
        let folder = folder("failed")?;
        let mut target = shift_jis_file();
        target.refused(folder.join("b.txt"), false);
        // F8 to a folder that does not exist: the write fails.
        let missing = folder.join("no-such-folder").join("b.txt");
        let result = target.save(missing, FileFormat::default(), "é\n", false);
        assert!(matches!(result, Err(SaveError::Write(_))));
        assert_eq!(target.format(), SHIFT_JIS);
        assert_eq!(target.path(), Some(PathBuf::from("a.txt").as_path()));
        assert_eq!(target.utf8_destination(), Some(folder.join("b.txt")));
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn an_unrepresentable_save_leaves_the_file_and_target_unchanged() -> io::Result<()> {
        let folder = folder("unrepresentable")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"old\n")?;
        let mut target = SaveTarget::new(Some(file.clone()), SHIFT_JIS, Known::at(&file)?);
        let result = target.save(file.clone(), SHIFT_JIS, "é\n", false);
        assert!(matches!(result, Err(SaveError::Unrepresentable(_))));
        assert_eq!(std::fs::read(&file)?, b"old\n");
        assert_eq!(target.format(), SHIFT_JIS);
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn a_written_save_takes_the_path_and_format_and_answers_the_offer() -> io::Result<()> {
        let folder = folder("written")?;
        let mut target = shift_jis_file();
        let b = folder.join("b.txt");
        target.refused(b.clone(), false);
        assert!(
            target
                .save(b.clone(), FileFormat::default(), "é\n", false)
                .is_ok()
        );
        assert_eq!(std::fs::read(&b)?, "é\n".as_bytes());
        assert_eq!(target.format(), FileFormat::default());
        assert_eq!(target.path(), Some(b.as_path()));
        assert_eq!(target.utf8_destination(), None);
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn save_as_after_a_failed_save_writes_the_text_there() -> io::Result<()> {
        let folder = folder("save-as")?;
        let read_only = folder.join("a.txt");
        std::fs::write(&read_only, b"old\n")?;
        let mut permissions = std::fs::metadata(&read_only)?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&read_only, permissions.clone())?;
        let mut target = SaveTarget::new(
            Some(read_only.clone()),
            FileFormat::default(),
            Known::at(&read_only)?,
        );
        let result = target.save(read_only.clone(), FileFormat::default(), "new\n", false);
        assert!(matches!(result, Err(SaveError::Write(_))));
        assert_eq!(std::fs::read(&read_only)?, b"old\n");
        // The document still belongs to a.txt; Save As to b.txt succeeds.
        assert_eq!(target.path(), Some(read_only.as_path()));
        let other = folder.join("b.txt");
        assert!(
            target
                .save(other.clone(), FileFormat::default(), "new\n", false)
                .is_ok()
        );
        assert_eq!(std::fs::read(&other)?, b"new\n");
        assert_eq!(target.path(), Some(other.as_path()));
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&read_only, permissions)?;
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn a_dialog_answer_for_an_earlier_document_is_stale() {
        let mut target = shift_jis_file();
        let asked = target.document();
        assert!(target.is_current(asked));
        target.opened(
            PathBuf::from("other.txt"),
            FileFormat::default(),
            Known::Absent,
        );
        assert!(!target.is_current(asked));
    }

    /// A window has one target for each tab.
    #[test]
    fn no_two_targets_have_the_same_document() {
        let targets = [SaveTarget::default(), SaveTarget::default()];
        assert!(!targets[0].is_current(targets[1].document()));
    }

    #[test]
    fn opening_another_document_withdraws_the_offer() {
        let mut target = shift_jis_file();
        target.refused(PathBuf::from("b.txt"), false);
        target.opened(
            PathBuf::from("other.txt"),
            FileFormat::default(),
            Known::Absent,
        );
        assert_eq!(target.utf8_destination(), None);
    }

    #[test]
    fn a_save_over_a_file_changed_on_disk_is_refused_unless_it_overwrites() -> io::Result<()> {
        let folder = folder("conflict")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"old\n")?;
        let mut target =
            SaveTarget::new(Some(file.clone()), FileFormat::default(), Known::at(&file)?);
        // Someone else writes the file: another size, so another stamp.
        std::fs::write(&file, b"theirs\n")?;
        let result = target.save(file.clone(), FileFormat::default(), "mine\n", false);
        assert!(matches!(result, Err(SaveError::Conflict)));
        assert_eq!(std::fs::read(&file)?, b"theirs\n");
        // Overwrite is the explicit choice.
        assert!(
            target
                .save(file.clone(), FileFormat::default(), "mine\n", true)
                .is_ok()
        );
        assert_eq!(std::fs::read(&file)?, b"mine\n");
        // The save's own stamp is known now: saving again is no conflict.
        assert!(
            target
                .save(file.clone(), FileFormat::default(), "again\n", false)
                .is_ok()
        );
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn a_deleted_file_is_saved_again_without_a_conflict() -> io::Result<()> {
        let folder = folder("deleted")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"old\n")?;
        let mut target =
            SaveTarget::new(Some(file.clone()), FileFormat::default(), Known::at(&file)?);
        std::fs::remove_file(&file)?;
        assert!(
            target
                .save(file.clone(), FileFormat::default(), "kept\n", false)
                .is_ok()
        );
        assert_eq!(std::fs::read(&file)?, b"kept\n");
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn recovered_edits_do_not_silently_replace_an_existing_file() -> io::Result<()> {
        let folder = folder("recovered")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"on disk\n")?;
        let mut target = SaveTarget::default();
        target.recovered(Some(file.clone()), FileFormat::default());
        let result = target.save(file.clone(), FileFormat::default(), "recovered\n", false);
        assert!(matches!(result, Err(SaveError::Conflict)));
        assert_eq!(std::fs::read(&file)?, b"on disk\n");
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn an_autosave_writes_the_file_and_neither_makes_nor_answers_an_offer() -> io::Result<()> {
        let folder = folder("autosave")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"old\n")?;
        let mut target = SaveTarget::new(Some(file.clone()), SHIFT_JIS, Known::at(&file)?);
        assert!(matches!(target.autosave("one\n"), Some(Ok(()))));
        assert_eq!(std::fs::read(&file)?, b"one\n");
        // Its own stamp is known: the next one is no conflict.
        assert!(matches!(target.autosave("two\n"), Some(Ok(()))));
        let result = target.autosave("é\n");
        assert!(matches!(result, Some(Err(SaveError::Unrepresentable(_)))));
        assert_eq!(target.utf8_destination(), None);
        // A Save As that was refused still offers its own destination.
        let other = folder.join("b.txt");
        target.refused(other.clone(), false);
        assert!(matches!(target.autosave("three\n"), Some(Ok(()))));
        assert_eq!(target.utf8_destination(), Some(other));
        assert_eq!(std::fs::read(&file)?, b"three\n");
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn an_autosave_needs_the_file_as_it_was() -> io::Result<()> {
        assert!(SaveTarget::default().autosave("untitled\n").is_none());
        let folder = folder("autosave-conflict")?;
        let file = folder.join("a.txt");
        std::fs::write(&file, b"old\n")?;
        let mut target =
            SaveTarget::new(Some(file.clone()), FileFormat::default(), Known::at(&file)?);
        std::fs::write(&file, b"theirs\n")?;
        let result = target.autosave("mine\n");
        assert!(matches!(result, Some(Err(SaveError::Conflict))));
        assert_eq!(std::fs::read(&file)?, b"theirs\n");
        // A deleted file is not written again, unlike by Ctrl+S.
        std::fs::remove_file(&file)?;
        let result = target.autosave("mine\n");
        assert!(matches!(result, Some(Err(SaveError::Conflict))));
        assert!(!file.exists());
        std::fs::remove_dir_all(folder)
    }

    #[test]
    fn recovered_edits_are_not_autosaved_until_the_user_saves_them() -> io::Result<()> {
        let folder = folder("autosave-recovered")?;
        let file = folder.join("a.txt");
        let mut target = SaveTarget::default();
        // Their file is gone: nothing conflicts, but nobody asked for it.
        target.recovered(Some(file.clone()), FileFormat::default());
        assert!(target.autosave("recovered\n").is_none());
        assert!(!file.exists());
        let saved = target.save(file.clone(), FileFormat::default(), "kept\n", false);
        assert!(saved.is_ok());
        assert!(matches!(target.autosave("edited\n"), Some(Ok(()))));
        assert_eq!(std::fs::read(&file)?, b"edited\n");
        std::fs::remove_dir_all(folder)
    }
}

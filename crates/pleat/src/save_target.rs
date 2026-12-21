//! Where a save goes and in which format (plan increment 8a, spec R-008):
//! the document's file and encoding, and the Save as UTF-8 offer that a
//! refused save leaves. Kept apart from the view so the rules are tested
//! without a window.

use std::io;
use std::path::{Path, PathBuf};

use pleat_files::{FileFormat, Unrepresentable};

/// Why a save wrote nothing.
#[derive(Debug)]
pub enum SaveError {
    /// The format cannot represent the text; the file was not touched.
    Unrepresentable(Unrepresentable),
    /// Writing the file failed.
    Write(io::Error),
}

/// The file a document saves to, its format and the pending offer.
#[derive(Debug, Default)]
pub struct SaveTarget {
    path: Option<PathBuf>,
    format: FileFormat,
    /// Where a save went that the format could not represent. Save as
    /// UTF-8 goes there: after Save As, that is not the document's path.
    utf8_offer: Option<PathBuf>,
    /// How many documents were opened, so that the answer of a dialog asked
    /// for an earlier one is recognized.
    document: u64,
}

impl SaveTarget {
    /// A document read from `path`, or a new one without a path.
    pub fn new(path: Option<PathBuf>, format: FileFormat) -> Self {
        Self {
            path,
            format,
            ..Self::default()
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub const fn format(&self) -> FileFormat {
        self.format
    }

    /// Identifies the current document; see [`Self::is_current`].
    pub const fn document(&self) -> u64 {
        self.document
    }

    /// Whether `document`, from [`Self::document`], is still the one shown.
    pub const fn is_current(&self, document: u64) -> bool {
        self.document == document
    }

    /// Another document was opened from `path` in `format`.
    pub fn opened(&mut self, path: PathBuf, format: FileFormat) {
        self.path = Some(path);
        self.format = format;
        self.utf8_offer = None;
        self.document += 1;
    }

    /// Recovered edits replace the document: they save to `path`, if any,
    /// in `format`.
    pub fn recovered(&mut self, path: Option<PathBuf>, format: FileFormat) {
        self.path = path;
        self.format = format;
        self.utf8_offer = None;
        self.document += 1;
    }

    /// A save to `path` was refused because the format cannot represent the
    /// text: Save as UTF-8 now goes there.
    pub fn refused(&mut self, path: PathBuf) {
        self.utf8_offer = Some(path);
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
    /// # Errors
    ///
    /// Fails before touching the file if `format` cannot represent the
    /// text, and when the write fails.
    pub fn save(&mut self, path: PathBuf, format: FileFormat, text: &str) -> Result<(), SaveError> {
        let bytes = pleat_files::encode(text, format).map_err(SaveError::Unrepresentable)?;
        pleat_files::save(&path, &bytes).map_err(SaveError::Write)?;
        self.path = Some(path);
        self.format = format;
        self.utf8_offer = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use pleat_files::{FileFormat, TextEncoding};

    use super::{SaveError, SaveTarget};

    const SHIFT_JIS: FileFormat = FileFormat {
        encoding: TextEncoding::ShiftJis,
        bom: false,
    };

    fn shift_jis_file() -> SaveTarget {
        SaveTarget::new(Some(PathBuf::from("a.txt")), SHIFT_JIS)
    }

    #[test]
    fn save_as_utf8_goes_where_the_refused_save_went() {
        let mut target = shift_jis_file();
        // Save As to b.txt is refused: F8 must not write a.txt.
        target.refused(PathBuf::from("b.txt"));
        assert_eq!(target.utf8_destination(), Some(PathBuf::from("b.txt")));
    }

    #[test]
    fn an_edit_or_cancel_withdraws_the_offer() {
        let mut target = shift_jis_file();
        target.refused(PathBuf::from("b.txt"));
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
        target.refused(folder.join("b.txt"));
        // F8 to a folder that does not exist: the write fails.
        let missing = folder.join("no-such-folder").join("b.txt");
        let result = target.save(missing, FileFormat::default(), "é\n");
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
        let mut target = SaveTarget::new(Some(file.clone()), SHIFT_JIS);
        let result = target.save(file.clone(), SHIFT_JIS, "é\n");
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
        target.refused(b.clone());
        assert!(target.save(b.clone(), FileFormat::default(), "é\n").is_ok());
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
        let mut target = SaveTarget::new(Some(read_only.clone()), FileFormat::default());
        let result = target.save(read_only.clone(), FileFormat::default(), "new\n");
        assert!(matches!(result, Err(SaveError::Write(_))));
        assert_eq!(std::fs::read(&read_only)?, b"old\n");
        // The document still belongs to a.txt; Save As to b.txt succeeds.
        assert_eq!(target.path(), Some(read_only.as_path()));
        let other = folder.join("b.txt");
        assert!(
            target
                .save(other.clone(), FileFormat::default(), "new\n")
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
        target.opened(PathBuf::from("other.txt"), FileFormat::default());
        assert!(!target.is_current(asked));
    }

    #[test]
    fn opening_another_document_withdraws_the_offer() {
        let mut target = shift_jis_file();
        target.refused(PathBuf::from("b.txt"));
        target.opened(PathBuf::from("other.txt"), FileFormat::default());
        assert_eq!(target.utf8_destination(), None);
    }
}

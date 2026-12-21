//! Where a save goes and in which format (plan increment 8a, spec R-008):
//! the document's file and encoding, and the Save as UTF-8 offer that a
//! refused save leaves. Kept apart from the view so the rules are tested
//! without a window.

use std::path::{Path, PathBuf};

use pleat_files::FileFormat;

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

    /// A save to `path` was refused because the format cannot represent the
    /// text: Save as UTF-8 now goes there.
    pub fn refused(&mut self, path: PathBuf) {
        self.utf8_offer = Some(path);
    }

    /// The offer is gone: the user cancelled it or changed the text.
    pub fn withdraw_offer(&mut self) {
        self.utf8_offer = None;
    }

    /// Where Save as UTF-8 writes: where the refused save went, else the
    /// document's file. None means the save dialog must ask.
    pub fn utf8_destination(&self) -> Option<PathBuf> {
        self.utf8_offer.clone().or_else(|| self.path.clone())
    }

    /// The text was written to `path` in `format`: they become the
    /// document's. Called only after the write succeeded, so a failed save
    /// changes neither.
    pub fn written(&mut self, path: PathBuf, format: FileFormat) {
        self.path = Some(path);
        self.format = format;
        self.utf8_offer = None;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pleat_files::{FileFormat, TextEncoding};

    use super::SaveTarget;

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
        // F8 then converts the document's own file, never the old target.
        assert_eq!(target.utf8_destination(), Some(PathBuf::from("a.txt")));
    }

    #[test]
    fn without_a_file_save_as_utf8_asks() {
        let target = SaveTarget::default();
        assert_eq!(target.utf8_destination(), None);
    }

    #[test]
    fn only_a_written_save_changes_the_path_and_format() {
        let mut target = shift_jis_file();
        target.refused(PathBuf::from("b.txt"));
        // A failed write calls nothing: the format stays Shift_JIS.
        assert_eq!(target.format(), SHIFT_JIS);
        target.written(PathBuf::from("b.txt"), FileFormat::default());
        assert_eq!(target.format(), FileFormat::default());
        assert_eq!(target.path(), Some(PathBuf::from("b.txt").as_path()));
        // The offer is answered.
        target.refused(PathBuf::from("c.txt"));
        target.written(PathBuf::from("c.txt"), FileFormat::default());
        assert_eq!(target.utf8_destination(), Some(PathBuf::from("c.txt")));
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
        assert_eq!(target.utf8_destination(), Some(PathBuf::from("other.txt")));
    }
}

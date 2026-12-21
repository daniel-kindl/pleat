//! The clipboard port (spec R-005): the kernel copies, cuts and pastes
//! through a [`Clipboard`], so headless tests use [`MemoryClipboard`] and the
//! editor connects the platform's clipboard.

use crate::{TextBuffer, TextStorage};

/// Text storage outside the buffer that copy, cut and paste use.
pub trait Clipboard {
    /// The text on the clipboard, if it holds text.
    fn read_text(&mut self) -> Option<String>;

    /// Puts `text` on the clipboard.
    fn write_text(&mut self, text: String);
}

/// A clipboard in memory, for tests and for headless use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryClipboard {
    text: Option<String>,
}

impl MemoryClipboard {
    /// An empty clipboard.
    #[must_use]
    pub const fn new() -> Self {
        Self { text: None }
    }

    /// The text on the clipboard, without taking it.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

impl Clipboard for MemoryClipboard {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }

    fn write_text(&mut self, text: String) {
        self.text = Some(text);
    }
}

impl<S: TextStorage> TextBuffer<S> {
    /// Copies the selected text to `clipboard`. An empty selection copies
    /// nothing and leaves the clipboard as it is. Returns whether it copied.
    pub fn copy(&self, clipboard: &mut impl Clipboard) -> bool {
        let range = self.selection.range();
        if range.is_empty() {
            return false;
        }
        clipboard.write_text(self.storage.slice(range));
        true
    }

    /// Copies the selected text to `clipboard` and deletes it, as one undo
    /// step. An empty selection does nothing. Returns whether it cut.
    pub fn cut(&mut self, clipboard: &mut impl Clipboard) -> bool {
        if !self.copy(clipboard) {
            return false;
        }
        let range = self.selection.range();
        self.apply(range, "");
        true
    }

    /// Replaces the selection with the clipboard's text, as one undo step.
    /// Without text on the clipboard it does nothing. Returns whether it
    /// pasted.
    pub fn paste(&mut self, clipboard: &mut impl Clipboard) -> bool {
        let Some(text) = clipboard.read_text() else {
            return false;
        };
        let range = self.selection.range();
        self.apply(range, &text);
        true
    }
}

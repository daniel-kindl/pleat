//! The host functions as a plugin uses them (`docs/abi/v1.md`, sections 8.4
//! and 8.5).

use std::fmt::Write;
use std::marker::PhantomData;

use pleat_plugin_api::{
    Edit, EditResult, MAX_ERROR_LENGTH, Range, Record, Refusal as Error, Status, TextChunk, request,
};

use crate::binding;

/// Pleat during one call into the plugin. Only the thread of the call can use
/// it.
#[derive(Debug)]
pub struct Host {
    call: u64,
    /// Neither `Send` nor `Sync` (section 8.2).
    thread: PhantomData<*const ()>,
}

/// Text of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The document's handle.
    pub document: u64,
    /// The revision the text is from.
    pub revision: u64,
    /// The offset of its first byte in the document.
    pub start: u64,
    /// The document's length in bytes.
    pub length: u64,
    /// The text.
    pub text: String,
}

impl Text {
    /// The offset after its last byte.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.start + self.text.len() as u64
    }
}

impl Host {
    pub(crate) const fn new(call: u64) -> Self {
        Self {
            call,
            thread: PhantomData,
        }
    }

    /// Adds a command. Its identifier starts with the plugin's and a dot.
    /// Needs the capability `commands.register`.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because the user did not grant the
    /// capability.
    pub fn register_command(&self, id: &str, title: &str) -> Result<(), Error> {
        let input = format!(
            r#"{{"point":"command","id":{},"title":{}}}"#,
            json_string(id),
            json_string(title)
        );
        self.request(request::REGISTER, input.as_bytes()).map(drop)
    }

    /// Reads text of a document. Needs the capability `document.read`.
    ///
    /// The text can end before `range` does: at the end of the document, or
    /// where a message is full, which is after about 1 MB. Read on from
    /// [`Text::end`]. If that is `range.start`, stop: the document has no more
    /// text, or `range` ends inside its first character. The text has the
    /// edits that this call made before.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because `range.revision` is neither 0
    /// nor the current revision.
    pub fn read_text(&self, range: Range) -> Result<Text, Error> {
        let result = self.request(request::TEXT_READ, &range.write())?;
        let chunk = TextChunk::read(&result)?;
        Ok(Text {
            document: chunk.document,
            revision: chunk.revision,
            start: chunk.start,
            length: chunk.length,
            text: chunk.text.to_owned(),
        })
    }

    /// Changes a document, and returns its new revision. Needs the capability
    /// `document.edit`. All edits of a call are one undo step.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because the document has another
    /// revision than `edit.base_revision`.
    pub fn edit(&self, edit: &Edit) -> Result<EditResult, Error> {
        EditResult::read(&self.request(request::EDIT, &edit.write())?)
    }

    /// Runs a request and returns its result.
    fn request(&self, kind: u32, input: &[u8]) -> Result<Vec<u8>, Error> {
        let length = binding::request(self.call, kind, input).map_err(|code| self.error(code))?;
        read_all(length, |buffer| binding::result_read(self.call, buffer))
    }

    /// The error of the request that just failed with `code`.
    fn error(&self, code: i32) -> Error {
        let mut message = vec![0; MAX_ERROR_LENGTH];
        let length = binding::error_get(self.call, &mut message).unwrap_or(0);
        message.truncate(length);
        Error::new(
            Status::from_code(code).unwrap_or(Status::Internal),
            String::from_utf8_lossy(&message).into_owned(),
        )
    }

    /// The input of the invocation.
    pub(crate) fn input(&self, length: u32) -> Result<Vec<u8>, Error> {
        read_all(length, |buffer| binding::input_read(self.call, buffer))
    }

    /// Sets the message of the error that the call returns.
    pub(crate) fn fail(&self, error: &Error) {
        // Without the message, the status still says what happened.
        let _ = binding::error_set(self.call, error.to_string().as_bytes());
    }
}

/// Reads all of `length` bytes with `read`, which returns how many it copied.
fn read_all(
    length: u32,
    read: impl FnOnce(&mut [u8]) -> Result<usize, i32>,
) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; length as usize];
    match read(&mut bytes) {
        Ok(copied) if copied == bytes.len() => Ok(bytes),
        Ok(_) => Err(broken("the host gave less than it promised")),
        Err(code) => Err(broken(&format!("the host refused to be read: {code}"))),
    }
}

/// The host breaks the ABI.
fn broken(reason: &str) -> Error {
    Error::new(Status::Internal, reason.to_owned())
}

/// `text` as a JSON string.
fn json_string(text: &str) -> String {
    let mut json = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => json.extend(['\\', character]),
            '\0'..='\x1f' => {
                // Writing to a string cannot fail.
                let _ = write!(json, "\\u{:04x}", u32::from(character));
            }
            _ => json.push(character),
        }
    }
    json.push('"');
    json
}

#[cfg(test)]
mod tests {
    use super::json_string;

    #[test]
    fn a_title_is_escaped() {
        assert_eq!(
            json_string("a \"b\" \\ \n\u{1f}\u{e9}"),
            r#""a \"b\" \\ \u000a\u001fé""#
        );
    }
}

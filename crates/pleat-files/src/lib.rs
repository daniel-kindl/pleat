//! File layer of Pleat, without a UI: turns file bytes into the kernel's
//! UTF-8 text and back (spec R-008, plan increment 8a), and saves them
//! atomically (spec R-009, plan increment 8b).
//!
//! Detection order: a byte order mark, then valid UTF-8, then the guess of
//! chardetng. The text keeps the file's line endings as they are; a BOM is a
//! flag of the [`FileFormat`], not part of the text. Bytes that are invalid
//! for the encoding, or that would not be written back the same, make the
//! document read-only, so a save never rewrites them implicitly.

use std::fmt;

pub mod autosave;
pub mod external;
pub mod folder;
pub mod recovery;
mod save;

use save::save_private;
pub use save::{save, save_checked, save_own, save_unattended};

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{DecoderResult, EncoderResult, Encoding};
use pleat_strings::files as strings;

/// The encodings Pleat reads and writes (spec R-008).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    /// UTF-8, with or without a BOM.
    Utf8,
    /// UTF-16, little-endian.
    Utf16Le,
    /// UTF-16, big-endian.
    Utf16Be,
    /// Windows-1252 (Western European).
    Windows1252,
    /// `Shift_JIS` (Japanese).
    ShiftJis,
    /// GB18030 (Chinese).
    Gb18030,
    /// EUC-KR (Korean).
    EucKr,
}

impl TextEncoding {
    /// Every supported encoding, in the order the UI lists them.
    pub const ALL: [Self; 7] = [
        Self::Utf8,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Windows1252,
        Self::ShiftJis,
        Self::Gb18030,
        Self::EucKr,
    ];

    /// The name the UI shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf16Le => "UTF-16LE",
            Self::Utf16Be => "UTF-16BE",
            Self::Windows1252 => "Windows-1252",
            Self::ShiftJis => "Shift_JIS",
            Self::Gb18030 => "GB18030",
            Self::EucKr => "EUC-KR",
        }
    }

    /// The byte order mark of the encoding; empty for those without one.
    const fn bom(self) -> &'static [u8] {
        match self {
            Self::Utf8 => b"\xEF\xBB\xBF",
            Self::Utf16Le => b"\xFF\xFE",
            Self::Utf16Be => b"\xFE\xFF",
            Self::Windows1252 | Self::ShiftJis | Self::Gb18030 | Self::EucKr => b"",
        }
    }

    /// The `encoding_rs` codec for the legacy encodings. UTF-8 and UTF-16 do
    /// not use it for output: `encoding_rs` encodes UTF-16 targets as UTF-8.
    fn codec(self) -> &'static Encoding {
        match self {
            Self::Utf8 => encoding_rs::UTF_8,
            Self::Utf16Le => encoding_rs::UTF_16LE,
            Self::Utf16Be => encoding_rs::UTF_16BE,
            Self::Windows1252 => encoding_rs::WINDOWS_1252,
            Self::ShiftJis => encoding_rs::SHIFT_JIS,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::EucKr => encoding_rs::EUC_KR,
        }
    }

    const fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16Le | Self::Utf16Be)
    }
}

/// How a document is stored on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileFormat {
    /// The encoding.
    pub encoding: TextEncoding,
    /// Whether the file starts with the encoding's byte order mark.
    pub bom: bool,
}

impl Default for FileFormat {
    /// UTF-8 without a BOM: the format of a new document.
    fn default() -> Self {
        Self {
            encoding: TextEncoding::Utf8,
            bom: false,
        }
    }
}

/// Why a document opened read-only. Offsets count bytes from the start of
/// the file, a BOM included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// The bytes at `offset` are not valid in the encoding. They show as
    /// U+FFFD.
    InvalidBytes {
        /// Where the first invalid sequence starts.
        offset: usize,
    },
    /// The text is valid, but saving it would write different bytes from
    /// `offset` on, because the encoding has two byte sequences for one
    /// character there.
    WouldChange {
        /// The first byte that a save would change.
        offset: usize,
    },
}

/// The result of [`decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The text, without the BOM, with the file's line endings.
    pub text: String,
    /// The detected or chosen format.
    pub format: FileFormat,
    /// Set when the document must not be saved over the file.
    pub read_only: Option<ReadOnlyReason>,
}

/// A character the target encoding cannot represent: the first one in the
/// text, with its line (counted from 1; LF, CRLF and CR each end a line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unrepresentable {
    /// The character.
    pub character: char,
    /// Its line, counted from 1.
    pub line: usize,
    encoding: TextEncoding,
}

impl Unrepresentable {
    /// The encoding that could not represent the character.
    #[must_use]
    pub const fn encoding(&self) -> TextEncoding {
        self.encoding
    }
}

impl fmt::Display for Unrepresentable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&strings::unrepresentable(
            &self.character,
            &format!("{:04X}", u32::from(self.character)),
            &self.line,
            &self.encoding.name(),
        ))
    }
}

impl std::error::Error for Unrepresentable {}

/// Decodes file bytes. With `explicit`, uses that encoding (the user's
/// "reopen with encoding"), and treats a leading BOM as one only if it is
/// that encoding's own; without it, detects the encoding.
///
/// Never fails: invalid bytes become U+FFFD and set
/// [`Decoded::read_only`].
#[must_use]
pub fn decode(bytes: Vec<u8>, explicit: Option<TextEncoding>) -> Decoded {
    if let Some(encoding) = explicit {
        let bom = !encoding.bom().is_empty() && bytes.starts_with(encoding.bom());
        return decode_as(bytes, encoding, bom);
    }
    if let Some(encoding) = bom_encoding(&bytes) {
        return decode_as(bytes, encoding, true);
    }
    // Valid UTF-8 is taken as is, without a copy (a large file opens fast).
    match String::from_utf8(bytes) {
        Ok(text) => Decoded {
            text,
            format: FileFormat::default(),
            read_only: None,
        },
        Err(error) => {
            let bytes = error.into_bytes();
            let encoding = guess(&bytes);
            decode_as(bytes, encoding, false)
        }
    }
}

/// Encodes `text` in `format`, the BOM included if the format has one.
///
/// # Errors
///
/// Fails with the first character the encoding cannot represent; nothing is
/// written then, so the caller can abort before touching the file.
pub fn encode(text: &str, format: FileFormat) -> Result<Vec<u8>, Unrepresentable> {
    let mut out = Vec::new();
    if format.bom {
        out.extend_from_slice(format.encoding.bom());
    }
    match format.encoding {
        TextEncoding::Utf8 => out.extend_from_slice(text.as_bytes()),
        TextEncoding::Utf16Le => {
            out.reserve(text.len() * 2);
            out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        }
        TextEncoding::Utf16Be => {
            out.reserve(text.len() * 2);
            out.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        }
        encoding => encode_legacy(text, encoding, &mut out)?,
    }
    Ok(out)
}

fn bom_encoding(bytes: &[u8]) -> Option<TextEncoding> {
    [
        TextEncoding::Utf8,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
    ]
    .into_iter()
    .find(|encoding| bytes.starts_with(encoding.bom()))
}

/// The chardetng guess, mapped to a supported encoding. chardetng names
/// simplified Chinese GBK, which GB18030 decodes the same. A guess outside
/// the supported set falls back to Windows-1252, which maps every byte, so
/// the file still opens and saves unchanged; the user can reopen it with
/// another encoding.
fn guess(bytes: &[u8]) -> TextEncoding {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let guess = detector.guess(None, Utf8Detection::Deny);
    if guess == encoding_rs::SHIFT_JIS {
        TextEncoding::ShiftJis
    } else if guess == encoding_rs::GBK || guess == encoding_rs::GB18030 {
        TextEncoding::Gb18030
    } else if guess == encoding_rs::EUC_KR {
        TextEncoding::EucKr
    } else {
        TextEncoding::Windows1252
    }
}

fn decode_as(mut bytes: Vec<u8>, encoding: TextEncoding, bom: bool) -> Decoded {
    let format = FileFormat { encoding, bom };
    let bom_len = if bom { encoding.bom().len() } else { 0 };
    if encoding == TextEncoding::Utf8 {
        bytes.drain(..bom_len);
        return match String::from_utf8(bytes) {
            Ok(text) => Decoded {
                text,
                format,
                read_only: None,
            },
            Err(error) => {
                let offset = bom_len + error.utf8_error().valid_up_to();
                Decoded {
                    text: String::from_utf8_lossy(error.as_bytes()).into_owned(),
                    format,
                    read_only: Some(ReadOnlyReason::InvalidBytes { offset }),
                }
            }
        };
    }
    let body = &bytes[bom_len..];
    let (text, invalid) = decode_body(encoding.codec(), body);
    if let Some(offset) = invalid {
        return Decoded {
            text,
            format,
            read_only: Some(ReadOnlyReason::InvalidBytes {
                offset: bom_len + offset,
            }),
        };
    }
    // UTF-16 has one byte sequence per character; the legacy encodings can
    // have two, and the encoder writes only one of them back.
    let read_only = if encoding.is_utf16() {
        None
    } else {
        let mut encoded = Vec::new();
        // Equal bytes also mean the text reads back the same, so the
        // encoder alone is enough here.
        let same = map_legacy(&text, encoding, &mut encoded).is_ok() && encoded == body;
        (!same).then(|| ReadOnlyReason::WouldChange {
            offset: bom_len + first_difference(&encoded, body),
        })
    };
    Decoded {
        text,
        format,
        read_only,
    }
}

/// Decodes without a BOM; invalid sequences become U+FFFD. Returns the text
/// and the offset of the first invalid sequence, if any.
fn decode_body(codec: &'static Encoding, body: &[u8]) -> (String, Option<usize>) {
    let mut decoder = codec.new_decoder_without_bom_handling();
    let capacity = decoder
        .max_utf8_buffer_length_without_replacement(body.len())
        .unwrap_or(body.len());
    let mut text = String::with_capacity(capacity);
    let mut read = 0;
    let mut invalid = None;
    loop {
        let (result, consumed) =
            decoder.decode_to_string_without_replacement(&body[read..], &mut text, true);
        read += consumed;
        match result {
            DecoderResult::InputEmpty => return (text, invalid),
            DecoderResult::OutputFull => {
                let more = decoder
                    .max_utf8_buffer_length_without_replacement(body.len() - read)
                    .unwrap_or(body.len() - read)
                    .max(4);
                text.reserve(more);
            }
            DecoderResult::Malformed(bad, after) => {
                // `bad` bytes were malformed, and `after` more were read
                // past them.
                invalid.get_or_insert(read - usize::from(after) - usize::from(bad));
                text.push('\u{FFFD}');
            }
        }
    }
}

fn encode_legacy(
    text: &str,
    encoding: TextEncoding,
    out: &mut Vec<u8>,
) -> Result<(), Unrepresentable> {
    let start = out.len();
    let unmappable = map_legacy(text, encoding, out).err();
    let mapped = unmappable.map_or(text, |(offset, _)| &text[..offset]);
    // The WHATWG encoders map some characters to bytes that decode to
    // another one (Shift_JIS writes ¥ as 0x5C, which reads back as \).
    // Such a character cannot be saved either: it would change silently.
    // The part before an unmappable character is checked too, so the
    // first problem in the text is the one reported.
    let (decoded, _) = decode_body(encoding.codec(), &out[start..]);
    let changed = (decoded != mapped).then(|| {
        mapped
            .char_indices()
            .zip(decoded.chars())
            .find(|&((_, original), read_back)| original != read_back)
            .map_or_else(
                || {
                    mapped
                        .char_indices()
                        .nth(decoded.chars().count())
                        .unwrap_or((0, '\u{FFFD}'))
                },
                |(found, _)| found,
            )
    });
    match changed.or(unmappable) {
        None => Ok(()),
        Some((offset, character)) => Err(Unrepresentable {
            character,
            line: line_of(text, offset),
            encoding,
        }),
    }
}

/// Encodes with the `encoding_rs` encoder. On the first character it has no
/// bytes for, stops and returns that character with its byte offset; `out`
/// then holds the bytes of the text before it.
fn map_legacy(text: &str, encoding: TextEncoding, out: &mut Vec<u8>) -> Result<(), (usize, char)> {
    let mut encoder = encoding.codec().new_encoder();
    let mut read = 0;
    loop {
        let rest = &text[read..];
        let room = encoder
            .max_buffer_length_from_utf8_without_replacement(rest.len())
            .unwrap_or(rest.len() * 4)
            .max(4);
        out.reserve(room);
        let (result, consumed) =
            encoder.encode_from_utf8_to_vec_without_replacement(rest, out, true);
        read += consumed;
        match result {
            EncoderResult::InputEmpty => return Ok(()),
            EncoderResult::OutputFull => {}
            // The count includes the unmappable character.
            EncoderResult::Unmappable(character) => {
                return Err((read - character.len_utf8(), character));
            }
        }
    }
}

/// The line of byte `offset`, counted from 1. LF, CRLF and CR end a line.
fn line_of(text: &str, offset: usize) -> usize {
    let bytes = &text.as_bytes()[..offset];
    let breaks = bytes
        .iter()
        .enumerate()
        .filter(|&(index, &byte)| {
            byte == b'\n' || (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'))
        })
        .count();
    breaks + 1
}

fn first_difference(left: &[u8], right: &[u8]) -> usize {
    left.iter()
        .zip(right)
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| left.len().min(right.len()))
}

//! Encodings, byte order marks and line endings (spec R-008, AC-008, plan
//! increment 8a). The fixtures come from Python's codecs
//! (`tests/fixtures/generate.py`), not from the encoder under test.

use std::path::{Path, PathBuf};

use pleat_files::{FileFormat, ReadOnlyReason, TextEncoding, decode, encode};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The encoding and BOM a fixture name stands for.
fn expected_format(name: &str) -> FileFormat {
    let (encoding, bom) = if name.starts_with("utf-8-bom-") {
        (TextEncoding::Utf8, true)
    } else if name.starts_with("utf-8-") {
        (TextEncoding::Utf8, false)
    } else if name.starts_with("utf-16le-bom-") {
        (TextEncoding::Utf16Le, true)
    } else if name.starts_with("utf-16be-bom-") {
        (TextEncoding::Utf16Be, true)
    } else if name.starts_with("windows-1252-") {
        (TextEncoding::Windows1252, false)
    } else if name.starts_with("shift_jis-") {
        (TextEncoding::ShiftJis, false)
    } else if name.starts_with("gb18030-") {
        (TextEncoding::Gb18030, false)
    } else if name.starts_with("euc-kr-") {
        (TextEncoding::EucKr, false)
    } else {
        panic!("no format for fixture {name}");
    };
    FileFormat { encoding, bom }
}

fn round_trip_fixtures() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap_or_else(|error| panic!("{error}"))
        .map(|entry| entry.unwrap_or_else(|error| panic!("{error}")).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "txt")
                && !name.starts_with("invalid-")
        })
        .collect();
    names.sort();
    names
}

#[test]
fn every_fixture_is_detected_and_round_trips_byte_for_byte() {
    let names = round_trip_fixtures();
    assert_eq!(names.len(), 32, "8 encodings × 4 line-ending styles");
    for name in names {
        let bytes = read(&name);
        let decoded = decode(bytes.clone(), None);
        assert_eq!(
            decoded.format,
            expected_format(&name),
            "{name}: detected format"
        );
        assert_eq!(decoded.read_only, None, "{name}: read-only");
        assert!(
            !decoded.text.starts_with('\u{FEFF}'),
            "{name}: the BOM is a flag, not text"
        );
        let encoded =
            encode(&decoded.text, decoded.format).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            encoded == bytes,
            "{name}: the saved bytes differ from the opened ones"
        );
    }
}

#[test]
fn line_endings_are_kept_as_they_are() {
    for (style, check) in [("lf", "\n"), ("crlf", "\r\n"), ("cr", "\r")] {
        let text = decode(read(&format!("shift_jis-{style}.txt")), None).text;
        let breaks = text.matches(check).count();
        assert_eq!(breaks, 6, "{style}: six line breaks of that kind");
        if style == "cr" {
            assert!(!text.contains('\n'), "cr: no LF appears");
        }
    }
    // The mixed fixtures end their lines with LF, CRLF and CR in turn.
    let mixed = decode(read("utf-16be-bom-mixed.txt"), None).text;
    let mut endings = Vec::new();
    let bytes = mixed.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match (bytes[index], bytes.get(index + 1)) {
            (b'\r', Some(b'\n')) => {
                endings.push("crlf");
                index += 1;
            }
            (b'\r', _) => endings.push("cr"),
            (b'\n', _) => endings.push("lf"),
            _ => {}
        }
        index += 1;
    }
    assert_eq!(endings, ["lf", "crlf", "cr"]);
}

#[test]
fn an_explicit_encoding_overrides_detection() {
    let bytes = read("utf-8-lf.txt");
    let decoded = decode(bytes.clone(), Some(TextEncoding::Windows1252));
    assert_eq!(
        decoded.format,
        FileFormat {
            encoding: TextEncoding::Windows1252,
            bom: false
        }
    );
    assert_ne!(
        decoded.text,
        decode(bytes.clone(), None).text,
        "decoded as Windows-1252"
    );
    let encoded = encode(&decoded.text, decoded.format).unwrap_or_else(|error| panic!("{error}"));
    assert!(
        encoded == bytes,
        "Windows-1252 maps every byte, so it still round-trips"
    );
}

#[test]
fn an_explicit_encoding_keeps_its_own_bom() {
    let decoded = decode(read("utf-16le-bom-lf.txt"), Some(TextEncoding::Utf16Le));
    assert_eq!(
        decoded.format,
        FileFormat {
            encoding: TextEncoding::Utf16Le,
            bom: true
        }
    );
    assert!(decoded.text.starts_with("UTF-8: "));
}

#[test]
fn invalid_bytes_open_read_only_at_their_offset() {
    let decoded = decode(read("invalid-utf-16le.txt"), None);
    assert_eq!(
        decoded.format,
        FileFormat {
            encoding: TextEncoding::Utf16Le,
            bom: true
        }
    );
    // BOM (2 bytes) and "ok " (6 bytes): the lone surrogate starts at byte 8.
    assert_eq!(
        decoded.read_only,
        Some(ReadOnlyReason::InvalidBytes { offset: 8 })
    );

    let decoded = decode(read("invalid-shift_jis.txt"), Some(TextEncoding::ShiftJis));
    // "日本語" is 6 bytes; the bad pair 0x82 0x0A starts at byte 6.
    assert_eq!(
        decoded.read_only,
        Some(ReadOnlyReason::InvalidBytes { offset: 6 })
    );
    assert!(
        decoded.text.starts_with("日本語"),
        "the valid text before shows"
    );
}

#[test]
fn an_invalid_sequence_found_late_is_reported_where_it_starts() {
    // GB18030 reads 0x81 0x30 0x81 before it sees that 0x20 cannot end the
    // four-byte sequence: the decoder reports the bad byte at offset 2 plus
    // two bytes read past it.
    let decoded = decode(
        b"ab\x81\x30\x81\x20cd".to_vec(),
        Some(TextEncoding::Gb18030),
    );
    assert_eq!(
        decoded.read_only,
        Some(ReadOnlyReason::InvalidBytes { offset: 2 })
    );
}

#[test]
fn bytes_that_would_save_differently_open_read_only() {
    // 0x87 0x90 (NEC row 13) and 0x81 0xE0 both decode to U+2252; the
    // encoder writes 0x81 0xE0, so saving would change the file.
    let decoded = decode(b"\x87\x90\n".to_vec(), Some(TextEncoding::ShiftJis));
    assert_eq!(decoded.text, "\u{2252}\n");
    assert_eq!(
        decoded.read_only,
        Some(ReadOnlyReason::WouldChange { offset: 0 })
    );
}

#[test]
fn a_guess_outside_the_supported_set_falls_back_to_windows_1252() {
    let text = "Привет, мир. Это текст для проверки определения кодировки.\n".repeat(4);
    let (bytes, _, unmappable) = encoding_rs::WINDOWS_1251.encode(&text);
    assert!(!unmappable);
    let decoded = decode(bytes.to_vec(), None);
    assert_eq!(
        decoded.format,
        FileFormat {
            encoding: TextEncoding::Windows1252,
            bom: false
        }
    );
    assert_eq!(decoded.read_only, None);
    let encoded = encode(&decoded.text, decoded.format).unwrap_or_else(|error| panic!("{error}"));
    assert!(
        encoded == bytes.as_ref(),
        "the bytes survive a save unchanged"
    );
}

#[test]
fn an_unrepresentable_character_is_named_with_its_line() {
    let format = FileFormat {
        encoding: TextEncoding::Windows1252,
        bom: false,
    };
    // Lines end with CR, CRLF and LF: the character is on line 4.
    let error = encode("one\rtwo\r\nthree\nfour 日 five\n", format)
        .err()
        .unwrap_or_else(|| panic!("encoding should fail"));
    assert_eq!(
        (error.character, error.line, error.encoding()),
        ('日', 4, TextEncoding::Windows1252)
    );
    assert_eq!(
        error.to_string(),
        "'日' (U+65E5) on line 4 cannot be saved as Windows-1252"
    );

    let format = FileFormat {
        encoding: TextEncoding::ShiftJis,
        bom: false,
    };
    let error = encode("한", format)
        .err()
        .unwrap_or_else(|| panic!("encoding should fail"));
    assert_eq!((error.character, error.line), ('한', 1));
}

#[test]
fn a_character_that_would_read_back_differently_is_unrepresentable() {
    // The WHATWG encoders write these as bytes that decode to another
    // character: ¥ and ‾ as ASCII \ and ~ in Shift_JIS, − as U+FF0D.
    let format = FileFormat {
        encoding: TextEncoding::ShiftJis,
        bom: false,
    };
    // The last case has an unmappable emoji after ¥: the first problem is
    // still the one reported.
    for (text, character, line) in [
        ("a\n¥", '¥', 2),
        ("‾", '‾', 1),
        ("x\r\ny\r−", '−', 3),
        ("¥\n🙂", '¥', 1),
    ] {
        let error = encode(text, format)
            .err()
            .unwrap_or_else(|| panic!("{character} should not save as Shift_JIS"));
        assert_eq!((error.character, error.line), (character, line), "{text:?}");
    }
}

#[test]
fn utf_8_and_utf_16_represent_every_character() {
    let text = "a\u{0}\u{FFFF}\u{10FFFF}👩‍💻\r\n";
    for encoding in [
        TextEncoding::Utf8,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
        TextEncoding::Gb18030,
    ] {
        for bom in [false, true] {
            if bom && encoding == TextEncoding::Gb18030 {
                continue;
            }
            let format = FileFormat { encoding, bom };
            let bytes =
                encode(text, format).unwrap_or_else(|error| panic!("{encoding:?}: {error}"));
            let decoded = decode(bytes, Some(encoding));
            assert_eq!(decoded.text, text, "{encoding:?}, bom {bom}");
            assert_eq!(decoded.format, format, "{encoding:?}, bom {bom}");
        }
    }
}

#[test]
fn a_utf_8_bom_is_written_back_only_when_the_file_had_one() {
    let plain = encode(
        "x",
        FileFormat {
            encoding: TextEncoding::Utf8,
            bom: false,
        },
    );
    let marked = encode(
        "x",
        FileFormat {
            encoding: TextEncoding::Utf8,
            bom: true,
        },
    );
    assert_eq!(plain.ok(), Some(b"x".to_vec()));
    assert_eq!(marked.ok(), Some(b"\xEF\xBB\xBFx".to_vec()));
}

#[test]
fn every_encoding_has_a_name() {
    let names: Vec<&str> = TextEncoding::ALL
        .iter()
        .map(|encoding| encoding.name())
        .collect();
    assert_eq!(
        names,
        [
            "UTF-8",
            "UTF-16LE",
            "UTF-16BE",
            "Windows-1252",
            "Shift_JIS",
            "GB18030",
            "EUC-KR"
        ]
    );
}

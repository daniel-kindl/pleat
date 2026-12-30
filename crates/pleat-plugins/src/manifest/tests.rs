use pleat_fixtures::Damage;
use semver::{Version, VersionReq};

use super::{Command, Dependency, Manifest, Service, Status};
use crate::manifest_section::{blob, with_section};

/// The golden manifest of the ABI document.
const GOLDEN: &str = include_str!("../../../../docs/abi/golden/manifest.json");
/// An empty core module.
const MODULE: &[u8] = b"\0asm\x01\0\0\0";

/// The status for an empty module whose manifest section holds `content`.
fn section_status(content: &[u8]) -> Option<Status> {
    file_status(&with_section(MODULE.to_vec(), content))
}

fn file_status(file: &[u8]) -> Option<Status> {
    Manifest::from_file(file)
        .err()
        .map(|refusal| refusal.status())
}

fn read(json: &str) -> Result<Manifest, super::Refusal> {
    Manifest::from_file(&with_section(MODULE.to_vec(), &blob(json)))
}

/// The golden manifest with one text replaced.
fn changed(from: &str, to: &str) -> String {
    assert_eq!(GOLDEN.matches(from).count(), 1, "{from}");
    GOLDEN.replace(from, to)
}

/// The golden blob with the bytes at `at` replaced.
fn patched(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut blob = blob(GOLDEN);
    blob[at..at + bytes.len()].copy_from_slice(bytes);
    blob
}

#[test]
fn the_golden_blob_reads_back_with_every_field() {
    // The checked-in bytes, not this crate's own writer.
    let hex = include_str!("../../../../docs/abi/golden/manifest-blob.hex");
    let golden: Vec<u8> = hex
        .lines()
        .flat_map(|line| line.split('#').next().unwrap_or("").split_whitespace())
        .map(|byte| u8::from_str_radix(byte, 16).unwrap_or_else(|error| panic!("{error}")))
        .collect();
    assert_eq!(golden, blob(GOLDEN));
    let manifest = Manifest::from_file(&with_section(MODULE.to_vec(), &golden));
    assert_eq!(
        manifest,
        Ok(Manifest {
            id: "example.upper".to_owned(),
            name: "Upper case".to_owned(),
            version: Version::new(0, 1, 0),
            kind: crate::Kind::Wasm,
            capabilities: ["document.read", "document.edit", "commands.register"]
                .map(str::to_owned)
                .to_vec(),
            activation: vec!["on_command:example.upper.run".to_owned()],
            dependencies: Vec::new(),
            commands: vec![Command {
                id: "example.upper.run".to_owned(),
                title: "Upper case selection".to_owned(),
                shortcut: None,
            }],
            services: Vec::new(),
        })
    );
}

#[test]
fn dependencies_and_services_are_read() {
    let json = changed(
        r#""contributes": {"#,
        r#""dependencies": [
             {"id": "example.words", "version": "^1.2", "optional": false},
             {"id": "example.extra", "version": ">=1, <3", "optional": true}],
           "contributes": {
             "services": [{"id": "example.upper.case", "version": "1.0.0-rc.1"}],"#,
    );
    let manifest = read(&json).unwrap_or_else(|error| panic!("{error}"));
    let requirement =
        |text| VersionReq::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
    assert_eq!(
        manifest.dependencies,
        [
            Dependency {
                id: "example.words".to_owned(),
                version: requirement("^1.2"),
                optional: false,
            },
            Dependency {
                id: "example.extra".to_owned(),
                version: requirement(">=1, <3"),
                optional: true,
            },
        ]
    );
    assert_eq!(
        manifest.services,
        [Service {
            id: "example.upper.case".to_owned(),
            version: Version::parse("1.0.0-rc.1").unwrap_or_else(|error| panic!("{error}")),
        }]
    );
}

#[test]
fn the_file_must_be_a_core_module_with_one_manifest() {
    assert_eq!(file_status(b""), Some(Status::Incompatible));
    assert_eq!(
        file_status(b"\x7fELF\x02\x01\x01\0"),
        Some(Status::Incompatible)
    );
    // A component: the same magic, another layer.
    assert_eq!(
        file_status(b"\0asm\x0d\0\x01\0"),
        Some(Status::Incompatible)
    );
    assert_eq!(file_status(MODULE), Some(Status::InvalidArgument));
    let once = with_section(MODULE.to_vec(), &blob(GOLDEN));
    assert_eq!(file_status(&once), None);
    let twice = with_section(once, &blob(GOLDEN));
    assert_eq!(file_status(&twice), Some(Status::InvalidArgument));
}

#[test]
fn other_sections_are_skipped() {
    // A custom section with another name, and an empty type section.
    let mut file = MODULE.to_vec();
    file.extend_from_slice(b"\0\x05\x04name\x01\x01\0");
    assert_eq!(file_status(&with_section(file, &blob(GOLDEN))), None);
}

#[test]
fn a_bad_section_length_is_refused() {
    for tail in [
        &b"\0"[..],
        // Past the end of the file.
        b"\0\x05\x04abc",
        // A name longer than its section.
        b"\0\x02\x05a",
        // Lengths that never end or need more than 32 bits.
        b"\0\x80\x80\x80\x80\x80\x01",
        b"\0\xff\xff\xff\xff\x1f",
        b"\0\xff\xff\xff\xff\x0f",
    ] {
        let file = [MODULE, tail].concat();
        assert_eq!(file_status(&file), Some(Status::BadLength), "{tail:?}");
    }
}

#[test]
fn a_malformed_blob_fails_with_its_status() {
    let size = blob(GOLDEN).len();
    let word = |value: usize| u32::try_from(value).unwrap_or(0).to_le_bytes();
    for (blob, status) in [
        (Vec::new(), Status::BadSize),
        (blob(GOLDEN)[..15].to_vec(), Status::BadSize),
        (patched(0, b"PLMX"), Status::BadMagic),
        (patched(4, &[2]), Status::BadVersion),
        (patched(6, &[1]), Status::InvalidArgument),
        (patched(12, &[1]), Status::InvalidArgument),
        (patched(8, &word(23)), Status::BadSize),
        (patched(8, &word(size + 1)), Status::BadSize),
        (patched(8, &[0xff; 4]), Status::BadSize),
        // The JSON's span: inside the fixed part, past the end, overflowing,
        // and empty at an offset.
        (patched(16, &word(23)), Status::BadLength),
        (patched(16, &word(25)), Status::BadLength),
        (patched(16, &[0xff; 4]), Status::BadLength),
        (patched(20, &[0xff; 4]), Status::BadLength),
        (patched(20, &word(0)), Status::BadLength),
        (patched(16, &[0; 8]), Status::BadJson),
        (patched(30, &[0xff]), Status::InvalidUtf8),
    ] {
        assert_eq!(section_status(&blob), Some(status), "{:?}", blob.get(..24));
    }
}

#[test]
fn only_zero_bytes_may_follow_the_blob() {
    let mut padded = blob(GOLDEN);
    padded.extend([0; 40]);
    assert_eq!(section_status(&padded), None);
    padded.push(1);
    assert_eq!(section_status(&padded), Some(Status::InvalidArgument));
}

#[test]
fn a_blob_may_take_64_kib() {
    let filled = |size: usize| format!("{GOLDEN}{}", " ".repeat(size - 24 - GOLDEN.len()));
    assert_eq!(section_status(&blob(&filled(65_536))), None);
    assert_eq!(
        section_status(&blob(&filled(65_537))),
        Some(Status::LimitExceeded)
    );
}

#[test]
fn another_version_or_kind_is_refused_and_named() {
    for (json, message) in [
        (
            changed(r#""abi": 1"#, r#""abi": 2"#),
            "it needs plugin ABI 2, but this Pleat has 1",
        ),
        // An integer too, though serde_json reads it as a float.
        (
            changed(r#""abi": 1"#, r#""abi": -0"#),
            "it needs plugin ABI 0, but this Pleat has 1",
        ),
        (
            changed(r#""api": "0.4""#, r#""api": "0.1""#),
            "it needs plugin API 0.1, but this Pleat has 0.4",
        ),
        (
            changed(r#""api": "0.4""#, r#""api": "1.1""#),
            "it needs plugin API 1.1, but this Pleat has 0.4",
        ),
        // Keys that only the other version has do not hide the reason.
        (
            changed(r#""api": "0.4""#, r#""later": 1, "api": "0.1""#),
            "it needs plugin API 0.1, but this Pleat has 0.4",
        ),
        (
            changed(r#""kind": "wasm""#, r#""kind": "native""#),
            "the manifest is for a native plugin, but the file is WASM",
        ),
    ] {
        let refusal = read(&json).err();
        let refusal = refusal.map(|refusal| (refusal.status(), refusal.to_string()));
        assert_eq!(refusal, Some((Status::Incompatible, message.to_owned())));
    }
}

#[test]
fn a_manifest_that_breaks_a_rule_is_refused() {
    let id = r#""id": "example.upper","#;
    let run = r#"{ "id": "example.upper.run", "title""#;
    let dependencies = |entry: &str| {
        changed(
            r#""contributes": {"#,
            &format!(r#""dependencies": [{entry}], "contributes": {{"#),
        )
    };
    for json in [
        "{}".to_owned(),
        changed(id, ""),
        changed(id, r#""id": 1,"#),
        changed(id, r#""id": "example..upper","#),
        changed(id, r#""id": "Example","#),
        changed(id, r#""id": "","#),
        changed(id, r#""id": "example.upper", "id": "example.upper","#),
        changed(id, r#""id": "example.upper", "autor": "x","#),
        // The commands are not this plugin's.
        changed(id, r#""id": "example.up","#),
        changed(r#""version": "0.1.0""#, r#""version": "0.1""#),
        changed(r#""api": "0.4""#, r#""api": 0.1"#),
        changed(r#""api": "0.4""#, r#""api": "0.01""#),
        changed(r#""api": "0.4""#, r#""api": "0.1.0""#),
        changed(r#""api": "0.4""#, r#""api": "0.""#),
        changed(r#""abi": 1"#, r#""abi": 1.0"#),
        changed(r#""abi": 1"#, r#""abi": -0.0"#),
        changed(r#""abi": 1"#, r#""abi": -0e0"#),
        changed(r#""abi": 1"#, r#""abi": "1""#),
        changed(r#""kind": "wasm""#, r#""kind": "wat""#),
        changed(r#""document.edit""#, r#""document.write""#),
        changed(r#""document.edit""#, r#""document.read""#),
        changed(r#""document.edit""#, "1"),
        changed("on_command:example.upper.run", "on_command:"),
        changed("on_command:example.upper.run", "on_extension:"),
        changed("on_command:example.upper.run", "on_start:x"),
        changed("on_command:example.upper.run", "eager"),
        changed(run, r#"{ "id": "example.upper", "title""#),
        changed(run, r#"{ "key": 1, "id": "example.upper.run", "title""#),
        changed(r#""contributes": {"#, r#""contributes": { "themes": [],"#),
        dependencies("1"),
        dependencies(r#"{"id": "a", "version": "1"}"#),
        dependencies(r#"{"id": "a", "version": "1", "optional": 0}"#),
        dependencies(r#"{"id": "a", "version": "one", "optional": true}"#),
        dependencies(r#"{"id": "A", "version": "1", "optional": true}"#),
    ] {
        let status = read(&json).err().map(|refusal| refusal.status());
        assert_eq!(status, Some(Status::BadJson), "{json}");
    }
}

#[test]
fn names_end_at_128_bytes() {
    let named = |length: usize| {
        changed(
            r#""name": "Upper case""#,
            &format!(r#""name": "{}""#, "n".repeat(length)),
        )
    };
    assert_eq!(read(&named(128)).err(), None);
    let status = read(&named(129)).err().map(|refusal| refusal.status());
    assert_eq!(status, Some(Status::LimitExceeded));
}

#[test]
fn a_refusal_that_quotes_the_file_stays_short() {
    // Two bytes a character, at an odd offset: the limit is inside one.
    let json = changed(
        r#""abi": 1"#,
        &format!(r#""abi": 1, "{}": 1"#, "é".repeat(20_000)),
    );
    let message = read(&json).err().map(|refusal| refusal.to_string());
    let message = message.unwrap_or_default();
    assert!(
        (4_093..=4_096).contains(&message.len()),
        "{}",
        message.len()
    );
    assert!(message.starts_with("the manifest has an unknown key \"éé"));
}

/// Damaged files are refused or read, and never panic: a release build ends
/// on a panic, with the user's edits.
#[test]
fn damaged_files_do_not_panic() {
    let file = with_section(MODULE.to_vec(), &blob(GOLDEN));
    for length in 0..file.len() {
        assert!(Manifest::from_file(&file[..length]).is_err(), "{length}");
    }
    for at in 0..file.len() {
        for value in 0..=u8::MAX {
            let mut damaged = file.clone();
            damaged[at] = value;
            // Its result does not matter here, only that there is one.
            drop(Manifest::from_file(&damaged));
        }
    }
}

#[test]
fn what_a_command_counts_is_the_bytes_of_its_texts() {
    let command = super::Command {
        id: "i".repeat(5),
        title: "t".repeat(7),
        shortcut: Some("s".repeat(11)),
    };
    assert_eq!(command.size(), 5 + 7 + 11);
}

#[test]
fn what_a_file_type_counts_is_its_texts_and_its_lists() {
    let file_type = super::FileType {
        id: "i".repeat(5),
        title: "t".repeat(7),
        language: "l".repeat(11),
        extensions: vec!["e".repeat(13)],
        names: vec!["n".repeat(17)],
    };
    let lists = 2 * size_of::<String>() + 13 + 17;
    assert_eq!(file_type.size(), 5 + 7 + 11 + lists);
}

#[test]
fn what_a_renderer_counts_is_its_texts_and_its_lists() {
    let renderer = super::Renderer {
        id: "i".repeat(5),
        title: "t".repeat(7),
        languages: vec!["l".repeat(11)],
        modes: Vec::new(),
        styles: vec!["s".repeat(13)],
        parts: false,
    };
    let lists = 2 * size_of::<String>() + 11 + 13;
    assert_eq!(renderer.size(), 5 + 7 + lists);
}

#[test]
fn a_name_in_capitals_is_no_identifier() {
    assert!(super::is_identifier("example.upper"));
    assert!(!super::is_identifier("Example.upper"));
}

#[test]
fn a_section_as_long_as_a_header_is_read_as_one() {
    let file = with_section(b"\0asm\x01\0\0\0".to_vec(), &[0; 16]);
    assert_eq!(file_status(&file), Some(Status::BadMagic));
}

/// AC-044: a manifest with several damages is refused or keeps the rules.
#[test]
fn a_manifest_with_seeded_damage_is_refused_or_keeps_the_rules() {
    let source = changed(
        r#""contributes": {"#,
        r#""dependencies": [{"id": "example.lines", "version": "1", "optional": true}],
        "contributes": {"#,
    );
    let parts = [
        "{", "}", "[", "]", "\"", ":", ",", "\\", "\\u0000", "null", "1", ".", " ", "A", "\0",
        "\u{e9}",
    ];
    let file = with_section(MODULE.to_vec(), &blob(&source));
    let mut taken = 0;
    for seed in 0..20_000 {
        let mut damage = Damage::new(seed, &parts);
        // The JSON in a whole file, or any bytes of the file.
        let read = if seed % 2 == 0 {
            read(&damage.text(&source))
        } else {
            Manifest::from_file(&damage.bytes(&file))
        };
        let Ok(manifest) = read else {
            continue;
        };
        taken += 1;
        assert!(super::is_identifier(&manifest.id), "seed {seed}");
        for dependency in &manifest.dependencies {
            assert!(super::is_identifier(&dependency.id), "seed {seed}");
        }
        for command in manifest.commands {
            let id = super::own_identifier(&manifest.id, command.id);
            assert!(id.is_ok(), "seed {seed}");
        }
    }
    assert!(taken > 100, "{taken} taken");
}

#[test]
fn a_section_length_over_32_bits_is_refused() {
    let file = with_section(MODULE.to_vec(), &blob(GOLDEN));
    // The lowest 32 bits of the length are 0, so the section would be empty.
    let longer = [
        MODULE,
        &[1, 0x80, 0x80, 0x80, 0x80, 0x10],
        &file[MODULE.len()..],
    ]
    .concat();
    assert_eq!(file_status(&file), None);
    assert_eq!(file_status(&longer), Some(Status::BadLength));
}

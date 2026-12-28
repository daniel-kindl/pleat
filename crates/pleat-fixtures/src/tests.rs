use super::*;

const SMALL: FixtureSpec = FixtureSpec {
    name: "small.txt",
    lines: 50,
    line_bytes: 40,
};

fn generate(spec: &FixtureSpec, seed: u64) -> (Vec<u8>, [u8; 32]) {
    let mut bytes = Vec::new();
    let hash =
        write_fixture(spec, seed, &mut bytes).unwrap_or_else(|error| panic!("generate: {error}"));
    (bytes, hash)
}

fn hex(hash: &[u8; 32]) -> String {
    to_hex(hash)
}

#[test]
fn same_seed_gives_identical_bytes() {
    let (first, first_hash) = generate(&SMALL, 7);
    let (second, second_hash) = generate(&SMALL, 7);
    assert_eq!(first, second);
    assert_eq!(first_hash, second_hash);
}

#[test]
fn different_seeds_give_different_bytes() {
    assert_ne!(generate(&SMALL, 7).0, generate(&SMALL, 8).0);
}

#[test]
fn line_count_and_length_match_the_spec() {
    let (bytes, _) = generate(&SMALL, 7);
    assert_eq!(bytes.len() as u64, SMALL.total_bytes());
    let lines: Vec<&[u8]> = bytes.split_inclusive(|&byte| byte == b'\n').collect();
    assert_eq!(lines.len() as u64, SMALL.lines);
    for line in lines {
        assert_eq!(line.len() as u64, SMALL.line_bytes);
        assert_eq!(line.last(), Some(&b'\n'));
    }
}

#[test]
fn output_is_utf8_with_lf_only() {
    let (bytes, _) = generate(&SMALL, 7);
    let text = std::str::from_utf8(&bytes).unwrap_or_else(|error| panic!("not UTF-8: {error}"));
    assert!(!text.contains('\r'));
    assert!(!text.starts_with('\u{feff}'));
}

#[test]
fn returned_hash_is_the_sha256_of_the_bytes() {
    use sha2::{Digest, Sha256};
    let (bytes, hash) = generate(&SMALL, 7);
    assert_eq!(hash, <[u8; 32]>::from(Sha256::digest(&bytes)));
}

#[test]
fn small_fixture_hash_is_pinned() {
    // A change here changes fixtures-v1 for every seed: bump VERSION instead.
    let (_, hash) = generate(&SMALL, 7);
    assert_eq!(
        hex(&hash),
        "258028c477d423788b6663c4bf4ed39e4c5c82b1a57291d07258451e76e0d315"
    );
}

#[test]
fn rejects_lines_shorter_than_two_bytes() {
    let spec = FixtureSpec {
        name: "bad.txt",
        lines: 1,
        line_bytes: 1,
    };
    let error = write_fixture(&spec, 1, &mut Vec::new()).err();
    assert_eq!(
        error.map(|error| error.kind()),
        Some(io::ErrorKind::InvalidInput)
    );
}

#[test]
fn protocol_fixtures_match_the_benchmark_protocol() {
    let sizes: Vec<(u64, u64)> = PROTOCOL_FIXTURES
        .iter()
        .map(|spec| (spec.lines, spec.line_bytes))
        .collect();
    // 100,000,000-byte file with 100-byte lines; 10,000-line and 100,000-line files.
    assert!(sizes.contains(&(1_000_000, 100)));
    assert_eq!(PROTOCOL_FIXTURES[0].total_bytes(), 100_000_000);
    assert!(PROTOCOL_FIXTURES.iter().any(|spec| spec.lines == 10_000));
    assert!(PROTOCOL_FIXTURES.iter().any(|spec| spec.lines == 100_000));
}

#[test]
fn protocol_fixtures_have_unique_versioned_names() {
    let mut names: Vec<&str> = PROTOCOL_FIXTURES.iter().map(|spec| spec.name).collect();
    assert!(names.iter().all(|name| name.starts_with(VERSION)));
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), PROTOCOL_FIXTURES.len());
}

#[test]
fn protocol_fixture_hashes_are_pinned() {
    // Generated with the default seed. Each hash was checked with `sha256sum`.
    for (name, expected) in [
        (
            "fixtures-v1-100mb.txt",
            "680d1bdd8c6d753bff20df09163ce6b6d3ba84f7602c4b50ba6c3623d11c930f",
        ),
        (
            "fixtures-v1-10k-lines.txt",
            "88da8b354810b750baa54ed3525a323146eda952f35d7cd250ed5a3aa65408e1",
        ),
        (
            "fixtures-v1-100k-lines.txt",
            "f107422aeca7fcecbd35f22124d6c7ceaa3fb4a5219aa97f9b8f30be2a700b23",
        ),
    ] {
        let spec = PROTOCOL_FIXTURES
            .iter()
            .find(|spec| spec.name == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        // Hash only: the 100 MB fixture does not need to stay in memory.
        let hash = write_fixture(spec, DEFAULT_SEED, &mut io::sink())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(hex(&hash), expected, "{name}");
    }
}

#[test]
fn generate_all_writes_every_fixture_and_a_manifest() {
    // Created exclusively, so the cleanup below never deletes a directory
    // that this test did not create.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "pleat-fixtures-test-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    let small = [
        SMALL,
        FixtureSpec {
            name: "other.txt",
            lines: 3,
            line_bytes: 10,
        },
    ];
    let manifest =
        generate_all(&small, &dir, 7).unwrap_or_else(|error| panic!("generate_all: {error}"));
    let text =
        std::fs::read_to_string(&manifest).unwrap_or_else(|error| panic!("manifest: {error}"));
    // sha256sum format: "<hex>  <name>\n", one line per fixture, in order.
    let mut expected = String::new();
    for spec in &small {
        let (bytes, hash) = generate(spec, 7);
        let written = std::fs::read(dir.join(spec.name)).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(written, bytes);
        expected.push_str(&hex(&hash));
        expected.push_str("  ");
        expected.push_str(spec.name);
        expected.push('\n');
    }
    assert_eq!(text, expected);
    std::fs::remove_dir_all(&dir).unwrap_or_else(|error| panic!("cleanup: {error}"));
}

#[test]
fn a_seed_gives_the_same_damage() {
    let source = "a line\nwith \u{e9} and \u{1f600}\n".repeat(4);
    let mut changed = 0;
    for seed in 0..1_000 {
        let damaged = || Damage::new(seed, &["[", "\u{308}"]).text(&source);
        assert_eq!(damaged(), damaged());
        // A change stays between characters, so none of them breaks.
        assert!(!damaged().contains(char::REPLACEMENT_CHARACTER), "{seed}");
        changed += usize::from(damaged() != source);
        let bytes = || Damage::new(seed, &["["]).bytes(source.as_bytes());
        assert_eq!(bytes(), bytes());
    }
    assert!(changed > 800, "{changed}");
    // Nothing to damage and nothing to put in.
    for seed in 0..100 {
        assert_eq!(Damage::new(seed, &[]).bytes(&[]), [0_u8; 0]);
    }
}

//! AC-044: what reads the TOML of the user, with damaged texts. A release
//! build ends on a panic, with the edits of the user.

use std::fmt::Write as _;
use std::time::Duration;

use pleat_fixtures::Damage;

use super::{KEYS, Key, PLUGIN_KEYS, Problem, Settings, read, read_theme, read_values};

const SEEDS: u64 = 20_000;
/// What means something in TOML or to Pleat.
const PARTS: [&str; 28] = [
    "[",
    "]",
    "[[",
    "]]",
    "{",
    "}",
    "=",
    ".",
    ",",
    "\"",
    "'",
    "\"\"\"",
    "'''",
    "#",
    "\n",
    "\r\n",
    "\r",
    "\\",
    "\\u0000",
    "\0",
    "\u{feff}",
    "\u{e9}",
    "-1",
    "1e999",
    "nan",
    "0x",
    "true",
    "1979-05-27T07:32:00Z",
];

/// A line for each key of `keys`, with its default or another value it takes.
fn lines<T>(keys: &[Key<T>]) -> String {
    let digest = format!("\"{}\"", "0f".repeat(32));
    let mut text = String::new();
    for key in keys {
        let other = if key.name == "digest" { &digest } else { "[]" };
        let value = key.default.unwrap_or(other);
        writeln!(text, "{} = {value}", key.name).unwrap_or_default();
    }
    text
}

/// A text with each key of the reference.
fn settings_text() -> String {
    let mut text = lines(KEYS);
    text += "[keys]\n\"ctrl+shift+u\" = \"example.upper.run\"\n\"f8\" = \"\"\n";
    for id in ["example.upper", "example.other"] {
        writeln!(text, "[plugins.\"{id}\"]").unwrap_or_default();
        text += &lines(PLUGIN_KEYS);
    }
    text
}

/// Reads damaged copies of `source` with `read`, which gives the problems that
/// it found and whether the text holds. Some copies hold and some do not.
fn check(source: &str, read: impl Fn(&[u8]) -> (Vec<Problem>, bool)) {
    assert_eq!(read(source.as_bytes()), (Vec::new(), true));
    let mut held = 0;
    for seed in 0..SEEDS {
        let mut damage = Damage::new(seed, &PARTS);
        let bytes = if seed % 4 == 0 {
            damage.bytes(source.as_bytes())
        } else {
            damage.text(source).into_bytes()
        };
        let (problems, holds) = read(&bytes);
        held += u64::from(holds);
        assert!(holds || !problems.is_empty(), "seed {seed}: no reason");
        let lines = bytes.split(|byte| *byte == b'\n').count();
        let mut last = 1;
        for Problem { line, reason } in problems {
            assert!((last..=lines).contains(&line), "seed {seed}: line {line}");
            assert!(!reason.is_empty(), "seed {seed}: no reason");
            assert!(!reason.contains('\n'), "seed {seed}: {reason:?}");
            last = line;
        }
    }
    assert!((SEEDS / 50..SEEDS).contains(&held), "{held} held");
}

#[test]
fn damaged_settings_hold_within_their_limits_or_name_a_line() {
    let source = settings_text();
    check(&source, |bytes| match read(bytes) {
        Ok(reading) => {
            let delay = reading.settings.autosave_delay;
            assert!((1..=3_600).contains(&delay.as_secs()), "{delay:?}");
            assert!(reading.settings.log_age >= Duration::from_hours(24));
            (reading.warnings, true)
        }
        Err(errors) => (errors, false),
    });
}

#[test]
fn a_damaged_theme_holds_or_names_a_line() {
    let source = "appearance = \"light\"\n[tokens]\ntext = \"#102030\"\naccent = \"#ffffff\"\n\
        \"example.upper.word\" = \"#10203040\"\n";
    check(source, |bytes| match read_theme(bytes) {
        Ok(reading) => (reading.warnings, true),
        Err(errors) => (errors, false),
    });
}

#[test]
fn damaged_settings_of_a_plugin_are_json_or_name_a_line() {
    let source = "a = 1\nb = [1.5, \"x\", [true]]\n\"c d\" = { e = -0.0, f = '''\n\\''' }\n\
        [g.h]\ni = 1979-05-27\n[[j]]\nk = 0xff\n[[j]]\n";
    let source = source.replace("i = 1979-05-27\n", "");
    check(&source, |bytes| match read_values(bytes) {
        Ok(values) => {
            for (key, value) in &values {
                let json = serde_json::from_str::<serde_json::Value>(value);
                assert!(json.is_ok(), "{key}: {value}");
            }
            (Vec::new(), true)
        }
        Err(errors) => (errors, false),
    });
}

#[test]
fn a_damaged_flag_holds_or_changes_nothing() {
    let settings_text = lines(KEYS);
    let flags: Vec<&str> = settings_text.lines().collect();
    let mut held = 0;
    for seed in 0..SEEDS {
        let mut damage = Damage::new(seed, &PARTS);
        let flag = flags[damage.below(flags.len())];
        let flag = damage.text(flag);
        let mut settings = Settings::default();
        match settings.set(&flag) {
            Ok(_) => held += 1,
            Err(reason) => {
                assert!(!reason.is_empty(), "{flag:?}");
                assert_eq!(settings, Settings::default(), "{flag:?}");
            }
        }
        let delay = settings.autosave_delay.as_secs();
        assert!((1..=3_600).contains(&delay), "{flag:?}: {delay}");
    }
    assert!((SEEDS / 50..SEEDS).contains(&held), "{held} held");
}

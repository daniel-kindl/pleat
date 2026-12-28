//! AC-044: what reads the TOML of the user, with damaged texts. A release
//! build ends on a panic, with the edits of the user.

use std::fmt::Write as _;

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

/// No number is outside what the reference says.
fn check_limits(settings: &Settings) {
    let mb = 1_000_000;
    let within = |value: u64, first: u64, last: u64| {
        assert!((first..=last).contains(&value), "{value}: {settings:?}");
    };
    let size = |bytes: usize| bytes as u64;
    within(settings.autosave_delay.as_secs(), 1, 3_600);
    within(size(settings.undo_budget), mb, 4_096 * mb);
    within(settings.recovery_cap, mb, 65_536 * mb);
    within(settings.log_age.as_secs(), 86_400, 365 * 86_400);
    within(settings.log_size, mb, 1_000 * mb);
    for plugin in settings.plugins.values() {
        within(size(plugin.limits.memory), mb, 4_096 * mb);
        within(size(plugin.limits.table_elements), 1, 1_000_000);
        within(plugin.limits.fuel, 1, 1_000_000_000);
        within(plugin.limits.background_fuel, 1, 4_000_000_000);
        within(size(plugin.limits.message), mb, 64 * mb);
    }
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
            check_limits(&reading.settings);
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
    let mut flags = lines(KEYS);
    flags += "keys.\"ctrl+shift+u\" = \"example.upper.run\"\nkeys.f8 = \"\"\n";
    for line in lines(PLUGIN_KEYS).lines() {
        writeln!(flags, "plugins.\"example.upper\".{line}").unwrap_or_default();
    }
    let flags: Vec<&str> = flags.lines().collect();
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
        check_limits(&settings);
    }
    assert!((SEEDS / 50..SEEDS).contains(&held), "{held} held");
}

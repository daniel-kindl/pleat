//! AC-026: each layer of the configuration, and what is wrong with it.

mod damage;

use std::collections::BTreeMap;
use std::time::Duration;

use pleat_plugins::{Grants, Limits, Mode, Policy};

use super::{KEYS, Key, PLUGIN_KEYS, Problem, Reading, Reload, Settings, Shortcut, read};

/// The settings of a text without problems.
fn settings(text: &str) -> Settings {
    match read(text.as_bytes()) {
        Ok(Reading { settings, warnings }) if warnings.is_empty() => settings,
        other => panic!("{text}: {other:?}"),
    }
}

/// The lines and reasons of the errors in `text`.
fn errors(text: &str) -> Vec<(usize, String)> {
    let problems = read(text.as_bytes()).err().unwrap_or_default();
    let problems = problems.into_iter();
    problems.map(|p| (p.line, p.reason)).collect()
}

#[test]
fn without_a_text_the_settings_are_those_of_the_spec() {
    let expected = Settings {
        autosave: false,
        autosave_delay: Duration::from_secs(30),
        reload: Reload::Auto,
        undo_budget: 64_000_000,
        recovery_cap: 256_000_000,
        log_age: Duration::from_hours(168),
        log_size: 25_000_000,
        ..Settings::default()
    };
    assert_eq!(Settings::default(), expected);
    assert_eq!(settings(""), expected);
    assert_eq!(settings("# only a comment\n[files]\n[editor]\n"), expected);
}

#[test]
fn the_text_changes_each_setting() {
    let text = "[files]\nautosave = true\nautosave_delay = 5\nreload = 'prompt'\n\
        [editor]\nundo_budget = 0x10\n[recovery]\ncap = 1_000\n\
        [logs]\ndays = 2\nsize = 3\n";
    let expected = Settings {
        autosave: true,
        autosave_delay: Duration::from_secs(5),
        reload: Reload::Prompt,
        undo_budget: 16_000_000,
        recovery_cap: 1_000_000_000,
        log_age: Duration::from_hours(48),
        log_size: 3_000_000,
        ..Settings::default()
    };
    assert_eq!(settings(text), expected);
    // As an editor on Windows writes it.
    let windows = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    assert_eq!(settings(&windows), expected);
    // The other ways to write a table.
    let dotted = settings("files.autosave = true\nfiles.reload = \"prompt\"");
    assert_eq!((dotted.autosave, dotted.reload), (true, Reload::Prompt));
    assert!(settings("files = { autosave = true }").autosave);
}

#[test]
fn an_unknown_key_is_a_warning_and_the_others_hold() {
    let text = "[files]\nautosave = true\nauto_save = true\n\n[colors]\nred = 1\n\
        [editor]\n\"undo_budget.x\" = 1\n";
    let Ok(Reading { settings, warnings }) = read(text.as_bytes()) else {
        panic!("no settings");
    };
    assert!(settings.autosave);
    let warnings: Vec<_> = warnings.iter().map(Problem::to_string).collect();
    let mut expected = [
        "line 3: unknown key `files.auto_save`",
        "line 5: unknown key `colors`",
        "line 8: unknown key `editor.\"undo_budget.x\"`",
    ];
    expected.sort_unstable();
    let mut sorted = warnings.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, expected);
    // In the order of the lines.
    assert!(warnings[0].starts_with("line 3") && warnings[2].starts_with("line 8"));
    // A name with a dot is no path.
    let read = read(b"\"files.autosave\" = true");
    assert!(read.is_ok_and(|read| !read.settings.autosave && read.warnings.len() == 1));
}

#[test]
fn an_error_has_its_line_and_reason() {
    let range = |key: &str, unit: &str, last: &str| {
        format!("`{key}` is not a whole number of {unit} from 1 to {last}")
    };
    let delay = || range("files.autosave_delay", "seconds", "3600");
    let budget = || range("editor.undo_budget", "MB", "4096");
    let cap = || range("recovery.cap", "MB", "65536");
    let switch = || "`files.autosave` is not `true` or `false`".to_owned();
    let reload = || "`files.reload` is not `\"auto\"` or `\"prompt\"`".to_owned();
    for (table, line, reason) in [
        ("files", "autosave = 1", switch()),
        ("files", "autosave = 'true'", switch()),
        ("files", "autosave_delay = 0", delay()),
        ("files", "autosave_delay = 3601", delay()),
        ("files", "autosave_delay = -1", delay()),
        ("files", "autosave_delay = 1.0", delay()),
        ("files", "autosave_delay = 99999999999999999999", delay()),
        ("files", "reload = 'Auto'", reload()),
        ("files", "reload = true", reload()),
        ("editor", "undo_budget = 0", budget()),
        ("editor", "undo_budget = 4097", budget()),
        ("recovery", "cap = 0", cap()),
        ("recovery", "cap = 65537", cap()),
        ("recovery", "cap = {}", cap()),
    ] {
        let text = format!("# é\n\n[{table}]\n{line}\n");
        assert_eq!(errors(&text), [(4, reason)], "{line}");
    }
    for (line, last) in [
        ("files.autosave_delay = 3600", 3_600),
        ("files.autosave_delay = 1", 1),
    ] {
        assert_eq!(settings(line).autosave_delay, Duration::from_secs(last));
    }
    assert_eq!(
        settings("recovery.cap = 65536").recovery_cap,
        65_536_000_000
    );
    assert_eq!(
        errors("\nfiles = 1"),
        [(2, "`files` is not a table".to_owned())]
    );
    // Each one is there, so the user can repair them together.
    let both = errors("[recovery]\ncap = 0\n[files]\nautosave = 1\n");
    assert_eq!(both, [(2, cap()), (4, switch())]);
}

#[test]
fn a_text_that_is_no_toml_has_a_line_too() {
    for (text, line) in [
        ("[files]\nautosave = \n", 2),
        ("[files\n", 1),
        ("[files]\nautosave = true\nautosave = false\n", 3),
        ("\n\nfiles", 3),
        ("[files]\nreload = \"auto", 2),
    ] {
        let found = errors(text);
        assert_eq!(found.len(), 1, "{text:?}: {found:?}");
        assert_eq!(found[0].0, line, "{text:?}: {found:?}");
        assert!(!found[0].1.is_empty() && !found[0].1.contains('\n'));
    }
}

#[test]
fn bytes_that_are_no_text_have_a_line_too() {
    let reason = "not UTF-8".to_owned();
    let expected = Err(vec![Problem { line: 2, reason }]);
    assert_eq!(read(b"[files]\n# \xff\nautosave = 1\n"), expected);
}

#[test]
fn a_flag_wins_over_the_text() {
    let mut settings = settings("[files]\nautosave = true\nautosave_delay = 5\n");
    for flag in [
        "files.autosave=false",
        "files.reload=prompt",
        "editor.undo_budget = 1",
        "recovery.cap=2",
        "recovery.cap=3",
    ] {
        assert_eq!(settings.set(flag), Ok(None), "{flag}");
    }
    let expected = Settings {
        autosave: false,
        autosave_delay: Duration::from_secs(5),
        reload: Reload::Prompt,
        undo_budget: 1_000_000,
        // The last one.
        recovery_cap: 3_000_000,
        ..Settings::default()
    };
    assert_eq!(settings, expected);
    assert_eq!(settings.set("files.reload=\"auto\""), Ok(None));
    assert_eq!(settings.reload, Reload::Auto);
}

#[test]
fn a_wrong_flag_changes_nothing() {
    let mut settings = Settings::default();
    let unknown = Some("unknown key `files.auto_save`".to_owned());
    assert_eq!(settings.set("files.auto_save=true"), Ok(unknown));
    // The key that is wrong, not the one of the flag.
    let unknown = Some("unknown key `files.bad`".to_owned());
    let flag = "files={ autosave = false, bad = 1 }";
    assert_eq!(settings.set(flag), Ok(unknown));
    for flag in [
        "files.autosave",
        "",
        "=true",
        " = 1",
        "files.autosave=",
        "files.autosave=yes",
        "files.reload=never",
        "recovery.cap=0",
        "recovery.cap=1\nfiles.autosave=true",
    ] {
        assert!(settings.set(flag).is_err(), "{flag}");
    }
    assert_eq!(settings, Settings::default());
}

const DIGEST: &str = "00112233445566778899aabbccddeeff00112233445566778899AABBCCDDEEFF";
const PUBLISHER: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";

#[test]
fn a_plugin_is_as_its_table_says() {
    let text = format!(
        "[plugins.\"example.upper\"]\nmode = \"eager\"\ndigest = \"{DIGEST}\"\n\
         native_trusted = true\ngrants = [\"document.read\", \"ui.render\"]\n\
         [plugins.\"example.upper\".limits]\nmemory = 2\ntable_elements = 3\nfuel = 4\n\
         background_fuel = 6\nmessage = 5\n[plugins.other]\nmode = \"disabled\"\n[plugins.\"a.b\"]\n"
    );
    let mut settings = settings(&text);
    let expected = pleat_plugins::Settings {
        mode: Mode::Eager,
        digest: DIGEST.parse().ok(),
        native_trusted: true,
        limits: Limits {
            memory: 2_000_000,
            table_elements: 3,
            fuel: 4,
            background_fuel: 6,
            message: 5_000_000,
        },
        grants: Grants::new(["document.read", "ui.render"]).unwrap_or_default(),
    };
    assert_eq!(settings.plugins.len(), 3);
    assert_eq!(settings.plugins["example.upper"], expected);
    assert_eq!(settings.plugins["other"].mode, Mode::Disabled);
    // A table without a key: the defaults, by which it is not trusted.
    assert_eq!(settings.plugins["a.b"], pleat_plugins::Settings::default());
    assert_eq!(settings.plugins["a.b"].mode, Mode::Lazy);
    // A flag changes only its key.
    let flag = "plugins.\"example.upper\".mode=lazy";
    assert_eq!(settings.set(flag), Ok(None));
    let mode = Mode::Lazy;
    let expected = pleat_plugins::Settings { mode, ..expected };
    assert_eq!(settings.plugins["example.upper"], expected);
}

#[test]
fn the_trust_policy_is_that_of_the_text() {
    assert_eq!(settings("").policy(), Policy::Digest);
    let keys = format!("[trust]\npublishers = [\"{PUBLISHER}\"]\n");
    // The keys mean nothing without the policy.
    assert_eq!(settings(&keys).policy(), Policy::Digest);
    let publishers = vec![PUBLISHER.parse().unwrap_or_else(|e| panic!("{e}"))];
    let signed = settings(&format!("{keys}policy = \"signed\"\n"));
    assert_eq!(signed.policy(), Policy::Signed(publishers));
}

#[test]
fn a_wrong_value_of_a_plugin_has_its_line() {
    let digest = "a SHA-256 of 64 hexadecimal digits";
    let memory = "a whole number of MB from 1 to 4096";
    let capabilities = "a list of capabilities";
    for (line, key, expected) in [
        (
            "mode = \"on\"",
            "mode",
            "`\"disabled\"`, `\"eager\"` or `\"lazy\"`",
        ),
        ("digest = \"12\"", "digest", digest),
        ("digest = 12", "digest", digest),
        ("native_trusted = 1", "native_trusted", "`true` or `false`"),
        ("grants = \"ui.render\"", "grants", capabilities),
        ("grants = [1]", "grants", capabilities),
        (
            "grants = [\"ui\"]",
            "grants",
            "a list of capabilities: there is no \"ui\"",
        ),
        ("limits.memory = 4097", "limits.memory", memory),
        ("limits = 1", "limits", "a table"),
    ] {
        let reason = format!("`plugins.\"a.b\".{key}` is not {expected}");
        let text = format!("[plugins.\"a.b\"]\n{line}\n");
        assert_eq!(errors(&text), [(2, reason)], "{line}");
    }
    let publishers = "`trust.publishers` is not a list of public keys of minisign".to_owned();
    assert_eq!(errors("trust.publishers = [\"a\"]"), [(1, publishers)]);
    let policy = "`trust.policy` is not `\"digest\"` or `\"signed\"`".to_owned();
    assert_eq!(errors("trust.policy = \"none\""), [(1, policy)]);
    assert_eq!(
        errors("plugins = 1"),
        [(1, "`plugins` is not a table".to_owned())]
    );
    let table = "`plugins.a` is not a table".to_owned();
    assert_eq!(errors("[plugins]\na = 1"), [(2, table)]);
    let read = read(b"[plugins.a]\nmod = 1\n");
    let warnings = read.map_or_default(|read| read.warnings);
    let warnings: Vec<_> = warnings.iter().map(Problem::to_string).collect();
    assert_eq!(warnings, ["line 2: unknown key `plugins.a.mod`"]);
}

/// What holds after `old` was replaced by `new`, and what waits.
fn reloaded(old: &str, new: &str) -> (Settings, Vec<String>) {
    settings(old).reloaded(&settings(new))
}

#[test]
fn a_change_applies_at_once_or_waits_for_a_restart() {
    let new = "files = { autosave = true, autosave_delay = 1, reload = 'prompt' }\n\
        editor.undo_budget = 1\n";
    let (now, waiting) = reloaded("", new);
    assert_eq!((now, waiting), (settings(new), Vec::new()));
    let keys = format!("trust.policy = 'signed'\ntrust.publishers = ['{PUBLISHER}']\n");
    let new = format!("{keys}recovery.cap = 1\nfiles.autosave = true");
    let (now, waiting) = reloaded("", &new);
    assert_eq!(now, settings("files.autosave = true"));
    let expected = ["recovery.cap", "trust.policy", "trust.publishers"];
    assert_eq!(waiting, expected);
    // Back as it was: nothing waits.
    assert_eq!(now.reloaded(&settings("")).1, Vec::<String>::new());
}

#[test]
fn a_grant_applies_at_once_and_the_rest_of_a_plugin_waits() {
    let old = "[plugins.a]\ngrants = ['ui.render', 'document.read']\n";
    let (now, waiting) = reloaded(old, "[plugins.a]\ngrants = ['document.read']\n");
    let expected = Grants::new(["document.read"]).unwrap_or_default();
    assert_eq!(now.plugins["a"].grants, expected);
    assert_eq!(waiting, Vec::<String>::new());
    let digest = format!("digest = '{DIGEST}'");
    for line in [
        "mode = 'eager'",
        &digest,
        "native_trusted = true",
        "limits.fuel = 1",
    ] {
        let (now, waiting) = reloaded(old, &format!("[plugins.a]\n{line}\n"));
        // The grants went, and the rest is as it was.
        assert_eq!(
            now.plugins["a"],
            settings("[plugins.a]").plugins["a"],
            "{line}"
        );
        assert_eq!(waiting, ["plugins.a"], "{line}");
    }
}

#[test]
fn a_disabled_plugin_stops_at_once_and_starts_after_a_restart() {
    let on = "[plugins.'a.b']\n[plugins.c]\n";
    let off = "[plugins.'a.b']\nmode = 'disabled'\n[plugins.c]\n";
    for new in [off, "[plugins.c]\n"] {
        let (now, waiting) = reloaded(on, new);
        assert_eq!(now.plugins["a.b"].mode, Mode::Disabled);
        assert_eq!(now.plugins["c"].mode, Mode::Lazy);
        assert_eq!(waiting, Vec::<String>::new());
        // On again: this process has stopped it.
        let (now, waiting) = now.reloaded(&settings(on));
        assert_eq!(now.plugins["a.b"].mode, Mode::Disabled);
        assert_eq!(waiting, ["plugins.\"a.b\""]);
    }
    // It stops with the grants of the new file.
    let on = "[plugins.a]\ngrants = ['document.read', 'document.edit']\n";
    let grants = "grants = ['document.read']";
    let (now, _) = reloaded(on, &format!("[plugins.a]\nmode = 'disabled'\n{grants}\n"));
    let expected = Grants::new(["document.read"]).unwrap_or_default();
    assert_eq!(now.plugins["a"].grants, expected);
    assert_eq!(reloaded(on, "").0.plugins["a"].grants, Grants::default());
    // A new one waits too.
    let (now, waiting) = reloaded("", "[plugins.c]\n");
    assert_eq!(now.plugins["c"].mode, Mode::Disabled);
    assert_eq!(waiting, ["plugins.c"]);
}

fn rows<T>(prefix: &str, keys: &[Key<T>]) -> Vec<String> {
    let row = |key: &Key<T>| {
        let (name, values, meaning) = (key.name, key.values, key.meaning);
        let default = key
            .default
            .map_or("none".to_owned(), |text| format!("`{text}`"));
        format!("| `{prefix}{name}` | {values} | {default} | {meaning} |")
    };
    keys.iter().map(row).collect()
}

/// The reference lists what the code has, and nothing else.
#[test]
fn the_reference_has_each_key() {
    let reference = include_str!("../../../docs/configuration.md");
    let mut expected = rows("", KEYS);
    expected.extend(rows("plugins.\"<id>\".", PLUGIN_KEYS));
    let found: Vec<_> = reference.lines().filter(|l| l.starts_with("| `")).collect();
    assert_eq!(found, expected);
}

/// The defaults of the reference are the ones that hold.
#[test]
fn each_default_changes_nothing() {
    let mut settings = Settings {
        autosave: true,
        autosave_delay: Duration::ZERO,
        reload: Reload::Prompt,
        undo_budget: 0,
        recovery_cap: 0,
        signed: true,
        publishers: vec![PUBLISHER.parse().unwrap_or_else(|e| panic!("{e}"))],
        ..Settings::default()
    };
    let plugin = pleat_plugins::Settings {
        mode: Mode::Eager,
        digest: None,
        native_trusted: true,
        grants: Grants::new(["ui.render"]).unwrap_or_default(),
        limits: Limits {
            memory: 0,
            table_elements: 0,
            fuel: 0,
            background_fuel: 0,
            message: 0,
        },
    };
    settings.plugins.insert("a".to_owned(), plugin);
    let mut flags = Vec::new();
    for key in KEYS {
        flags.extend(key.default.map(|text| format!("{}={text}", key.name)));
    }
    for key in PLUGIN_KEYS {
        flags.extend(
            key.default
                .map(|text| format!("plugins.a.{}={text}", key.name)),
        );
    }
    for flag in flags {
        assert_eq!(settings.set(&flag), Ok(None), "{flag}");
    }
    let plugin = settings.plugins.remove("a");
    assert_eq!(plugin, Some(pleat_plugins::Settings::default()));
    assert_eq!(settings, Settings::default());
}

#[test]
fn a_shortcut_runs_a_command_or_nothing() {
    let shortcut = |text: &str| -> Shortcut { text.parse().unwrap_or_else(|e| panic!("{e}")) };
    let text = b"[keys]\n\"Shift+Ctrl+U\" = \"example.upper.run\"\n\"f8\" = \"\"\n";
    let mut settings = read(text).unwrap_or_else(|e| panic!("{e:?}")).settings;
    let upper = || Some("example.upper.run".to_owned());
    let expected = BTreeMap::from([(shortcut("ctrl+shift+u"), upper()), (shortcut("f8"), None)]);
    assert_eq!(settings.keys, expected);
    // It applies at once, and a flag wins over the file.
    let (now, waiting) = Settings::default().reloaded(&settings);
    assert_eq!((now.keys, waiting), (expected, Vec::new()));
    assert_eq!(settings.set("keys.f8=example.upper.run"), Ok(None));
    assert_eq!(settings.keys.get(&shortcut("f8")), Some(&upper()));
}

#[test]
fn a_wrong_shortcut_gives_its_line() {
    let text =
        b"[keys]\n\"ctrl+\" = \"a\"\n\"ctrl+a\" = 1\n\"ctrl+b\" = \"a\"\n\"CTRL+B\" = \"b\"\n";
    let errors = read(text).err().unwrap_or_default();
    let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        errors,
        [
            "line 2: `keys.\"ctrl+\"` is not a shortcut such as `ctrl+shift+u`, `alt+up` or `f5`",
            "line 3: `keys.\"ctrl+a\"` is not the identifier of a command, or `\"\"` for none",
            errors.get(2).map_or("", String::as_str),
        ]
    );
    assert!(errors[2].ends_with("is there twice"), "{}", errors[2]);
}

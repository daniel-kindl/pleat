//! Detection of the environment manifest and the fixture hashes.

#[cfg_attr(target_os = "linux", path = "environment/linux.rs")]
#[cfg_attr(windows, path = "environment/windows.rs")]
#[cfg_attr(not(any(target_os = "linux", windows)), path = "environment/other.rs")]
mod platform;
mod session;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::report::{Manifest, UNAVAILABLE};

pub use session::{
    MAX_GAP_MS, SessionReading, SessionState, SessionWatch, session_state, watch_session,
};

/// Runs a program and returns its trimmed standard output, or `None` when it
/// is missing, fails or prints nothing.
fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn or_unavailable(value: Option<String>) -> String {
    value.unwrap_or_else(|| UNAVAILABLE.to_owned())
}

/// Detects the manifest fields of this machine. Fields that cannot be
/// detected are [`UNAVAILABLE`]; commits, eviction and fixtures stay empty.
#[must_use]
pub fn detect() -> Manifest {
    let mut manifest = platform::detect();
    manifest.toolchain = or_unavailable(output("rustc", &["--version"]));
    manifest
}

/// Parses `KEY=value` lines of `/etc/os-release`, removing quotes.
#[must_use]
pub fn parse_os_release(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            (
                key.trim().to_owned(),
                value.trim().trim_matches(['"', '\'']).to_owned(),
            )
        })
        .collect()
}

/// OS name and build from `/etc/os-release` fields.
#[must_use]
pub fn linux_os_build(fields: &BTreeMap<String, String>) -> Option<String> {
    let name = fields.get("PRETTY_NAME").or_else(|| fields.get("NAME"))?;
    let build = ["OSTREE_VERSION", "BUILD_ID", "VERSION_ID"]
        .iter()
        .find_map(|key| fields.get(*key));
    Some(build.map_or_else(|| name.clone(), |build| format!("{name} {build}")))
}

/// GPUs from `lspci -mm`: vendor and device of display controllers.
#[must_use]
pub fn parse_lspci(text: &str) -> Option<String> {
    let gpus: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
            let class = quoted.first()?;
            let display = [
                "VGA compatible controller",
                "Display controller",
                "3D controller",
            ];
            if !display.contains(class) {
                return None;
            }
            Some(format!("{} {}", quoted.get(1)?, quoted.get(2)?))
        })
        .collect();
    (!gpus.is_empty()).then(|| gpus.join("; "))
}

/// Drivers from `vulkaninfo --summary`: `driverName driverInfo` per device.
#[must_use]
pub fn parse_vulkaninfo(text: &str) -> Option<String> {
    let value = |line: &str, key: &str| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_owned())
    };
    let mut drivers = Vec::new();
    let mut name = None;
    for line in text.lines() {
        if let Some(found) = value(line, "driverName") {
            name = Some(found);
        } else if let Some(info) = value(line, "driverInfo") {
            drivers.push(
                format!("{} {info}", name.take().unwrap_or_default())
                    .trim()
                    .to_owned(),
            );
        }
    }
    (!drivers.is_empty()).then(|| drivers.join("; "))
}

/// Display modes from `kscreen-doctor -j`: `<output> <mode>` of each enabled output.
#[must_use]
pub fn parse_kscreen(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let modes: Vec<String> = value
        .get("outputs")?
        .as_array()?
        .iter()
        // An output that is not clearly on or off makes all modes unknown.
        .filter(|output| output.get("enabled").and_then(serde_json::Value::as_bool) != Some(false))
        .map(|output| {
            output.get("enabled")?.as_bool()?;
            let current = output.get("currentModeId")?;
            let mode = output
                .get("modes")?
                .as_array()?
                .iter()
                .find(|mode| mode.get("id") == Some(current))?;
            Some(format!(
                "{} {}",
                output.get("name")?.as_str()?,
                mode.get("name")?.as_str()?
            ))
        })
        .collect::<Option<_>>()?;
    (!modes.is_empty()).then(|| modes.join("; "))
}

/// The highest refresh rate in a `display_mode` of the manifest, in hertz. `None` if one
/// display has no believable rate: Windows says 0 or 1 for "the default of the hardware".
#[must_use]
pub fn refresh_rate(display_mode: &str) -> Option<f64> {
    display_mode
        .split(';')
        .map(|mode| {
            let (size, rate) = mode.split_once('@')?;
            is_output_and_size(size).then_some(())?;
            let rate: f64 = rate.trim().parse().ok()?;
            (rate.is_finite() && rate >= 20.0).then_some(rate)
        })
        .try_fold(0.0, |highest: f64, rate| Some(highest.max(rate?)))
}

/// Whether `text` is one size, such as `1920x1080`, alone or after the name of one output.
fn is_output_and_size(text: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let is_size = |word: &str| {
        word.split_once('x')
            .is_some_and(|(width, height)| is_number(width) && is_number(height))
    };
    let is_name = |word: &str| {
        word.starts_with(|first: char| first.is_ascii_alphabetic())
            && word
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    match text.split_whitespace().collect::<Vec<_>>()[..] {
        [size] => is_size(size),
        [name, size] => is_name(name) && is_size(size),
        _ => false,
    }
}

/// Parses `key=value` lines, joining repeated keys with `; `.
#[must_use]
pub fn parse_key_values(text: &str) -> BTreeMap<String, String> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((key, value)) = line.trim_end_matches('\r').split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        values
            .entry(key.trim().to_owned())
            .and_modify(|joined| {
                joined.push_str("; ");
                joined.push_str(value);
            })
            .or_insert_with(|| value.to_owned());
    }
    values
}

/// Reads a fixture manifest in `sha256sum` format, checks the SHA-256 of
/// every listed file in `dir`, and returns the hashes by file name.
///
/// # Errors
///
/// A missing or malformed manifest, a missing fixture or a hash mismatch.
pub fn verify_fixtures(dir: &Path) -> io::Result<BTreeMap<String, String>> {
    let manifest_path = dir.join(pleat_fixtures::MANIFEST_NAME);
    let text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "{}: {error}; generate the fixtures with `cargo run --release --locked -p pleat-fixtures`",
                manifest_path.display()
            ),
        )
    })?;
    let mut hashes = BTreeMap::new();
    for line in text.lines() {
        let (expected, name) = line
            .split_once("  ")
            .filter(|(hash, name)| hash.len() == 64 && !name.contains(['/', '\\']))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("bad manifest line {line:?}"),
                )
            })?;
        let actual = sha256_file(&dir.join(name))?;
        if actual != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{name}: SHA-256 {actual} does not match the manifest"),
            ));
        }
        hashes.insert(name.to_owned(), actual);
    }
    Ok(hashes)
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(pleat_fixtures::to_hex(&hasher.finalize().into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_gives_name_and_build() {
        let fields = parse_os_release(
            "NAME=\"Bazzite\"\nPRETTY_NAME=\"Bazzite\"\nVERSION_ID=45\nOSTREE_VERSION='45.20261207'\n",
        );
        assert_eq!(
            linux_os_build(&fields).as_deref(),
            Some("Bazzite 45.20261207")
        );
        let ubuntu = parse_os_release("PRETTY_NAME=\"Ubuntu 22.04.5 LTS\"\nVERSION_ID=\"22.04\"\n");
        assert_eq!(
            linux_os_build(&ubuntu).as_deref(),
            Some("Ubuntu 22.04.5 LTS 22.04")
        );
    }

    #[test]
    fn lspci_lists_display_controllers() {
        let text = "00:00.0 \"Host bridge\" \"AMD\" \"Starship\"\n09:00.0 \"VGA compatible controller\" \"Advanced Micro Devices, Inc. [AMD/ATI]\" \"Navi 33 [Radeon RX 7600]\" -rcf -p00 \"Sapphire\" \"Device e448\"\n";
        assert_eq!(
            parse_lspci(text).as_deref(),
            Some("Advanced Micro Devices, Inc. [AMD/ATI] Navi 33 [Radeon RX 7600]")
        );
        assert_eq!(parse_lspci("00:00.0 \"Host bridge\" \"AMD\" \"X\"\n"), None);
    }

    #[test]
    fn vulkaninfo_lists_drivers() {
        let text = "GPU0:\n\tdeviceName = AMD Radeon RX 7600 (RADV NAVI33)\n\tdriverName = radv\n\tdriverInfo = Mesa 26.3.1\nGPU1:\n\tdriverName = llvmpipe\n\tdriverInfo = Mesa 26.3.1 (LLVM 23.1.5)\n";
        assert_eq!(
            parse_vulkaninfo(text).as_deref(),
            Some("radv Mesa 26.3.1; llvmpipe Mesa 26.3.1 (LLVM 23.1.5)")
        );
    }

    #[test]
    fn kscreen_lists_current_modes_of_enabled_outputs() {
        let json = r#"{"outputs":[
            {"enabled":true,"name":"DP-1","currentModeId":"18","modes":[{"id":"17","name":"1920x1080@60"},{"id":"18","name":"1920x1080@144"}]},
            {"enabled":false,"name":"HDMI-A-1","currentModeId":"1","modes":[{"id":"1","name":"1366x768@60"}]}]}"#;
        assert_eq!(parse_kscreen(json).as_deref(), Some("DP-1 1920x1080@144"));
        assert_eq!(parse_kscreen("not json"), None);
    }

    #[test]
    fn kscreen_with_an_unclear_display_gives_no_mode() {
        let known = r#"{"enabled":true,"name":"HDMI-1","currentModeId":"1",
            "modes":[{"id":"1","name":"1920x1080@60"}]}"#;
        let unclear = r#"{"enabled":true,"name":"DP-1","currentModeId":"9",
            "modes":[{"id":"1","name":"1920x1080@144"}]}"#;
        let off = r#"{"enabled":false,"name":"DP-2"}"#;
        let parse =
            |outputs: &[&str]| parse_kscreen(&format!(r#"{{"outputs":[{}]}}"#, outputs.join(",")));
        assert_eq!(parse(&[known, off]).as_deref(), Some("HDMI-1 1920x1080@60"));
        assert_eq!(parse(&[known, unclear]), None);
        for enabled in [r#""enabled":"true","#, ""] {
            let odd = format!(
                r#"{{{enabled}"name":"DP-1","currentModeId":"1",
                    "modes":[{{"id":"1","name":"1920x1080@144"}}]}}"#
            );
            assert_eq!(parse(&[known, &odd]), None, "{enabled}");
        }
    }

    #[test]
    fn refresh_rate_is_the_highest_of_all_displays() {
        assert_eq!(refresh_rate("1920x1080@60"), Some(60.0));
        assert_eq!(refresh_rate("DP-1 1920x1080@59.94"), Some(59.94));
        assert_eq!(
            refresh_rate("DP-1 1920x1080@144; HDMI-1 1920x1080@60"),
            Some(144.0)
        );
        assert_eq!(refresh_rate("1920x1080@144;1920x1080@60"), Some(144.0));
        for unknown in [
            "",
            "unavailable",
            "1920x1080",
            "1920x1080@",
            "1920x1080@1",
            "1920x1080@NaN",
            "1920x1080@inf",
            "1920x1080@60; HDMI-1 1920x1080",
            "1920x1080@144, 1920x1080@60",
            "1920x1080@60;",
            "@60",
            "DP-1 @60",
            "1920x1080, 2560x1440@60",
            "1920x1080 2560x1440@60",
            "DP-1 1920x1080 HDMI-1 1920x1080@60",
        ] {
            assert_eq!(refresh_rate(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn key_values_join_repeats_and_skip_empty_values() {
        let values = parse_key_values(
            "\u{feff}gpu=A\r\ngpu=B\r\nkernel=10.0.26100.1\r\ndisplay_mode=\r\nnoise\r\n",
        );
        assert_eq!(values.get("gpu").map(String::as_str), Some("A; B"));
        assert_eq!(
            values.get("kernel").map(String::as_str),
            Some("10.0.26100.1")
        );
        assert!(!values.contains_key("display_mode"));
    }

    #[test]
    fn session_state_needs_unlocked_session_display_on_and_no_suspend() {
        let state = |text: &str| session_state(&parse_key_values(text));
        // display_first, display_off, locked, lock_unknown, max_gap_ms,
        // standby_entries, log_continuous.
        let counts = |values: [i64; 7]| {
            let names = [
                "display_first",
                "display_off",
                "locked",
                "lock_unknown",
                "max_gap_ms",
                "standby_entries",
                "log_continuous",
            ];
            let mut text = String::new();
            for (name, value) in names.iter().zip(values) {
                text.push_str(name);
                text.push('=');
                text.push_str(&value.to_string());
                text.push_str("\r\n");
            }
            state(&text)
        };
        let unknown = |values| matches!(counts(values), SessionState::Unknown(_));
        assert_eq!(counts([1, 0, 0, 0, 250, 0, 1]), SessionState::Active);
        assert_eq!(counts([2, 0, 0, 0, 1_000, 0, 1]), SessionState::Active);
        assert_eq!(counts([1, 0, 1, 0, 250, 0, 1]), SessionState::Locked);
        assert_eq!(counts([0, 1, 3, 0, 250, 1, 1]), SessionState::Locked);
        assert_eq!(counts([0, 1, 0, 0, 250, 0, 1]), SessionState::DisplayOff);
        assert_eq!(counts([1, 1, 0, 0, 250, 0, 1]), SessionState::DisplayOff);
        assert_eq!(counts([1, 0, 0, 0, 250, 1, 1]), SessionState::Standby);
        assert_eq!(counts([1, 0, 0, 0, 1_001, 0, 1]), SessionState::Standby);
        assert!(unknown([-1, 0, 0, 0, 250, 0, 1]));
        assert!(unknown([-2, 0, 0, 0, 250, 0, 1]));
        assert!(unknown([1, 0, 0, 1, 250, 0, 1]));
        assert!(unknown([1, 0, 0, 0, 250, 0, 0]));
        assert!(matches!(
            state("display_first=1\r\nlocked=0\r\n"),
            SessionState::Unknown(_)
        ));
        assert!(matches!(
            state(&"display_first=on\r\n".repeat(7)),
            SessionState::Unknown(_)
        ));
    }

    /// Whether the watcher itself failed, whatever the session.
    #[cfg(windows)]
    fn watcher_failed(state: &SessionState) -> bool {
        matches!(
            state,
            SessionState::Unknown(reason)
                if reason.starts_with("the session watcher")
        )
    }

    /// Runs the real Windows watcher: it must start, print its counts and
    /// stop. A machine without a desktop session, such as a CI runner, may
    /// give any state, so the state itself is not checked.
    #[cfg(windows)]
    #[test]
    fn windows_session_watcher_starts_and_finishes() {
        let Some((watch, before)) = watch_session() else {
            panic!("no session watch on Windows");
        };
        assert!(!watcher_failed(&before.state), "{before:?}");
        let after = watch.finish();
        assert!(!watcher_failed(&after.state), "{after:?}");
    }

    /// A watcher whose polls stall must count the lock state as unread,
    /// never as unlocked: once when the first poll misses its 2 s wait, and
    /// once when the final join times out. The 8 s stall ends after both.
    #[cfg(windows)]
    #[test]
    fn windows_stalled_poll_counts_as_unread_lock_state() {
        const POLL: &str = "int flags = LockFlags();";
        assert_eq!(platform::WATCH_SCRIPT.matches(POLL).count(), 1);
        let script = platform::WATCH_SCRIPT.replace(POLL, &format!("Thread.Sleep(8000); {POLL}"));
        let (Some(watcher), before) = platform::Watcher::start_script(&script) else {
            panic!("the watcher did not start");
        };
        assert!(
            before.counts.contains("lock_unknown=1 "),
            "{}",
            before.counts
        );
        assert!(
            matches!(before.state, SessionState::Unknown(_)),
            "{before:?}"
        );
        let after = watcher.finish();
        assert!(after.counts.contains("lock_unknown=2 "), "{}", after.counts);
        assert!(matches!(after.state, SessionState::Unknown(_)), "{after:?}");
    }

    /// The gap covers a delay after a lock read: with 400 ms after each read
    /// and 250 ms between polls, the time from the start of one read to the
    /// end of the next is over 1 s, although reads end only 650 ms apart.
    #[cfg(windows)]
    #[test]
    fn windows_gap_spans_from_one_read_start_to_the_next_read_end() {
        const POLL: &str = "int flags = LockFlags();";
        let script = platform::WATCH_SCRIPT.replace(POLL, &format!("{POLL} Thread.Sleep(400);"));
        let (Some(watcher), _) = platform::Watcher::start_script(&script) else {
            panic!("the watcher did not start");
        };
        std::thread::sleep(std::time::Duration::from_secs(2));
        let after = watcher.finish();
        let gap = after
            .counts
            .split(' ')
            .find_map(|pair| pair.strip_prefix("max_gap_ms="))
            .and_then(|value| value.parse::<i64>().ok());
        assert!(gap.is_some_and(|gap| gap > MAX_GAP_MS), "{}", after.counts);
    }

    /// Runs on an unlocked desktop with the display on, not in CI:
    /// `cargo test -p pleat-bench -- --ignored interactive`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs an unlocked desktop session with the display on"]
    fn interactive_windows_session_is_active() {
        let Some((watch, before)) = watch_session() else {
            panic!("no session watch on Windows");
        };
        assert_eq!(before.state, SessionState::Active, "{}", before.counts);
        std::thread::sleep(std::time::Duration::from_secs(1));
        let after = watch.finish();
        assert_eq!(after.state, SessionState::Active, "{}", after.counts);
    }

    #[test]
    fn fixture_hashes_are_verified() {
        let dir = std::env::temp_dir().join(format!(
            "pleat-bench-fixtures-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir(&dir).unwrap_or_else(|error| panic!("{error}"));
        let spec = pleat_fixtures::FixtureSpec {
            name: "fixtures-v1-small.txt",
            lines: 4,
            line_bytes: 10,
        };
        pleat_fixtures::generate_all(&[spec], &dir, 1).unwrap_or_else(|error| panic!("{error}"));
        let hashes = verify_fixtures(&dir).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(hashes.len(), 1);
        std::fs::write(dir.join(spec.name), "tampered\n").unwrap_or_else(|error| panic!("{error}"));
        assert!(verify_fixtures(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap_or_else(|error| panic!("{error}"));
    }
}

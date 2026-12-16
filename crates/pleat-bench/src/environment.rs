//! Detection of the environment manifest and the fixture hashes.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::report::{Manifest, UNAVAILABLE};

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
        .filter(|output| output.get("enabled").and_then(serde_json::Value::as_bool) == Some(true))
        .filter_map(|output| {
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
        .collect();
    (!modes.is_empty()).then(|| modes.join("; "))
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

/// Whether the session can give valid measurements. A locked session, a
/// display that is off, or Modern Standby (a notebook with its lid closed, or
/// a display turned off, freezes every process) changes startup and idle CPU
/// (plan, Risks), so such a run is not valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Unlocked, the display on, and no Modern Standby since the start.
    Active,
    /// The lock screen runs.
    Locked,
    /// The display is off.
    DisplayOff,
    /// The machine entered Modern Standby since the start.
    Standby,
    /// The state could not be detected, with the reason.
    Unknown(String),
}

impl SessionState {
    /// Short description for messages and the manifest.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Active => "active".to_owned(),
            Self::Locked => "locked".to_owned(),
            Self::DisplayOff => "display off".to_owned(),
            Self::Standby => "in Modern Standby".to_owned(),
            Self::Unknown(reason) => format!("unknown ({reason})"),
        }
    }
}

/// The session state from the `key=value` output of the Windows probe:
/// `logonui`, the number of lock screen (`LogonUI`) processes; `display`, the
/// session display status (0 off, 1 on, 2 dimmed; negative when Windows did
/// not report it); `standby_entries`, the number of Modern Standby entries
/// (Kernel-Power event 506) since the start.
#[must_use]
pub fn session_state(values: &BTreeMap<String, String>) -> SessionState {
    let number = |key: &str| values.get(key).and_then(|value| value.parse::<i64>().ok());
    let (Some(logonui), Some(display), Some(standby)) = (
        number("logonui"),
        number("display"),
        number("standby_entries"),
    ) else {
        return SessionState::Unknown("the session probe gave no counts".to_owned());
    };
    if logonui > 0 {
        SessionState::Locked
    } else if standby > 0 {
        SessionState::Standby
    } else {
        match display {
            0 => SessionState::DisplayOff,
            1 | 2 => SessionState::Active,
            _ => SessionState::Unknown(format!("display status {display}")),
        }
    }
}

/// Detects the session state, counting Modern Standby entries since `since`.
/// `None` where the check does not apply: only Windows runs are checked
/// (plan, Risks).
#[must_use]
pub fn detect_session(since: std::time::SystemTime) -> Option<SessionState> {
    #[cfg(windows)]
    {
        Some(platform::session(since))
    }
    #[cfg(not(windows))]
    {
        let _ = since;
        None
    }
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

#[cfg(target_os = "linux")]
mod platform {
    use super::{
        Manifest, linux_os_build, or_unavailable, output, parse_kscreen, parse_lspci,
        parse_os_release, parse_vulkaninfo,
    };

    fn read(path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn first_value(text: &str, key: &str) -> Option<String> {
        text.lines()
            .find(|line| line.starts_with(key))
            .and_then(|line| line.split_once(':'))
            .map(|(_, value)| value.trim().to_owned())
    }

    fn power_profile() -> Option<String> {
        output("powerprofilesctl", &["get"])
            .or_else(|| {
                output("tuned-adm", &["active"])
                    .and_then(|text| text.lines().next().map(str::to_owned))
                    .map(|line| format!("tuned: {}", line.rsplit(": ").next().unwrap_or(&line)))
            })
            .or_else(|| {
                read("/sys/firmware/acpi/platform_profile").map(|text| text.trim().to_owned())
            })
    }

    pub(super) fn detect() -> Manifest {
        let session = [
            std::env::var("XDG_CURRENT_DESKTOP").ok(),
            std::env::var("XDG_SESSION_TYPE").ok(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        Manifest {
            os_build: or_unavailable(
                read("/etc/os-release").and_then(|text| linux_os_build(&parse_os_release(&text))),
            ),
            kernel: or_unavailable(
                read("/proc/sys/kernel/osrelease").map(|text| text.trim().to_owned()),
            ),
            cpu: or_unavailable(
                read("/proc/cpuinfo").and_then(|text| first_value(&text, "model name")),
            ),
            memory: or_unavailable(
                read("/proc/meminfo").and_then(|text| first_value(&text, "MemTotal")),
            ),
            gpu: or_unavailable(output("lspci", &["-mm"]).and_then(|text| parse_lspci(&text))),
            gpu_driver: or_unavailable(
                output("vulkaninfo", &["--summary"]).and_then(|text| parse_vulkaninfo(&text)),
            ),
            compositor: or_unavailable((!session.is_empty()).then_some(session)),
            power_profile: or_unavailable(power_profile()),
            display_mode: or_unavailable(
                output("kscreen-doctor", &["-j"]).and_then(|json| parse_kscreen(&json)),
            ),
            ..Manifest::default()
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::collections::BTreeMap;

    use super::{Manifest, SessionState, or_unavailable, output, parse_key_values, session_state};

    /// Prints the `key=value` lines that [`session_state`] reads. Every
    /// error stops the script, so the state is unknown, not active.
    /// `SINCE_UNIX_S` is replaced with the start time. PowerShell compiles the
    /// display status helper; pleat itself has no unsafe code.
    const SESSION_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class PleatDisplayStatus
{
    private delegate uint Callback(IntPtr context, uint type, IntPtr setting);
    [StructLayout(LayoutKind.Sequential)]
    private struct Recipient { public Callback Routine; public IntPtr Context; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Setting { public Guid PowerSetting; public uint DataLength; public uint Data; }
    [DllImport("powrprof.dll")]
    private static extern uint PowerSettingRegisterNotification(ref Guid setting, uint flags, ref Recipient recipient, out IntPtr handle);
    [DllImport("powrprof.dll")]
    private static extern uint PowerSettingUnregisterNotification(IntPtr handle);
    // GUID_SESSION_DISPLAY_STATUS. Registering sends the current value at once.
    public static int Read()
    {
        int state = -1;
        ManualResetEvent done = new ManualResetEvent(false);
        Callback routine = delegate(IntPtr context, uint type, IntPtr setting)
        {
            if (type == 0x8013 && setting != IntPtr.Zero)
            {
                Setting value = (Setting)Marshal.PtrToStructure(setting, typeof(Setting));
                state = (int)value.Data;
                done.Set();
            }
            return 0;
        };
        Recipient recipient = new Recipient { Routine = routine, Context = IntPtr.Zero };
        Guid guid = new Guid("2B84C20E-AD23-4ddf-93DB-05FFBD7EFCA5");
        IntPtr handle;
        if (PowerSettingRegisterNotification(ref guid, 2, ref recipient, out handle) != 0) { return -2; }
        done.WaitOne(2000);
        PowerSettingUnregisterNotification(handle);
        GC.KeepAlive(routine);
        return state;
    }
}
'@
$since = [DateTimeOffset]::FromUnixTimeSeconds(SINCE_UNIX_S).LocalDateTime
try {
  $standby = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-Power'; Id = 506; StartTime = $since }).Count
} catch {
  if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }
  $standby = 0
}
'logonui=' + @(Get-Process | Where-Object { $_.ProcessName -eq 'LogonUI' }).Count
'display=' + [PleatDisplayStatus]::Read()
'standby_entries=' + $standby
"#;

    pub(super) fn session(since: std::time::SystemTime) -> SessionState {
        let since = since
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let script = SESSION_SCRIPT.replace("SINCE_UNIX_S", &since.to_string());
        output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .map_or_else(
            || SessionState::Unknown("the PowerShell session probe failed".to_owned()),
            |text| session_state(&parse_key_values(&text)),
        )
    }

    /// Prints `key=value` lines. Numbers are concatenated as integers, so the
    /// locale does not matter.
    const SCRIPT: &str = r"
$os = Get-CimInstance Win32_OperatingSystem
$ubr = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').UBR
'os_build=' + $os.Caption + ' ' + $os.Version + '.' + $ubr
'kernel=' + $os.Version + '.' + $ubr
Get-CimInstance Win32_Processor | ForEach-Object { 'cpu=' + $_.Name.Trim() }
'memory=' + [string][math]::Floor((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1048576) + ' MiB'
Get-CimInstance Win32_VideoController | ForEach-Object {
  'gpu=' + $_.Name
  'gpu_driver=' + $_.Name + ' ' + $_.DriverVersion
  if ($_.CurrentHorizontalResolution) { 'display_mode=' + $_.CurrentHorizontalResolution + 'x' + $_.CurrentVerticalResolution + '@' + $_.CurrentRefreshRate }
}
'power_profile=' + ((powercfg /getactivescheme) -join ' ').Trim()
";

    pub(super) fn detect() -> Manifest {
        let values = output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", SCRIPT],
        )
        .map_or_else(BTreeMap::new, |text| parse_key_values(&text));
        let get = |key: &str| or_unavailable(values.get(key).cloned());
        Manifest {
            os_build: get("os_build"),
            kernel: get("kernel"),
            cpu: get("cpu"),
            memory: get("memory"),
            gpu: get("gpu"),
            gpu_driver: get("gpu_driver"),
            compositor: "DWM".to_owned(),
            power_profile: get("power_profile"),
            display_mode: get("display_mode"),
            ..Manifest::default()
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::Manifest;
    use crate::report::UNAVAILABLE;

    pub(super) fn detect() -> Manifest {
        let unavailable = || UNAVAILABLE.to_owned();
        Manifest {
            os_build: unavailable(),
            kernel: unavailable(),
            cpu: unavailable(),
            memory: unavailable(),
            gpu: unavailable(),
            gpu_driver: unavailable(),
            compositor: unavailable(),
            power_profile: unavailable(),
            display_mode: unavailable(),
            ..Manifest::default()
        }
    }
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
    fn session_state_needs_unlocked_session_display_on_and_no_standby() {
        let state = |text: &str| session_state(&parse_key_values(text));
        let probe = |logonui: i32, display: i32, standby: i32| {
            state(&format!(
                "logonui={logonui}\r\ndisplay={display}\r\nstandby_entries={standby}\r\n"
            ))
        };
        assert_eq!(probe(0, 1, 0), SessionState::Active);
        assert_eq!(probe(0, 2, 0), SessionState::Active);
        assert_eq!(probe(1, 1, 0), SessionState::Locked);
        assert_eq!(probe(1, 0, 1), SessionState::Locked);
        assert_eq!(probe(0, 0, 0), SessionState::DisplayOff);
        assert_eq!(probe(0, 1, 1), SessionState::Standby);
        assert!(matches!(probe(0, -1, 0), SessionState::Unknown(_)));
        assert!(matches!(probe(0, -2, 0), SessionState::Unknown(_)));
        assert!(matches!(
            state("logonui=0\r\ndisplay=1\r\n"),
            SessionState::Unknown(_)
        ));
        assert!(matches!(
            state("logonui=0\r\ndisplay=on\r\nstandby_entries=0\r\n"),
            SessionState::Unknown(_)
        ));
    }

    /// Runs the real Windows probe: it must compile and print every value,
    /// whatever the state of this machine.
    #[cfg(windows)]
    #[test]
    fn windows_session_probe_prints_every_value() {
        let state = detect_session(std::time::SystemTime::now());
        assert!(
            !matches!(
                &state,
                Some(SessionState::Unknown(reason))
                    if reason == "the PowerShell session probe failed"
                        || reason == "the session probe gave no counts"
            ),
            "{state:?}"
        );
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

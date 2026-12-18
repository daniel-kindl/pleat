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
/// display that is off, or a suspended machine changes startup and idle CPU
/// (plan, Risks), so such a run is not valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    /// Unlocked, with the display on, and never suspended while watched.
    Active,
    /// The session is or was locked.
    Locked,
    /// The display is or was off.
    DisplayOff,
    /// The machine entered Modern Standby or stopped the watcher for longer
    /// than [`MAX_GAP_MS`].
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
            Self::Standby => "suspended or in Modern Standby".to_owned(),
            Self::Unknown(reason) => format!("unknown ({reason})"),
        }
    }
}

/// The longest gap, in milliseconds, from the start of one lock read of the
/// session watcher to the end of the next (it polls every 250 ms). A longer gap means the machine was
/// suspended or the watcher stalled; either way a lock in the gap could be
/// missed, so the run is rejected. Unlocking takes longer than this.
pub const MAX_GAP_MS: i64 = 1_000;

/// The session state from the `key=value` counts of the Windows session
/// watcher, from its start until it printed them:
///
/// - `display_first`: the first display status (0 off, 1 on, 2 dimmed;
///   negative when Windows did not report it);
/// - `display_off`: how often the display status was off;
/// - `locked` and `lock_unknown`: how many polls found the session of the
///   watcher locked, or could not read its lock state;
/// - `max_gap_ms`: the longest time between two polls;
/// - `standby_entries`: the Modern Standby entries (Kernel-Power event 506)
///   in the System log after the start;
/// - `log_continuous`: 1 when the System log kept every record since the
///   start.
#[must_use]
pub fn session_state(values: &BTreeMap<String, String>) -> SessionState {
    let number = |key: &str| values.get(key).and_then(|value| value.parse::<i64>().ok());
    let counts = [
        "display_first",
        "display_off",
        "locked",
        "lock_unknown",
        "max_gap_ms",
        "standby_entries",
        "log_continuous",
    ]
    .map(number);
    let [
        Some(display_first),
        Some(display_off),
        Some(locked),
        Some(lock_unknown),
        Some(max_gap_ms),
        Some(standby),
        Some(log_continuous),
    ] = counts
    else {
        return SessionState::Unknown("the session watcher gave no counts".to_owned());
    };
    if locked > 0 {
        SessionState::Locked
    } else if standby > 0 || max_gap_ms > MAX_GAP_MS {
        SessionState::Standby
    } else if display_first == 0 || display_off > 0 {
        SessionState::DisplayOff
    } else if !matches!(display_first, 1 | 2) {
        SessionState::Unknown(format!("display status {display_first}"))
    } else if lock_unknown > 0 {
        SessionState::Unknown("the lock state could not be read".to_owned())
    } else if log_continuous != 1 {
        SessionState::Unknown("the System log lost records".to_owned())
    } else {
        SessionState::Active
    }
}

/// A session state with the watcher counts it came from, which messages
/// show so that each detector can be checked on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionReading {
    /// The state.
    pub state: SessionState,
    /// The counts as `key=value` pairs separated by spaces; empty when the
    /// watcher gave none.
    pub counts: String,
}

impl SessionReading {
    /// A state without counts.
    #[must_use]
    pub fn without_counts(state: SessionState) -> Self {
        Self {
            state,
            counts: String::new(),
        }
    }
}

/// Watches the session from before the first run until after the last, so
/// a lock, a display that turns off or a suspend in between is seen.
#[derive(Debug)]
pub struct SessionWatch {
    #[cfg(windows)]
    watcher: Option<platform::Watcher>,
}

impl SessionWatch {
    /// Stops watching and returns the state over the whole watch.
    #[must_use]
    pub fn finish(self) -> SessionReading {
        #[cfg(windows)]
        {
            self.watcher.map_or_else(
                || {
                    SessionReading::without_counts(SessionState::Unknown(
                        "the session watcher did not start".to_owned(),
                    ))
                },
                platform::Watcher::finish,
            )
        }
        #[cfg(not(windows))]
        {
            SessionReading::without_counts(SessionState::Unknown(
                "the session is watched only on Windows".to_owned(),
            ))
        }
    }
}

/// Starts watching the session and returns the watch with the state at the
/// start. `None` where the check does not apply: only Windows runs are
/// checked (plan, Risks).
#[must_use]
pub fn watch_session() -> Option<(SessionWatch, SessionReading)> {
    #[cfg(windows)]
    {
        let (watcher, reading) = platform::Watcher::start();
        Some((SessionWatch { watcher }, reading))
    }
    #[cfg(not(windows))]
    {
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
    use std::io::{BufRead, BufReader};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        Manifest, SessionReading, SessionState, or_unavailable, output, parse_key_values,
        session_state,
    };

    /// The session watcher. It compiles a helper with `Add-Type` (pleat
    /// itself has no unsafe code) that keeps the display status
    /// registration open and polls the lock state of its own session every
    /// 250 ms. It prints the counts that [`session_state`] reads and `ready`,
    /// waits until its standard input closes, then prints the counts again,
    /// with the Modern Standby entries since the start, and `done`. Every
    /// error stops the script, so the state is unknown, not active.
    pub(super) const WATCH_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class PleatSessionWatch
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
    [DllImport("wtsapi32.dll")]
    private static extern bool WTSQuerySessionInformationW(IntPtr server, int session, int infoClass, out IntPtr buffer, out int bytes);
    [DllImport("wtsapi32.dll")]
    private static extern void WTSFreeMemory(IntPtr memory);
    private static readonly object Gate = new object();
    private static readonly ManualResetEvent FirstDisplay = new ManualResetEvent(false);
    private static readonly ManualResetEvent FirstPoll = new ManualResetEvent(false);
    private static Callback routine;
    private static IntPtr handle = IntPtr.Zero;
    private static Thread poller;
    private static volatile bool stopping;
    private static int displayFirst = -1;
    private static int displayOff;
    private static int locked;
    private static int lockUnknown;
    private static int maxGapMs;
    // WTSSessionInfoEx (25) of the current session (-1). WTSINFOEXW is Level
    // (4 bytes), then the level 1 data at byte 8, aligned for its
    // LARGE_INTEGER fields: SessionId at 8, SessionState at 12, SessionFlags
    // at 16 (0 locked, 1 unlocked). A SessionId that is not ours means the
    // layout is wrong, so the state is unknown.
    private static readonly int OwnSession = System.Diagnostics.Process.GetCurrentProcess().SessionId;
    private static int LockFlags()
    {
        IntPtr buffer;
        int bytes;
        if (!WTSQuerySessionInformationW(IntPtr.Zero, -1, 25, out buffer, out bytes)) { return -1; }
        try
        {
            if (bytes < 20 || Marshal.ReadInt32(buffer, 0) != 1 || Marshal.ReadInt32(buffer, 8) != OwnSession) { return -1; }
            return Marshal.ReadInt32(buffer, 16);
        }
        finally { WTSFreeMemory(buffer); }
    }
    // TickCount keeps counting while the machine sleeps, so a long gap
    // between polls shows that the process was frozen.
    // The gap runs from the start of the previous lock read to the end of
    // this one: the longest time a lock could stay between two reads.
    private static int lastStart;
    private static void PollOnce()
    {
        int start = Environment.TickCount;
        int flags = LockFlags();
        int now = Environment.TickCount;
        int gap = unchecked(now - lastStart);
        lastStart = start;
        lock (Gate)
        {
            if (flags == 0) { locked++; } else if (flags != 1) { lockUnknown++; }
            if (gap > maxGapMs) { maxGapMs = gap; }
        }
    }
    private static void Poll()
    {
        while (!stopping)
        {
            PollOnce();
            FirstPoll.Set();
            Thread.Sleep(250);
        }
    }
    // A poll that does not finish in time leaves the lock state unread, so
    // it counts as unknown, never as unlocked.
    private static void Unread()
    {
        lock (Gate) { lockUnknown++; }
    }
    public static void Start()
    {
        routine = delegate(IntPtr context, uint type, IntPtr setting)
        {
            if (type == 0x8013 && setting != IntPtr.Zero)
            {
                Setting value = (Setting)Marshal.PtrToStructure(setting, typeof(Setting));
                lock (Gate)
                {
                    if (displayFirst == -1) { displayFirst = (int)value.Data; }
                    if (value.Data == 0) { displayOff++; }
                }
                FirstDisplay.Set();
            }
            return 0;
        };
        Recipient recipient = new Recipient { Routine = routine, Context = IntPtr.Zero };
        // GUID_SESSION_DISPLAY_STATUS. Registering sends the current value at once.
        Guid guid = new Guid("2B84C20E-AD23-4ddf-93DB-05FFBD7EFCA5");
        if (PowerSettingRegisterNotification(ref guid, 2, ref recipient, out handle) != 0)
        {
            handle = IntPtr.Zero;
            lock (Gate) { displayFirst = -2; }
        }
        else
        {
            FirstDisplay.WaitOne(2000);
        }
        lastStart = Environment.TickCount;
        poller = new Thread(Poll);
        poller.IsBackground = true;
        poller.Start();
        if (!FirstPoll.WaitOne(2000)) { Unread(); }
    }
    public static void Stop()
    {
        stopping = true;
        // The final poll covers a lock or a suspend in the last interval.
        if (poller.Join(2000)) { PollOnce(); } else { Unread(); }
        if (handle != IntPtr.Zero) { PowerSettingUnregisterNotification(handle); }
        GC.KeepAlive(routine);
    }
    public static string Counts()
    {
        lock (Gate)
        {
            return "display_first=" + displayFirst + "\ndisplay_off=" + displayOff
                + "\nlocked=" + locked + "\nlock_unknown=" + lockUnknown
                + "\nmax_gap_ms=" + maxGapMs + "\n";
        }
    }
}
'@
function Write-Counts([int] $standby, [int] $continuous, [string] $marker) {
  [Console]::Out.Write([PleatSessionWatch]::Counts() + "standby_entries=$standby`nlog_continuous=$continuous`n$marker`n")
  [Console]::Out.Flush()
}
# Record ids, unlike times, do not move when the clock is set back.
$first = (Get-WinEvent -LogName System -MaxEvents 1).RecordId
[PleatSessionWatch]::Start()
Write-Counts 0 1 'ready'
[void][Console]::In.ReadToEnd()
[PleatSessionWatch]::Stop()
try {
  $standby = @(Get-WinEvent -LogName System -FilterXPath "*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=506 and EventRecordID>$first]]").Count
} catch {
  if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }
  $standby = 0
}
# Checked after the query, so records lost before or during it are seen.
$oldest = (Get-WinEvent -LogName System -MaxEvents 1 -Oldest).RecordId
$newest = (Get-WinEvent -LogName System -MaxEvents 1).RecordId
Write-Counts $standby ([int]($oldest -le $first -and $newest -ge $first)) 'done'
"#;

    /// How long the watcher may take to start or to finish.
    const WATCH_TIMEOUT: Duration = Duration::from_secs(30);

    /// A running session watcher. Killed and reaped on drop.
    #[derive(Debug)]
    pub(crate) struct Watcher {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: Receiver<String>,
    }

    impl Watcher {
        pub(crate) fn start() -> (Option<Self>, SessionReading) {
            Self::start_script(WATCH_SCRIPT)
        }

        /// Starts `script`, which tests change to inject faults.
        pub(super) fn start_script(script: &str) -> (Option<Self>, SessionReading) {
            let child = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = child else {
                return (
                    None,
                    SessionReading::without_counts(SessionState::Unknown(
                        "the session watcher did not start".to_owned(),
                    )),
                );
            };
            let (sender, lines) = mpsc::channel();
            if let Some(stdout) = child.stdout.take() {
                thread::spawn(move || {
                    for line in BufReader::new(stdout).lines() {
                        let Ok(line) = line else { break };
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                });
            }
            let mut watcher = Self {
                stdin: child.stdin.take(),
                child,
                lines,
            };
            match watcher.counts("ready") {
                Some(reading) => (Some(watcher), reading),
                None => (
                    None,
                    SessionReading::without_counts(SessionState::Unknown(
                        "the session watcher did not start".to_owned(),
                    )),
                ),
            }
        }

        pub(crate) fn finish(mut self) -> SessionReading {
            // Closing standard input tells the watcher to stop.
            drop(self.stdin.take());
            self.counts("done").unwrap_or_else(|| {
                SessionReading::without_counts(SessionState::Unknown(
                    "the session watcher stopped early".to_owned(),
                ))
            })
        }

        /// Reads lines until `marker` and returns the state of the counts
        /// before it, or `None` when the watcher exits or times out first.
        fn counts(&mut self, marker: &str) -> Option<SessionReading> {
            let deadline = Instant::now() + WATCH_TIMEOUT;
            let mut text = String::new();
            loop {
                let line = self
                    .lines
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .ok()?;
                if line.trim() == marker {
                    return Some(SessionReading {
                        state: session_state(&parse_key_values(&text)),
                        counts: text.split_whitespace().collect::<Vec<_>>().join(" "),
                    });
                }
                text.push_str(&line);
                text.push('\n');
            }
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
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

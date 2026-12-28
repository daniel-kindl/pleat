//! The environment manifest of a Windows machine, and the watcher of its
//! session.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    Manifest, SessionReading, SessionState, or_unavailable, output, parse_key_values, session_state,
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

/// How long the watcher may take to start or to stop. PowerShell compiles its
/// script at the start, which took more than 30 s on a busy CI runner.
const WATCH_TIMEOUT: Duration = Duration::from_secs(120);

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

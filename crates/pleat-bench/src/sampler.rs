//! Memory and CPU of a process tree.
//!
//! Linux: PSS and RSS from `/proc/<pid>/smaps_rollup`, CPU time from
//! `/proc/<pid>/stat`. Windows: private working set and working set from
//! `Win32_PerfFormattedData_PerfProc_Process`, CPU time from `Win32_Process`,
//! read through PowerShell, so no `unsafe` Win32 call is needed. The
//! PowerShell scripts print integers only, so the locale does not matter.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

/// Memory of a process tree in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemorySample {
    /// Gated value: Linux PSS, Windows private working set.
    pub private_bytes: u64,
    /// Reported value: resident set size (Linux RSS, Windows working set).
    pub resident_bytes: u64,
}

/// One process in a snapshot: its parent and two counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessRow {
    /// Process ID.
    pub pid: u32,
    /// Parent process ID.
    pub parent: u32,
    /// First counter (memory: private bytes; CPU: user time).
    pub first: u64,
    /// Second counter (memory: resident bytes; CPU: kernel time).
    pub second: u64,
    /// Creation time in milliseconds since the Unix epoch, 0 when unknown.
    pub created_ms: u64,
}

/// The process IDs of `root` and all its descendants in `rows`. Empty when
/// `root` is not in `rows`.
///
/// A child is followed only if it was created no earlier than its parent.
/// Windows keeps the parent process ID of an orphan, and process IDs are
/// reused, so an older process can name a newer one as its parent.
#[must_use]
pub fn tree(root: u32, rows: &[ProcessRow]) -> BTreeSet<u32> {
    let mut members = BTreeSet::new();
    if !rows.iter().any(|row| row.pid == root) {
        return members;
    }
    let created: BTreeMap<u32, u64> = rows.iter().map(|row| (row.pid, row.created_ms)).collect();
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for row in rows {
        let parent_created = created.get(&row.parent).copied().unwrap_or(0);
        // Unknown parent time (Linux): follow. Unknown child time under a known
        // parent time (Windows): do not follow.
        let younger = parent_created == 0 || row.created_ms >= parent_created;
        // PID 0 is the idle process or the Windows `_Total` row.
        if row.pid != 0 && row.pid != row.parent && younger {
            children.entry(row.parent).or_default().push(row.pid);
        }
    }
    let mut pending = vec![root];
    while let Some(pid) = pending.pop() {
        if members.insert(pid) {
            pending.extend(children.get(&pid).into_iter().flatten());
        }
    }
    members
}

/// Sums both counters over the tree of `root`. `None` when `root` is gone.
#[must_use]
pub fn sum_tree(root: u32, rows: &[ProcessRow]) -> Option<(u64, u64)> {
    let members = tree(root, rows);
    if members.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut sums = (0, 0);
    for row in rows.iter().filter(|row| members.contains(&row.pid)) {
        // Windows performance data can list a PID twice; count it once.
        if seen.insert(row.pid) {
            sums.0 += row.first;
            sums.1 += row.second;
        }
    }
    Some(sums)
}

/// Parses `/proc/<pid>/stat`: parent PID and CPU time in clock ticks, the
/// sum of user, system, and reaped children's user and system time.
#[must_use]
pub fn parse_linux_stat(text: &str) -> Option<(u32, u64)> {
    // The command name (field 2) can contain spaces and parentheses.
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state is field 3, so field n is at index n - 3.
    let parent = fields.get(1)?.parse().ok()?;
    let mut ticks: u64 = 0;
    // utime, stime, cutime, cstime: fields 14 to 17.
    for index in 11..=14 {
        ticks = ticks.checked_add(fields.get(index)?.parse().ok()?)?;
    }
    Some((parent, ticks))
}

/// Parses `/proc/<pid>/smaps_rollup`: PSS and RSS in bytes.
#[must_use]
pub fn parse_smaps_rollup(text: &str) -> Option<MemorySample> {
    let field = |name: &str| -> Option<u64> {
        let line = text.lines().find(|line| line.starts_with(name))?;
        let kilobytes: u64 = line[name.len()..]
            .trim()
            .strip_suffix("kB")?
            .trim()
            .parse()
            .ok()?;
        kilobytes.checked_mul(1024)
    };
    Some(MemorySample {
        private_bytes: field("Pss:")?,
        resident_bytes: field("Rss:")?,
    })
}

/// PowerShell for the process tree and CPU times, one line per process:
/// `C,<pid>,<parent>,<user 100 ns>,<kernel 100 ns>,<created ms since the Unix epoch>`.
macro_rules! process_lines {
    () => {
        "Get-CimInstance Win32_Process | ForEach-Object { $created = 0; if ($_.CreationDate) { $created = ([DateTimeOffset]$_.CreationDate).ToUnixTimeMilliseconds() }; 'C,' + $_.ProcessId + ',' + $_.ParentProcessId + ',' + $_.UserModeTime + ',' + $_.KernelModeTime + ',' + $created }"
    };
}

/// PowerShell script for a CPU snapshot: the `C` lines.
pub const WINDOWS_CPU_SCRIPT: &str = concat!("$ErrorActionPreference = 'Stop'; ", process_lines!());

/// PowerShell script for a memory snapshot: the `C` lines for the tree, then
/// `P,<pid>,<creating pid>,<private working set>,<working set>`.
pub const WINDOWS_MEMORY_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; ",
    process_lines!(),
    "; Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | ForEach-Object { 'P,' + $_.IDProcess + ',' + $_.CreatingProcessID + ',' + $_.WorkingSetPrivate + ',' + $_.WorkingSet }"
);

/// Parses the output of a Windows script: the lines tagged `tag`. Ignores a
/// byte order mark, CR, blank lines and lines with another tag.
///
/// # Errors
///
/// A tagged line that does not have four or five unsigned integers.
pub fn parse_windows_rows(text: &str, tag: &str) -> Result<Vec<ProcessRow>, String> {
    let mut rows = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim_end_matches('\r').trim();
        let Some(values) = line
            .strip_prefix(tag)
            .and_then(|rest| rest.strip_prefix(','))
        else {
            continue;
        };
        let numbers: Vec<u64> = values
            .split(',')
            .map(|value| value.trim().parse::<u64>())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("unexpected line {line:?}"))?;
        let (pid, parent, first, second, created_ms) = match numbers[..] {
            [pid, parent, first, second] => (pid, parent, first, second, 0),
            [pid, parent, first, second, created] => (pid, parent, first, second, created),
            _ => return Err(format!("unexpected line {line:?}")),
        };
        let to_pid =
            |value: u64| u32::try_from(value).map_err(|_| format!("bad process ID in {line:?}"));
        rows.push(ProcessRow {
            pid: to_pid(pid)?,
            parent: to_pid(parent)?,
            first,
            second,
            created_ms,
        });
    }
    Ok(rows)
}

/// Memory of the process tree of `root`.
///
/// # Errors
///
/// `NotFound` when `root` has exited; any error reading the counters.
pub fn sample_memory(root: u32) -> io::Result<MemorySample> {
    platform::sample_memory(root)
}

/// CPU time of a process tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuSample {
    /// User plus kernel time of the tree, in nanoseconds. On Linux this
    /// includes reaped children of tree members.
    pub total_ns: u64,
    /// The processes of the tree.
    pub pids: BTreeSet<u32>,
}

/// CPU time of the process tree of `root`.
///
/// # Errors
///
/// `NotFound` when `root` has exited; any error reading the counters.
pub fn cpu_sample(root: u32) -> io::Result<CpuSample> {
    platform::cpu_sample(root)
}

/// Kills every descendant of `root`, also when `root` has exited, and
/// `root` itself. Errors are ignored: a process may exit on its own meanwhile.
///
/// Linux: the launcher starts `root` in its own process group, so the whole
/// group is killed, orphans included; descendants that left the group are
/// found through `/proc` while `root` runs. Windows keeps the parent process
/// ID of an orphan, so the tree is found through `Win32_Process` even after
/// `root` has exited.
pub fn kill_tree(root: u32, launched_ms: u64) {
    platform::kill_tree(root, launched_ms);
}

/// The descendants of `root` in `rows`, also when `root` itself is not in
/// `rows` because it has exited. Then only processes created at or after
/// `root_created_ms` count, so an older process with a reused parent ID is
/// never taken for a descendant.
#[must_use]
pub fn descendants(root: u32, rows: &[ProcessRow], root_created_ms: u64) -> BTreeSet<u32> {
    let mut with_root = rows.to_vec();
    if !rows.iter().any(|row| row.pid == root) {
        with_root.push(ProcessRow {
            pid: root,
            parent: 0,
            first: 0,
            second: 0,
            created_ms: root_created_ms,
        });
    }
    let mut members = tree(root, &with_root);
    members.remove(&root);
    members
}

fn gone(root: u32) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("process {root} has exited"),
    )
}

#[cfg(target_os = "linux")]
mod platform {
    use std::fs;
    use std::io;
    use std::process::Command;
    use std::sync::OnceLock;

    use super::{
        CpuSample, MemorySample, ProcessRow, gone, parse_linux_stat, parse_smaps_rollup, tree,
    };

    /// Every process with its parent and its CPU ticks.
    fn snapshot() -> io::Result<Vec<ProcessRow>> {
        let mut rows = Vec::new();
        for entry in fs::read_dir("/proc")? {
            let Ok(pid) = entry?.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            // A process can exit between the listing and the read.
            let Ok(text) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            if let Some((parent, ticks)) = parse_linux_stat(&text) {
                rows.push(ProcessRow {
                    pid,
                    parent,
                    first: ticks,
                    second: 0,
                    // Linux reparents orphans, so parent IDs are never stale.
                    created_ms: 0,
                });
            }
        }
        Ok(rows)
    }

    pub(super) fn sample_memory(root: u32) -> io::Result<MemorySample> {
        let rows = snapshot()?;
        let members = tree(root, &rows);
        if members.is_empty() {
            return Err(gone(root));
        }
        let mut total = MemorySample {
            private_bytes: 0,
            resident_bytes: 0,
        };
        for pid in members {
            let text = match fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
                Ok(text) => text,
                // A descendant that exited meanwhile: ENOENT or ESRCH.
                Err(error)
                    if pid != root
                        && (error.kind() == io::ErrorKind::NotFound
                            || error.raw_os_error() == Some(3)) =>
                {
                    continue;
                }
                Err(error) => {
                    return Err(io::Error::new(
                        error.kind(),
                        format!("/proc/{pid}/smaps_rollup: {error}"),
                    ));
                }
            };
            let sample = parse_smaps_rollup(&text).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected smaps_rollup of {pid}"),
                )
            })?;
            total.private_bytes += sample.private_bytes;
            total.resident_bytes += sample.resident_bytes;
        }
        Ok(total)
    }

    fn ticks_per_second() -> io::Result<u64> {
        static TICKS: OnceLock<Option<u64>> = OnceLock::new();
        TICKS
            .get_or_init(|| {
                let output = Command::new("getconf").arg("CLK_TCK").output().ok()?;
                String::from_utf8(output.stdout)
                    .ok()?
                    .trim()
                    .parse()
                    .ok()
                    .filter(|&ticks| ticks > 0)
            })
            .ok_or_else(|| io::Error::other("getconf CLK_TCK failed"))
    }

    pub(super) fn cpu_sample(root: u32) -> io::Result<CpuSample> {
        let ticks_per_second = ticks_per_second()?;
        let rows = snapshot()?;
        let pids = tree(root, &rows);
        if pids.is_empty() {
            return Err(gone(root));
        }
        let ticks: u64 = rows
            .iter()
            .filter(|row| pids.contains(&row.pid))
            .map(|row| row.first)
            .sum();
        Ok(CpuSample {
            total_ns: ticks * (1_000_000_000 / ticks_per_second),
            pids,
        })
    }

    pub(super) fn kill_tree(root: u32, launched_ms: u64) {
        // Descendants that left the process group, while their parent links exist.
        let mut targets: Vec<String> = snapshot()
            .map_or_else(
                |_| std::collections::BTreeSet::new(),
                |rows| super::descendants(root, &rows, launched_ms),
            )
            .into_iter()
            .map(|pid| pid.to_string())
            .collect();
        // The process group of `root`, orphans included.
        targets.push(format!("-{root}"));
        let _ = Command::new("kill")
            .arg("-KILL")
            .arg("--")
            .args(&targets)
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::process::Command;

    use super::{
        CpuSample, MemorySample, ProcessRow, WINDOWS_CPU_SCRIPT, WINDOWS_MEMORY_SCRIPT, gone,
        parse_windows_rows, sum_tree, tree,
    };

    fn run(script: &str, tag: &str) -> io::Result<Vec<ProcessRow>> {
        parse_windows_rows(&run_script(script)?, tag).map_err(io::Error::other)
    }

    fn run_script(script: &str) -> io::Result<String> {
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "PowerShell failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub(super) fn sample_memory(root: u32) -> io::Result<MemorySample> {
        let output = run_script(WINDOWS_MEMORY_SCRIPT)?;
        let processes = parse_windows_rows(&output, "C").map_err(io::Error::other)?;
        let memory = parse_windows_rows(&output, "P").map_err(io::Error::other)?;
        // The tree comes from Win32_Process, which has creation times.
        let members = tree(root, &processes);
        if members.is_empty() {
            return Err(gone(root));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut sample = MemorySample {
            private_bytes: 0,
            resident_bytes: 0,
        };
        for row in memory.iter().filter(|row| members.contains(&row.pid)) {
            if seen.insert(row.pid) {
                sample.private_bytes += row.first;
                sample.resident_bytes += row.second;
            }
        }
        if !seen.contains(&root) {
            return Err(io::Error::other(format!(
                "no memory counters for process {root}"
            )));
        }
        Ok(sample)
    }

    pub(super) fn cpu_sample(root: u32) -> io::Result<CpuSample> {
        let rows = run(WINDOWS_CPU_SCRIPT, "C")?;
        let (user, kernel) = sum_tree(root, &rows).ok_or_else(|| gone(root))?;
        Ok(CpuSample {
            // Win32_Process reports times in 100 ns units.
            total_ns: (user + kernel) * 100,
            pids: tree(root, &rows),
        })
    }

    pub(super) fn kill_tree(root: u32, launched_ms: u64) {
        let mut targets = vec![root];
        targets.extend(run(WINDOWS_CPU_SCRIPT, "C").map_or_else(
            |_| std::collections::BTreeSet::new(),
            |rows| super::descendants(root, &rows, launched_ms),
        ));
        for pid in targets {
            let _ = Command::new("taskkill")
                // No `/T`: it follows stale parent IDs; `targets` is the filtered tree.
                .args(["/PID", &pid.to_string(), "/F"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use std::io;

    use super::{CpuSample, MemorySample};

    pub(super) fn kill_tree(_root: u32, _launched_ms: u64) {}

    pub(super) fn sample_memory(_root: u32) -> io::Result<MemorySample> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Linux and Windows only",
        ))
    }

    pub(super) fn cpu_sample(_root: u32) -> io::Result<CpuSample> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Linux and Windows only",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMAPS_ROLLUP: &str = "\
55bb7b1f6000-7fff0f0fe000 ---p 00000000 00:00 0                          [rollup]
Rss:                2168 kB
Pss:                 166 kB
Pss_Dirty:           112 kB
Pss_Anon:            112 kB
Shared_Clean:       2020 kB
Private_Dirty:       112 kB
";

    fn row(pid: u32, parent: u32, first: u64, second: u64) -> ProcessRow {
        ProcessRow {
            pid,
            parent,
            first,
            second,
            created_ms: 0,
        }
    }

    #[test]
    fn parses_pss_and_rss_from_smaps_rollup() {
        assert_eq!(
            parse_smaps_rollup(SMAPS_ROLLUP),
            Some(MemorySample {
                private_bytes: 166 * 1024,
                resident_bytes: 2168 * 1024,
            })
        );
        assert_eq!(parse_smaps_rollup("Rss: 1 kB\n"), None);
    }

    #[test]
    fn parses_linux_stat_with_spaces_in_the_name() {
        let stat = "4242 (my (odd) name) S 4000 4242 4242 0 -1 4194560 100 0 0 0 731 52 0 0 20 0 3 0 123 4096 100 18446744073709551615";
        // utime 731 + stime 52 + cutime 7 + cstime 3.
        let stat = stat.replace(" 731 52 0 0 ", " 731 52 7 3 ");
        assert_eq!(parse_linux_stat(&stat), Some((4000, 793)));
        assert_eq!(parse_linux_stat("no parenthesis"), None);
    }

    #[test]
    fn parses_windows_output_with_bom_and_crlf() {
        let output = "\u{feff}P,0,0,0,0\r\nP,4242,4000,10485760,20971520\r\n\r\nP,4243,4242,1048576,2097152\r\nnoise\r\n";
        let rows = parse_windows_rows(output, "P").unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], row(4242, 4000, 10_485_760, 20_971_520));
        assert_eq!(sum_tree(4242, &rows), Some((11_534_336, 23_068_672)));
    }

    #[test]
    fn rejects_windows_lines_that_are_not_integers() {
        // A locale-formatted number must fail, not parse as something else.
        assert!(parse_windows_rows("P,1,0,1.234,5\n", "P").is_err());
        assert!(parse_windows_rows("P,1,0,5\n", "P").is_err());
        assert_eq!(parse_windows_rows("C,1,0,5,6\n", "P"), Ok(Vec::new()));
    }

    #[test]
    fn descendants_are_found_after_the_root_exited() {
        // Root 10 has exited; Windows keeps its children's parent IDs.
        let rows = [
            row(1, 0, 0, 0),
            row(11, 10, 0, 0),
            row(12, 11, 0, 0),
            row(13, 1, 0, 0),
        ];
        assert_eq!(descendants(10, &rows, 0), BTreeSet::from([11, 12]));
        let alive = [row(10, 1, 0, 0), row(11, 10, 0, 0)];
        assert_eq!(descendants(10, &alive, 0), BTreeSet::from([11]));
    }

    fn born(pid: u32, parent: u32, created_ms: u64) -> ProcessRow {
        ProcessRow {
            created_ms,
            ..row(pid, parent, 1, 1)
        }
    }

    #[test]
    fn older_process_with_a_reused_parent_id_is_not_a_descendant() {
        // Process 50 is an orphan from before the launch whose dead parent
        // had PID 10; the launched program now has PID 10.
        let rows = [born(10, 1, 5_000), born(11, 10, 5_100), born(50, 10, 1_000)];
        assert_eq!(tree(10, &rows), BTreeSet::from([10, 11]));
        assert_eq!(sum_tree(10, &rows), Some((2, 2)));
        // The launched program has exited: only processes from after the launch count.
        let exited = [born(11, 10, 5_100), born(50, 10, 1_000)];
        assert_eq!(descendants(10, &exited, 4_000), BTreeSet::from([11]));
        // A child without a creation time under a parent with one is not followed.
        let unknown = [born(10, 1, 5_000), born(60, 10, 0)];
        assert_eq!(tree(10, &unknown), BTreeSet::from([10]));
    }

    #[test]
    fn parses_windows_rows_with_creation_times() {
        let rows = parse_windows_rows("C,10,1,5,6,1765800000123\r\n", "C")
            .unwrap_or_else(|error| panic!("{error}"));
        let expected = ProcessRow {
            first: 5,
            second: 6,
            ..born(10, 1, 1_765_800_000_123)
        };
        assert_eq!(rows, vec![expected]);
    }

    #[test]
    fn tree_sums_descendants_once_and_ignores_others() {
        let rows = [
            row(1, 0, 1, 1),
            row(10, 1, 100, 1000),
            row(11, 10, 20, 200),
            row(12, 11, 3, 30),
            row(12, 11, 3, 30),
            row(13, 1, 9, 9),
        ];
        assert_eq!(tree(10, &rows), BTreeSet::from([10, 11, 12]));
        assert_eq!(sum_tree(10, &rows), Some((123, 1230)));
        assert_eq!(sum_tree(99, &rows), None);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn samples_the_current_process() {
        let pid = std::process::id();
        let memory = sample_memory(pid).unwrap_or_else(|error| panic!("memory: {error}"));
        assert!(memory.private_bytes > 0 && memory.resident_bytes >= memory.private_bytes / 2);
        let cpu = cpu_sample(pid).unwrap_or_else(|error| panic!("cpu: {error}"));
        assert!(cpu.pids.contains(&pid));
    }
}

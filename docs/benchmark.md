# Benchmark harness

`pleat-bench` runs the benchmark protocol of [spec.md](spec.md) §5 against a
program and writes a JSON report with the environment manifest. It measures
the budget table metrics (R-041). `pleat-bench-target` is a test program that
writes the same events, so the harness is tested before the editor exists.

## Run

From the repository root:

```sh
cargo run --release --locked -p pleat-fixtures
cargo build --release --locked -p pleat-bench
scripts/package.sh target/dist
tar -x -f target/dist/pleat-*.tar.gz -C target/dist
target/release/pleat-bench --app target/dist/pleat-<version>-linux-x64/pleat \
  --distribution target/dist/pleat-<version>-linux-x64 \
  --archive target/dist/pleat-<version>-linux-x64.tar.gz \
  --input os \
  --set candidate_commit=<sha> --set baseline_commit=<sha>
```

With `--input os` the launcher types the keys through the system: do not touch
the machine during the run. On Linux the user needs write access to
`/dev/uinput`.

The report goes to `target/bench/report.json`; a summary goes to standard
output. Exit status: 0 when every metric was measured and is within its limit,
1 when a metric failed or is above its limit, 2 for a usage or setup error.

Measure the program in the unpacked archive, as above: only there it has the
settings and the bundled plugins that users get. A missing one, a `pleat.toml` that is not the one of the package, or a warning
in the log of Pleat in any run, is not gate evidence. The harness does not pass on the
`PLEAT_` variables of its own environment. With a program that is not
in `--distribution`, the harness starts it with the default settings and no
plugins, and the report is not gate evidence.

Options: `--only <groups>` (`size,startup,idle,keystrokes,render,scroll,open`),
`--distribution <dir>` and `--archive <file>` for the distribution sizes,
`--set <field>=<value>` for a manifest field that cannot be detected,
`--fixtures <dir>`, `--out <file>`, `--quick` (short values for testing the
harness, never gate evidence), `--input program|os` (who types the
keystrokes; see the editor's hooks below), `--no-session-check` (see Windows
session state). `--help` lists them all.

## Compare with the baseline

For each release candidate and each pull request with the label `perf` (R-042),
measure the candidate twice on the reference machine, one run after the other,
each with its own `--out <file>`.
Then compare both reports with the one of the accepted baseline:

```sh
target/release/pleat-bench --compare <baseline> <first run> <second run>
```

It flags each gated metric that is more than 5 % worse in both runs. Idle CPU
must also be more than 0.1 percentage points above the baseline. Exit status: 0
without a regression, 1 with one, 2 when the reports cannot be compared: one is
not gate evidence, they are of different commits, or the machine, the system, the
driver, the toolchain, the protocol, the cache eviction or the fixtures have
changed since the baseline. A condition that a report has as `unavailable` is
not comparable: give it with `--set`.

A flagged metric needs an entry in [perf-exceptions.md](perf-exceptions.md) and
the owner's approval. CI has no reference machine, so run its check by hand for
each flagged metric. The pull request does not merge while it fails:

```sh
export GH_TOKEN=$(gh auth token) GITHUB_REPOSITORY=daniel-kindl/pleat
git diff origin/main HEAD -- docs/perf-exceptions.md |
  scripts/perf-exception.sh check <number> <metric> <owner> <head sha> <author>
```

## Test the harness

To check the harness itself against the test target:

```sh
cargo build --release --locked -p pleat-bench
target/release/pleat-bench --app target/release/pleat-bench-target --quick --evict none
```

## The editor's benchmark hooks

`pleat` itself is a benchmark program: when `PLEAT_BENCH_EVENTS` is set, it
runs the mode the launcher asks for and writes the events below (plan
increment 4d, `crates/pleat/src/bench.rs`). In `keystrokes`, `render` and `scroll` it
opens the fixture at startup.

- Presentation times come from the GPUI fork (see
  [dependencies.md](dependencies.md)): Wayland `wp_presentation` feedback and
  DXGI frame statistics on Windows. X11 has none, so on X11 pleat refuses the
  benchmark with exit status 2.
- `keystrokes` with `--input program` (the default) types `x` in the
  process: it dispatches the key to the window and takes the input time just
  before. The OS and compositor input path is not in the latency, so a report
  from it is not gate evidence. On Windows it also skips the drawing right after
  an input message, so its latency there is higher than that of a real key.
- `keystrokes` with `--input os`: the launcher types X through the OS
  (uinput on Linux, `SendInput` on Windows), one key after the previous one
  is presented, and takes the input time right before it hands the key to the
  OS, on the monotonic clock both processes share (`CLOCK_MONOTONIC`, QPC).
  pleat writes `armed` when its window has the keyboard focus and
  `keystroke present_mono_ns=<t>` for each key; the launcher subtracts. The
  keys go to whatever window has the focus: pleat exits 2 when it loses it,
  and the launcher stops at the first key without an event (5 s). Do not
  touch the machine during the run. On Linux the user needs write access to
  `/dev/uinput` (Bazzite grants it to the seat user). Headless Weston reads no
  uinput device, so CI uses `--input program`.
- `render` is `keystrokes` while a renderer that takes 500 ms on the worker pool
  begins again with each character (AC-036, `crates/pleat/src/synthetic.rs`).
- `scroll` scrolls three lines each drawn frame and wraps to the top at the
  end; `open` opens the fixture through the same path as Ctrl+O.

`scripts/bench-hooks.sh <pleat> <pleat-bench>` checks the hooks with the quick
protocol: every metric of the startup, idle, keystrokes, render, scroll and open groups
must get a value; a value above its limit does not fail it. On X11 it checks
the refusal instead. It needs the fixtures in `target/fixtures` of the working
folder and `python3`. CI runs it on Weston and Xvfb:

```sh
scripts/display-check.sh weston scripts/bench-hooks.sh target/release/pleat target/release/pleat-bench
```

## Cache eviction for cold runs

Cold startup and the 100 MB open evict the file cache before each run.

- Linux: `vmtouch -e` on the program's directory and the fixture (the
  default). Install `vmtouch` first, for example `brew install vmtouch`.
- Windows: RAMMap "Empty Standby List", which clears the whole standby list.
  Run the harness as administrator with
  `--evict-command "RAMMap64.exe -accepteula -Es"`; RAMMap is from
  Sysinternals and is not bundled.
- `--evict none` skips eviction. The cold runs are then warm, and the report
  says it is not gate evidence.

The manifest records the method.

## Windows session state

On Windows, a locked session, a display that is off, or Modern Standby
changes startup and idle CPU. On the owner's notebook (2026-12-16 and
2026-12-17), turning the display off put the machine into Modern Standby and
locked the session. Once, the harness and the measured program stopped until
the machine resumed; another time they kept running. Other machines can
behave differently. The harness therefore watches the session from before the first
run until after the last, with a PowerShell process and a small C# helper
that PowerShell compiles. The watch fails when:

- the session of the harness is locked at any poll (every 250 ms);
- the session display is off at the start or turns off at any time
  (`GUID_SESSION_DISPLAY_STATUS`; dimmed counts as on);
- the System log has a Modern Standby entry (Kernel-Power event 506) after
  the start, by record number, so a clock change does not hide one;
- more than 1 s passes from the start of one lock read to the end of the
  next: the machine was suspended or the watcher stalled, and a lock in the
  gap could be missed, so the run is rejected;
- the state cannot be read, the System log lost records since the start, or
  the watcher fails.

Then the harness stops with exit status 2 and writes no report; after the
runs, it discards their measurements. Open the lid, unlock, keep the display
on, and run again. The error lists the watcher counts, so each detector can be
checked. The manifest records the state in `session_state`. A final poll runs
after the last run; a lock shorter than one poll (250 ms) can be missed.

`--no-session-check` skips the check, for machines without a desktop session
such as CI runners. The report is then not gate evidence, on any platform.
Linux runs are not checked: by default `session_state` is `not applicable`
and does not affect gate evidence.

## What is measured

| Metric | How | Gate |
| --- | --- | --- |
| `cold_startup_p95` | process creation to the `ready` event, 20 runs, cache evicted before each | ≤ 300 ms |
| `cold_startup_median`, `warm_startup_p95`, `warm_startup_median` | the same; warm runs without eviction | reported |
| `idle_memory_max` | from 10 s after `ready`, one sample per second for 30 s; Linux PSS of the process tree, Windows private working set; maximum | ≤ 60 MB |
| `idle_rss_max` | the same samples, RSS (Windows working set) | reported |
| `idle_cpu` | CPU time of the process tree over 60 s, after 30 s settling, as a percentage of one logical core | ≤ 0.5% |
| `core_binary_size` | size of the program file | ≤ 20 MB |
| `distribution_size` | total bytes under `--distribution` | ≤ 50 MB |
| `distribution_archive_size` | size of `--archive` | reported |
| `keystroke_to_display_p95` | `keystroke` events of 1,000 keystrokes into the 10,000-line fixture | ≤ one refresh + 6 ms, at least 16 ms |
| `keystroke_during_render_p95` | the same in `render` mode | the same |
| `scroll_frame_time_p95` | differences of `frame` times over 30 s of scrolling through the 100,000-line fixture | ≤ 16.7 ms |
| `open_100mb_p95` | `open` viewport time of 20 cold opens of the 100 MB fixture | ≤ 1000 ms |
| `open_100mb_full_load_p95` | `open` full-load time of the same runs | reported |

The limit of a keystroke comes from `display_mode` in the manifest, to 0.1 ms: 22.7 ms
at 60 Hz, and 16 ms at 100 Hz and more (spec D-019). With several displays the fastest
counts. If the rate of one is unknown, the limit is 16 ms. On Windows the
harness reads one mode for each graphics adapter, so connect only the display
that you measure.

MB is 1,000,000 bytes. p95 uses the nearest-rank method: the value at index
`ceil(0.95 × n) − 1` of the sorted samples, the 19th of 20 runs.

A run fails when it times out, misses events, or the program exits before
the launcher kills it, even after `done` (the launcher checks again 200 ms
after `done`). One failed run fails its metric:
the metric has no value, not a value from the other runs. A scroll run also
fails when its frames span less than 95% of the requested time. After each
run the launcher kills the program and all its descendants, also when the
program has already exited: on Linux the program runs in its own process
group, and Windows keeps the parent process ID of orphans. Because Windows
reuses process IDs, a process counts as a child (for killing and for the
memory and CPU samples) only if it was created after its parent and after
the launch.

Idle CPU counts the CPU time of the whole process tree. On Linux the time of
exited, reaped children stays in their parent's total. Windows has no such
total, so a process that leaves the tree during the CPU window fails the run,
and a child that starts and exits between the two CPU samples is not counted.
Pleat runs as one process (spec R-047; native plugins are in-process, C-002),
so this limit matters only for programs with child processes.

Windows reads memory and CPU through PowerShell (`Get-CimInstance`), so each
sample takes about a second; the report records the sample count.

## Gate evidence

A report is gate evidence (`gate_evidence: true`) only with the protocol
values, real cache eviction, the `pleat` binary, every metric group, every
gated metric measured (so `--distribution` is needed), both commits set, the
Windows session state checked and no failed metric. Otherwise `not_gate_evidence_reasons` says why. The reference
machine and the gating rules are in spec §5 and R-041.

## Environment manifest

Detected on Linux from `/etc/os-release`, `/proc`, `lspci`, `vulkaninfo`,
`kscreen-doctor`, `powerprofilesctl` or `tuned-adm`, and the session
variables; on Windows from `Get-CimInstance` and `powercfg`. A field that
cannot be detected is `unavailable`; set it with `--set`. The candidate and
baseline commits always come from `--set`, because the harness does not know
which build it measures. `session_state` is detected and cannot be set.
Fixture hashes are checked against the fixture
manifest before any run.

## Event file format `pleat-bench-events v1`

The launcher sets these variables for the measured program:

| Variable | Value |
| --- | --- |
| `PLEAT_BENCH_EVENTS` | path of the event file to write |
| `PLEAT_BENCH_MODE` | `idle`, `keystrokes`, `render`, `scroll` or `open` |
| `PLEAT_BENCH_FIXTURE` | fixture path for `keystrokes`, `render`, `scroll` and `open` |
| `PLEAT_BENCH_COUNT` | keystroke count for `keystrokes` and `render` |
| `PLEAT_BENCH_DURATION_MS` | scrolling time for `scroll` |
| `PLEAT_BENCH_INPUT` | `program` or `os`: who types the keystrokes |

The program writes the header line `pleat-bench-events v1`, then one event per
line and flushes after each line. An event is a kind, then `name=value` fields
separated by single spaces; each value is an unsigned decimal integer. A line
is read only when its LF is written. Times are nanoseconds.

| Event | When |
| --- | --- |
| `ready wall_ns=<t>` | the first presented frame that accepts input; `t` from the wall clock (`SystemTime` since the Unix epoch), the only clock the launcher and the program share |
| `keystroke latency_ns=<d>` | per keystroke with `PLEAT_BENCH_INPUT=program`: input-event timestamp to presentation of the frame that shows the character |
| `armed` | with `PLEAT_BENCH_INPUT=os`: the window has the keyboard focus; the launcher types only after it |
| `keystroke present_mono_ns=<t>` | per keystroke with `PLEAT_BENCH_INPUT=os`: presentation of the frame that shows the character, on the shared monotonic clock |
| `frame present_ns=<t>` | per frame while scrolling: presentation time on the program's monotonic clock |
| `open viewport_ns=<d> full_ns=<d>` | open command to the first presented, editable viewport, and to the end of the full load |
| `done` | the mode is complete |

In `idle` mode the program writes `ready` and waits. In every mode the
program keeps running until the launcher kills it; exiting on its own is a
failed run. The editor writes these events through its benchmark
hooks (plan increment 4d) with `EventWriter` from the `pleat-instrument` crate,
which also defines the format; the test target uses the same writer. The writer
takes program times as `Instant`s (QPC on Windows, `CLOCK_MONOTONIC` on Linux)
and refuses an event time before the time it is measured from.

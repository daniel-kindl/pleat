# Plan: Pleat first release

Issue: none
Specification: [spec.md](spec.md) 0.3.6, APPROVED (requirement text @ 85206a5).
Repository state: increments 1 to 11 are merged. Open: 12 to 15.
Status: reviewed by Astra, Neon and Claude for spec 0.3.3; spec 0.3.3 approved by the owner 2026-12-15; spec 0.3.4 (D-017, the R-048 gate disposition) and 0.3.5 (D-018, Unicode 18 grapheme test data for AC-008) approved by the owner 2026-12-21; the decision of spec 0.3.6 (D-019, the keystroke ceiling follows the refresh rate) was given to the agent by the owner 2026-12-30. A plan does not authorize implementation; each increment starts on the owner's instruction.

## Goal

Deliver the first release: every [Initial] and [Foundation] acceptance criterion passes with recorded evidence (spec §8). Phase A proves feasibility (R-048) and fixes the plugin ABI (R-021) before feature work. Phases B to E are outlined; their details are written after the feasibility report, because the report can change budgets, platforms or scope (spec R-048).

## Acceptance criteria

The 45 [Initial] and [Foundation] ACs of the spec, mapped to increments in "AC map" below. Each increment updates `docs/evidence.md` for the ACs it checks.

## Out of scope

- [Vision] requirements: R-007, R-010b, R-024b, R-032b, R-034, R-037, R-038b, R-039b.
- Releasing, publishing, tagging and production deploys (owner only).
- Any requirement change. A change goes through a new spec revision and owner approval.

## Risks and open questions

- GPUI feasibility (AR-002): idle memory ≤ 60 MB, binary ≤ 20 MB, startup ≤ 300 ms, bidi caret and IME may fail. Increment 5 measures; a miss stops Phase B work until the owner records a disposition in the spec.
- Presentation timestamps: the spec measures keystroke-to-display with Wayland presentation-time and DXGI frame statistics. GPUI 0.3.0 does not expose either (no `wp_presentation` binding; the D3D11 swap chain is private). Owner decision (2026-12-15): option (a). Increment 4d carries a small GPUI patch as a dependency pinned to a commit of a fork under the owner's GitHub account, with one `allow-git` entry for that fork in `deny.toml` (approved), and offers the patch upstream. The same fork also carries the Vulkan-only renderer patch (see the GPUI probe below). When upstream GPUI exposes the timestamps, the timestamp patch is dropped; the fork and its `allow-git` entry are removed only when upstream covers every patch the fork carries.
- GPUI 0.3.0 probe (2026-12-15): a throwaway window with 40 lines of text, built in a Fedora 45 container and measured with `pleat-bench --only size,startup,idle --evict none` on the reference machine's Bazzite (RX 7600, Mesa 26.3). Windows results follow below. Not gate evidence: no cache eviction, so the startup runs are warm, and the program is not the pleat binary.
  - Default release profile (`opt-level` 3, fat LTO, strip): binary 22.1 MB (FAIL, max 20), startup p95 164 ms warm, idle PSS 79.2 MB (FAIL, max 60), idle CPU 0 %.
  - `panic = "abort"` with `opt-level = "s"`: binary 14.9 MB, idle PSS 75.3 MB; with `opt-level = "z"`: binary 13.9 MB. Startup unchanged. `panic = "abort"` removes `catch_unwind` recovery in release builds; R-040's panic hook still runs.
  - Idle PSS is mostly system GPU libraries: RADV links `libLLVM` (about 28 MB PSS), and GPUI's Linux renderer also asks wgpu for the GL backend, which loads EGL and `libgallium` (about 8 MB). Requesting only Vulkan in `gpui_renderer_wgpu` (a 4-line patch), on top of `opt-level = "z"` and `panic = "abort"`, gave 54.5 MB: 5.5 MB under the ceiling before any editor code.
  - `cargo deny` with this repository's `deny.toml` rejects 3 MPL-2.0 crates, because `deny.toml` sets no `[graph] targets` and so checks every platform: `cbindgen` (Apple only), `dwrote` (Windows DirectWrite under `zed-font-kit`; the Windows backend does not use it, but see the Wasmi probe below: `targets` alone does not drop it) and `option-ext` (in the Linux build, through `zed-font-kit` and `dirs`).
  - Windows (2026-12-15, the owner's Windows 11 notebook: Windows 11 Pro build 26300, AMD Radeon integrated graphics, on AC, Balanced plan; same probe and command; GPUI uses its D3D11 renderer there). Default profile: binary 9.9 MB, startup p95 255–260 ms warm (median 245 ms) in 3 runs (2 dynamic, 1 static CRT), idle private working set 8.5 MB (working set 39.5 MB), idle CPU under 0.1 %. `opt-level = "z"` with `panic = "abort"`: 5.8 MB, same startup; one of its two runs had a p95 of 311 ms (FAIL) in the series the harness labels cold (warm here, without eviction); its warm series in the same run was 257 ms, and the other run 257 ms. Built outside this repository, the probe linked `VCRUNTIME140.dll`, which R-003 forbids; with `-C target-feature=+crt-static`, which `.cargo/config.toml` already sets for Windows builds in this repository, it links only DLLs of a default Windows install, at 10.1 MB and the same startup. Startup is the tight Windows metric: about 40 ms under the 300 ms ceiling before any editor code, and these runs were warm. Correction: the display and lock state during these runs was not checked, and later runs the same day ran with the lid closed (Modern Standby); the unlocked rerun under the Wasmi probe below supersedes this bullet's idle CPU figure.
  - Decided (owner, 2026-12-15): release profile `opt-level = "s"` and `panic = "abort"` (`"z"` saves 1 MB but usually costs speed; if 4d shows keystroke or scroll latency suffering, hot crates such as the kernel and text layout go back to `opt-level = 3` through profile overrides); `deny.toml` `[graph] targets` = `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc` (add a target when it is built); `option-ext` as a crate-scoped `[[licenses.exceptions]]` entry recorded in `docs/dependencies.md` (MPL-2.0 is per file; the unmodified crate ships with its notice), so the allowlist stays strict; the Vulkan-only patch goes into the GPUI fork in 4d, with the presentation-timestamp patch, and is offered upstream as an option. It drops GPUI's GL fallback on Linux, which R-003 does not need (it requires Vulkan 1.3). The fork is removed only when upstream covers every patch it carries. 4a does not gate idle memory; increment 5 does.
- Wasmi probe (2026-12-15): the GPUI probe with the decided profile and the Vulkan-only patch, plus Wasmi 2.0.6 (`default-features = false`, features `stable`, `std`, `validate`, `auto-dispatch`; no `wat`) instantiating a 37-byte module and calling an exported function at startup. Not gate evidence, as above.
  - Linux, same session and machine as above: base 14.85 MB, with Wasmi 15.71 MB (+0.86 MB); idle PSS 39.2 MB and 39.6 MB (+0.4 MB); startup p95 warm 204 ms and 202 ms, medians 195 ms both; idle CPU 0 %. The module returned the expected value.
  - Windows, the notebook as above (on AC), with `+crt-static`, unlocked with the display on and the probe window in front (a first series ran with the lid closed and is discarded): base 6.40 MB, with Wasmi 7.12 MB (+0.72 MB, +11 %); startup (all series warm, no eviction) medians 224.5–226.7 ms in all three runs; p95 of the series the harness labels cold 230 and 263 ms (base) and 239 ms (Wasmi), of the warm series 256 ms (both base) and 250 ms (Wasmi), so neither shows a Wasmi cost; idle private working set 9.2–9.5 MB (base) and 9.6 MB; idle CPU 1.1–1.3 % in every run (FAIL, max 0.5 %), Wasmi or not. The module returned the expected value, and the binary links no new DLLs.
  - Windows idle CPU fails without any editor code: the GPUI probe uses 1.1–1.3 % of one core while idle with the display on (under 0.2 % with the lid closed). The cause is not measured yet; GPUI's Windows backend runs its own vsync thread. 4a measures idle CPU on Windows with the display on, finds the cause, and if it is GPUI, the fix joins the GPUI fork's patches; a miss at increment 5 stops Phase B as AR-002 says. 4a measurement (2026-12-19, the notebook, build 26300, on AC, session unlocked; the display reported active, not confirmed by sight): the 4a window idle on a small file uses 1.25 % of one core (FAIL, max 0.5 %), private working set 7.9 MB, as the bare probe did. The cause is not found yet; it stays open for 4d, whose GPUI fork would carry the fix. 4d quick runs (2026-12-20, same notebook) gave 0.00–2.51 %; the cause is still open and the reference measurement belongs to increment 5.
  - Windows measurements need an unlocked session, the display on and the lid open: with the lid closed, idle CPU and startup differ. Each Windows run checks and records that state: `pleat-bench` watches the session over the runs and stops when it is locked, the display turns off or the machine is suspended (added ahead of 4d; [benchmark.md](benchmark.md), "Windows session state").
  - In the probe the binary grows by 5.8 % (Linux) and 11.2 % (Windows). Increment 4c's growth over its baseline is not known yet, but it will likely exceed 5 %; then it needs a `docs/perf-exceptions.md` row and the owner's approval (see the size gate below).
  - Idle PSS depends on what else runs: the earlier Vulkan-only build (`opt-level = "z"`) measured 54.5 MB, this one (`"s"`, 0.9 MB larger) 39.2 MB. These runs cannot isolate the effect of the profile. A plausible contributor is page sharing: PSS divides shared pages among the processes that map them, and here 13 processes mapped `libLLVM` (8.5 MB PSS, 24 MB RSS). Compare idle memory only within one session, and record the GPU processes running with each gate measurement.
  - Wasmi 2.0.3, 2.0.4 and 2.0.5 do not compile on Rust 1.100.1 (`cannot find value branch_i32_eq_sz in module exec`, in the tail-call dispatch code, debug and release, default features too); 2.0.0–2.0.2 are yanked. 2.0.6 (released 2026-12-11, eligible 2026-12-25) compiles. 4c therefore needs 2.0.6 or later. The owner approved a 14-day rule exception for 2.0.6 (2026-12-18), so the Wasmi core of 4c (the `pleat-plugins` crate with the runtime trait, the sample plugin and its tests) is built ahead of 4a; the plugin command in the window, the smoke check and the checklist item wait for 4a.
  - `cargo deny` with `[graph] targets` = Linux and Windows still rejects `dwrote`: cargo-deny merges the targets into one graph, and `zed-font-kit`, built for Linux, declares `dwrote` under `cfg(target_family = "windows")`. Checked one target at a time, Linux rejects only `option-ext` and Windows nothing. 4a therefore adds a crate-scoped exception for `dwrote` too, like `option-ext`, recorded in `docs/dependencies.md` (approved, owner, 2026-12-15). Wasmi adds no license findings (MIT or Apache-2.0).
- Dependency versions: initial selection takes the newest release that is at least 14 days old (the Renovate delay), unless the owner approves an exception. Target gpui 0.3.0 with gpui_platform 0.3.0 (released 2026-12-09, eligible 2026-12-23); do not fall back to 0.2.2, whose renderer and API differ. Increments 1, 2, 3 and 6 come first, so 4 starts no earlier than 2026-12-23. The owner approved a 14-day rule exception for gpui and gpui_platform 0.3.0 and their same-release crates (2026-12-19), so 4a starts on that day; the other new transitive crates are held at releases at least 14 days old ([dependencies.md](dependencies.md)). Wasmi: newest 2.0.x eligible at the start of 4c. `cargo deny` re-verifies licenses.
- Size gate: each of 4a–4d can grow the binary by more than 5% (4a adds GPUI, 4c adds Wasmi). Such a pull request needs a `docs/perf-exceptions.md` row and the owner's approval (an approving review of the head commit, or the `perf-exception approved <head-sha>` comment when the owner is the author). Above 20 MB the gate fails without waiver. Then that pull request stays unmerged, the remaining 4-increments stack on its branch (each also unmerged), increment 5 measures the combined candidate head and records the size FAIL with all other checks, and the owner decides. Nothing above 20 MB merges without a spec disposition.
- Unsafe code: the workspace forbids `unsafe`. Phase A avoids it: the harness reads Windows private working set from `Get-CimInstance Win32_PerfFormattedData_PerfProc_Process` filtered by process ID (`WorkingSetPrivate`), which avoids localized counter names and Win32 calls. The native plugin adapter (increment 9) will need a crate-level exception, recorded in that increment.
- Windows: GitHub-hosted runners are Windows Server images. They run the smoke suite on every pull request as extra coverage, not Windows 11 evidence. Windows 11 evidence comes from the owner's Windows 11 notebook (spec 0.3.3, AC-003), run locally; its build must be 24H2 (26100) or later and is recorded. No self-hosted runner (owner decision, 2026-12-15).
- Linux CI needs GPUI's system packages (Vulkan, Wayland, X11, xkbcommon, fontconfig, freetype) and headless displays (Xvfb, headless Weston, Mesa lavapipe). Headless Weston has no virtual keyboard by default, so CI drives input through an in-process test driver; real OS input paths (IME, OS key events) are checked manually.
- Linux OS-level key injection on the reference machine uses `/dev/uinput`. On Bazzite the seat user can already write it: `60-steam-input.rules` tags it `uaccess` (checked 2026-12-20), so no rule is needed; the ACL follows the active seat session, so the run checks it again. Typing into the live session still needs the owner's OK and an untouched machine.
- Test machines (D-016, no VMs): this reference machine (Bazzite and its Windows dual boot; the Windows build is recorded and must be 24H2 or later, or the owner updates it) and the owner's Windows 11 notebook, provided later. Ubuntu 22.04, 24.04 and Fedora 45 get automated CI evidence only. Windows 10 is best-effort and untested.
- No open questions on the spec.

## Phase A: feasibility and contracts

Logical dependencies: 1, 2, 3 and 6 have none; 4a depends on 3; 4b, 4c and 4d depend on 4a, and 4d also on 1 and 2; 5 depends on 1, 2 and all of 4. Shared files: 1, 2, 3 and 4 edit `Cargo.lock` and `docs/dependencies.md`; 4a–4d share `crates/pleat` and possibly `docs/perf-exceptions.md`; 4 and 6 edit `.github/workflows/ci.yml`. Those pull requests merge one at a time and rebase on each other. 6 does not touch `Cargo.lock` or `docs/dependencies.md`. 4b, 4c and 4d can be developed in parallel but merge in order.

The smoke suite grows with each increment: 4a adds launch, type, scroll, save, close; 4b adds clipboard, resize and bidi caret checks; 4c adds the plugin command. Each increment's verification runs the suite as it stands after that increment. The full functional checklist ([feasibility-checklist.md](feasibility-checklist.md), written ahead of 4b; 4b completes items 1–9, 4c item 10) lists every R-048 item (window, text rendering, real OS keyboard input, Japanese IME commit and cancel, bidi layout and caret, clipboard, resize, native file dialog, clean shutdown, the Wasmi sample plugin), done by hand; 4b runs it without the plugin item, 4c runs that item, and increment 5 runs it complete.

### 1. Deterministic fixture generator (`fixtures-v1`)
Depends on: none
Tests first: same seed and version give byte-identical output (SHA-256 asserted for small fixtures); line count and line length match the request; generated text is valid UTF-8 LF.
Work: crate `crates/pleat-fixtures` (binary; `publish.workspace = true`, `[lints] workspace = true`) that generates the protocol fixtures: 100,000,000-byte UTF-8 LF file with 100-byte lines; 10,000-line and 100,000-line text files. Output under `target/fixtures/`; never committed. Writes a manifest of fixture hashes.
Verification: `cargo test -p pleat-fixtures`; generate twice and compare hashes.
Needs OK: none
Done when: one command regenerates every protocol fixture with stable hashes.

### 2. Benchmark harness and environment manifest
Depends on: none
Tests first: statistics on fixed samples (median, p95, frame-time p95, CPU percent of one logical core, maximum of idle memory samples); manifest serialization round trip; Linux PSS parsing from a sample `smaps_rollup`; Windows counter output parsing from a sample; runs against the test target below: missing events, premature exit and timeout each produce a failed run, not a number.
Work: crate `crates/pleat-bench` with a launcher binary and a test-target binary (`pleat-bench-target`) that writes deterministic instrumentation events and stays alive for a requested time. The launcher measures, per the spec's benchmark protocol: cold startup from process creation in the launcher to the "input-ready frame" event, 20 runs, p95 gated, file-cache eviction via `vmtouch -e` on Linux and a documented RAMMap step on Windows; warm startup reported; idle memory 10 s after ready, sampled for 30 s, maximum gated (Linux PSS of the process tree, Windows private working set via performance counters, RSS reported); idle CPU after 30 s settling over 60 s; binary and distribution size; runner modes that drive the app's benchmark hooks (increment 4d) for 1,000 keystrokes into the 10,000-line fixture, 30 s of scrolling through the 100,000-line fixture and 20 cold opens of the 100 MB fixture with full-load time reported. Defines the instrumentation event file format (named by an environment variable). Writes a report with the environment manifest (OS build, kernel, GPU, driver, compositor, power profile, display mode, toolchain, candidate and baseline commits, fixture hashes).
Verification: tests pass in CI on Linux and Windows; the launcher produces a report against the test target on both.
Needs OK: none
Done when: one command produces a protocol report against the test target on Linux and on Windows.

### 3. Kernel slice
Depends on: none
Tests first: headless tests for insert, delete, replace, caret movement by grapheme, single selection, undo/redo; property test against a `String` model (small seed count here; full R-006 suite in increment 7).
Work: crate `crates/pleat-kernel`: a Ropey buffer with revision numbers, single caret and selection, grapheme navigation, simple undo. No GPUI dependency. This is the real kernel's start, kept minimal.
Verification: `cargo test -p pleat-kernel`; `cargo tree -p pleat-kernel` shows no `gpui`.
Needs OK: none
Done when: the tests pass and the crate has no UI dependency.

### 4a. Window over the kernel
Depends on: 3
Tests first: automated smoke test through an in-process test driver: launch with a file argument, type a fixed string, scroll, save, close, compare the file bytes; runs under Xvfb, headless Weston and WARP.
Work: in `crates/pleat`, add gpui and gpui_platform (see Risks); apply the probe decisions in Risks (release profile, `deny.toml` targets, the `option-ext` and `dwrote` exceptions); a window with a text view over the kernel slice; open by command-line path; typing, caret, selection, scrolling, save. CI: install GPUI system packages; build once on ubuntu-22.04; run the smoke suite with that binary on ubuntu-22.04 (Xvfb and headless Weston), ubuntu-24.04 (Xvfb and headless Weston), a Fedora 45 container and a Bazzite 45 container (headless Weston each; the Bazzite image is a multi-GB desktop image, so check runner disk space and Weston availability when wiring it); and on the GitHub Windows runner.
Verification: smoke suite green on every CI environment; `scripts/check-linkage.sh` passes; size gate passes, with an exception entry if above 5%, or the stacking rule in Risks applies above 20 MB.
Needs OK: owner approval of a size exception if the gate flags.
Done when: the smoke suite passes in CI on all listed environments.
Headless Weston (owner decision, 2026-12-19): Weston's headless backend (9.0 on Ubuntu 22.04, 15.0 on Fedora 45) offers no `wl_seat`, and GPUI 0.3.0 panics at startup without one. "Headless Weston" therefore means Weston with its x11 backend on Xvfb, on a machine without a display: a real Weston compositor that offers a seat. `scripts/display-check.sh` starts it so. A GPUI patch for compositors without a seat can be offered upstream later.

### 4b. Platform text input and integration
Depends on: 4a
Tests first: automated where headless CI allows, added to the smoke suite (cumulative, see above): clipboard copy/paste round trip, window resize keeps caret and text, bidi fixtures (Arabic/Latin, Hebrew/Latin) give the expected visual caret positions through the test driver.
Work: IME composition, bidi display and caret, clipboard, resize, open/save via the native file dialog, clean shutdown. Complete items 1–9 of the full functional checklist ([feasibility-checklist.md](feasibility-checklist.md), written ahead of 4b) with the prototype's key bindings and the bidi caret model.
Verification: smoke suite green in CI; the checklist, without the plugin item, run once on Bazzite.
Needs OK: owner approval of a size exception if the gate flags.
Done when: the smoke suite includes these checks and the checklist has one recorded run.
Findings (2026-12-20):
- Bidi: GPUI 0.3.0 shapes bidirectional text in visual order on both platforms (cosmic-text on Linux, DirectWrite on Windows), but its `x_for_index` and `closest_index_for_x` assume glyphs in byte order. The caret, clicks and selection use pleat's own model over the shaped glyphs (`crates/pleat/src/caret.rs`, recorded in checklist item 5). The paragraph direction differs: cosmic-text takes it from the first strong character, DirectWrite lays every paragraph out left to right. Pleat shapes a right-to-left line inside a right-to-left embedding (U+202B … U+202C), which gives the same visual order on both, and aligns it to the right. Not an isolate (U+2067 … U+2069): GPUI's DirectWrite path ignores it (probe on the notebook). No GPUI patch needed.
- Clipboard in the smoke suite: a Wayland client may take the clipboard only with the serial of a real key or pointer press, which injected keys lack, and the compositor offers the clipboard only to the window with keyboard focus. On headless Weston, `xdotool` clicks Weston's window on Xvfb once, which Weston passes on as a real pointer press; then copy, cut and paste run there too. GPUI reads its own copy back without the Wayland pipe, so pasting from another application is checked on X11 (`xclip`), on Windows, and on a desktop Wayland session whose compositor offers a data-control protocol (`wl-copy`; KWin on the Bazzite reference machine, checked 2026-12-20). Headless Weston offers none, so there the suite prints `not checked` for it, and checklist item 6 covers it by hand. The R-048 smoke item names the clipboard on every R-003 environment: whether the Wayland part of that is met this way is the owner's call.
- Native file dialog: open (Ctrl+O) and save as (Ctrl+Shift+S) use GPUI's platform prompts (the XDG desktop portal on Linux). Headless environments have no portal, so only checklist item 8 covers them; a failed dialog shows in the status line.
- IME: the 4a input handler already takes composition; the preedit is underlined. Only checklist item 4 covers it. The reference machine has IBus with Anthy, not Mozc, which item 4 names.

### 4c. Wasmi sample plugin execution
Depends on: 4a; its checklist run needs the checklist from 4b
Tests first: a failing test that loads the sample module, invokes its command on the text "abc" with the selection covering it, and asserts the buffer becomes "ABC"; a test that a module with a trap leaves the buffer unchanged.
Work: Wasmi behind a minimal internal trait, engine created lazily; a sample module written in WAT, compiled to a `.wasm` file by a build or test helper (the `wat` crate as a build- or dev-dependency, so the release binary carries no WAT parser and no extra Rust target is needed); a throwaway prototype interface, marked unstable, replaced by ABI v1 in increment 9; a command in the prototype that runs the plugin on the selection. Fill in checklist item 10 (gesture, placement of the sample `.wasm`, expected results without a selection and on non-ASCII text). CI passes the compiled sample `.wasm` with the binary to the jobs that run the ubuntu-22.04 build, so they need no Rust toolchain.
Verification: `cargo test` green; the smoke suite runs the plugin command; the checklist's plugin item run once on Bazzite.
Needs OK: owner approval of a size exception if the gate flags.
Done when: the prototype runs the sample plugin and the result is asserted.
Findings (2026-12-20): F5 runs the sample plugin on the selection. The prototype loads `uppercase.wasm` from the folder of its own binary on the first F5, and creates the Wasmi engine then (R-013); the `sample-wasm` example of `pleat-plugins` compiles it from the WAT, so `wat` stays a dev dependency. Without a selection, F5 changes nothing and says so in the status line; a missing or failing plugin leaves the text unchanged and names the cause. Wasmi adds 0.87 MB to the Linux binary (+5.7 %) and 0.72 MB to the Windows binary (+10.9 %), so the size gate flags 4c (Risks). No lever that keeps validation and the workspace profile brings it under 5 %: `opt-level = "z"` for the Wasmi crates saves 2 KB, the other dispatch modes save at most 19 KB at a slower interpreter, and dropping `std` grows it; instantiating without the `Linker` saves 6 KB and is kept. Validation (wasmparser, about 196 KB) stays, because plugins are untrusted.

### 4d. Instrumentation and benchmark hooks
Depends on: 4a, 1, 2
Tests first: with the harness's event format, the app writes process-start, input-ready-frame, per-keystroke input and presentation timestamps, frame times, and timed-open events (open start, first editable viewport, full load); a test run through the harness under headless Weston in Linux CI produces a complete event file.
Work: the presentation-timestamp mechanism chosen by the owner (see Risks), and the Vulkan-only renderer patch in the same GPUI fork (see the probe in Risks); if the keystroke or scroll latency of the reference run suffers from `opt-level = "s"`, set `opt-level = 3` for the hot crates with `[profile.release.package.<crate>]` overrides; input timestamps from a monotonic high-resolution clock (QPC on Windows); benchmark hooks for scripted keystrokes (OS-level injection on the reference machine: uinput on Linux, SendInput on Windows), programmatic scrolling and timed file open.
Verification: harness reports from the prototype on Linux CI (functional, not gated) and one local run on Bazzite.
Needs OK: creating the GPUI fork under the owner's account (decision (a) is approved); `/dev/uinput` access on Bazzite (granted by `uaccess`, see Risks); the OS-level run on the live session; a size exception if the gate flags.
Done when: the harness produces a full protocol report from the prototype on Bazzite.
Built ahead of 4a (owner, 2026-12-18): the `pleat-instrument` crate with the event format, the launcher request parser and the event writer on the monotonic clock; `pleat-bench` and its test target use it. The hooks in the app and the presentation timestamps wait for 4a and the GPUI fork.
Findings (2026-12-20): pleat builds GPUI from the fork `daniel-kindl/gpui`, branch `pleat-0.3.0`, pinned by commit in the root `Cargo.toml` (`[patch.crates-io]`). The fork carries three patches on GPUI 0.3.0: the Vulkan-only renderer, a presentation feedback API (`Window::frames_drawn`, `Window::on_frame_presented`) with Wayland `wp_presentation` behind it, and DXGI frame statistics behind it on Windows. The feedback skips a Wayland draw that failed (its commit shows no new frame), and on Windows it dates the present by its own refresh, not the later refresh that DXGI samples. `ready` carries the presentation time, not the time the feedback arrived. X11 has no presentation feedback, so pleat refuses the benchmark there (exit 2). Weston reports presentation times on `CLOCK_MONOTONIC_RAW`; the fork converts them to `Instant`. Feedback works on headless Weston with lavapipe, so CI runs `scripts/bench-hooks.sh` on Weston (all metric groups get a value) and on Xvfb (the refusal); a check without the `keystroke` events fails it. The keystrokes are injected in the process: the hook dispatches each key to the window and takes the input time just before. That leaves out the OS and compositor input path, so no report from it is gate evidence: the harness says so in every report with the keystrokes group. OS-level injection (uinput on Linux, SendInput on Windows) is not built yet; it is the remaining 4d work, with the Bazzite reference run of the Done-when. Windows quick run on the notebook (functional, not gate evidence): every metric got a value; keystroke-to-display p95 is 47.8–48.6 ms in three runs at the final head (FAIL, max 16 ms; about three 60 Hz frames, cause not measured: DWM composition and the swap chain queue are candidates); idle CPU 0.63 %, 1.24 % and 2.51 % (FAIL, max 0.5 %); scroll frame time p95 16.65 ms. The binary grows 25 KB on Windows (7,394,304 bytes) and 45 KB on Linux (16,148,368 bytes), under the 5 % size gate. The size levers of `opt-level = 3` wait for the reference run, as decided.
OS-level input (2026-12-20, second pull request): `pleat-bench --input os` types X through uinput (Linux) or `SendInput` (Windows), each key after the previous one is presented, and takes the input time on the monotonic clock both processes share (`CLOCK_MONOTONIC`, QPC) right before it hands the key to the OS. pleat writes `armed` once its window has the keyboard focus, then `keystroke present_mono_ns` per key on the same clock, and exits 2 when it loses the focus, so the launcher stops typing. Only such a run can be gate evidence for keystroke latency; `--input program` stays the default and runs in CI, where headless Weston reads no uinput device. The FFI calls are in the `pleat-os` crate, the one exception to the workspace's `unsafe` ban (owner, 2026-12-20; AGENTS.md). Reference run (2026-12-20, owner's OK): `pleat-bench --input os` with the full protocol on the Bazzite reference machine (Ryzen 5 3600, RX 7600 on RADV, KDE Plasma Wayland, DP-1 at 1920x1080@144, tuned `balanced-bazzite`, vmtouch eviction), candidate 2bd9757, baseline a8548fe: gate evidence yes, every gated metric passes. Core binary 16.16 MB; distribution 16.16 MB (a folder with `pleat` and `uppercase.wasm`, as no packaged layout exists before increment 6; archive 6.94 MB as tar.gz); cold startup p95 214 ms (median 198); warm startup p95 183 ms; idle memory max 57.7 MB PSS (max 60 MB: 2.3 MB headroom); idle CPU 0.00 %; keystroke-to-display p95 6.68 ms; scroll frame time p95 6.95 ms; open of 100 MB p95 229 ms (full load 204 ms). The Done-when is met. The latency budgets hold at `opt-level = "s"`, so no `opt-level = 3` overrides. Idle memory is the tightest budget. Report: `target/bench/reference-2bd9757.json` on the reference machine, not committed.

### 5. Feasibility run and report (R-048 gate)
Depends on: 1, 2, 4a–4d
Tests first: none (measurement increment).
Work: functional checks per R-003 environment, each recorded with its OS build:

| Environment | Smoke suite | Full functional checklist |
| --- | --- | --- |
| Ubuntu 22.04 X11, Wayland | CI (Xvfb, headless Weston) | — (CI evidence only, spec R-048) |
| Ubuntu 24.04 X11, Wayland | CI (Xvfb, headless Weston) | — (CI evidence only) |
| Fedora 45 Wayland | CI container (headless Weston) | — (CI evidence only) |
| Bazzite 45 Wayland | CI container (headless Weston) and a local run on the reference machine | reference machine |
| Windows 11 24H2 or later | owner's Windows 11 notebook (local run); GitHub Windows Server runner as extra | owner's notebook and the reference machine dual boot (builds ≥ 26100 verified) |

Numeric gates with the prototype profile on both reference installations: startup, idle memory, binary size, idle CPU, keystroke p95, scrolling. If any 4-increment exceeded 20 MB, measure the combined unmerged candidate head (see Risks). Write `docs/feasibility-report.md` and update AC-048 in `docs/evidence.md`.
Verification: the report lists every check with PASS or FAIL, its environment manifest and build; no PASS without a recorded run.
Needs OK: owner runs or hosts the Windows dual-boot measurements and manual checklist, provides the Windows 11 notebook runs, and records a disposition in the spec for each FAIL. D-017 (spec 0.3.4) replaced the owner-run checks and the reference Windows measurement at the gate: see Done.
Done when: the report exists and either every check passes or the owner has recorded dispositions. Phase B starts only then.
Done (2026-12-21): the owner approved disposition D-017 (spec 0.3.4): agent runs and the notebook's numbers stand in at the gate, the Windows keystroke latency is to be optimized, and the manual runs and the reference Windows numbers move to the release gates. See [feasibility-report.md](feasibility-report.md).

### 6. Plugin ABI v1 document (R-021)
Depends on: none
Tests first: `include/pleat_abi.h` compiles as C11 with warnings as errors on Linux (gcc/clang `-std=c11 -Wall -Wextra -Werror`) and Windows (MSVC `/std:c11 /W4 /WX`); `_Static_assert` checks of struct sizes and field offsets; a small C program reads each golden payload in `docs/abi/golden/` and checks its fields.
Work: `docs/abi/v1.md`, `include/pleat_abi.h`, the WASM import/export list and golden payloads, covering R-021 in full: C calling convention for native; WASM core modules with linear-memory offsets and lengths; fixed-width integers; opaque handles; magic, ABI version and size at the start of every table and struct; `(pointer, length)` UTF-8 strings; the allocating side frees; no Rust types, GPUI types, unwinding or cross-allocator frees across the boundary; numeric status codes plus messages; binary records with batch variants for frequent operations and UTF-8 JSON for infrequent ones; threading, reentrancy, cancellation and maximum lengths per call; metadata sections `pleat.manifest.v1` and `.pleatmd` (`__TEXT,__pleatmd`); the R-014 capability names. CI job for the C checks.
Verification: C checks green in CI; independent review by two reviewers finds no blocking issue.
Needs OK: none for writing; the reviewed document is final before increment 9 starts.
Done when: the document, header, golden payloads and C checks are merged after independent review.

## Phase B: kernel and persistence (detail after increment 5)

### 7. Kernel complete (R-005, R-006)
Depends on: 5 (D-017 disposition approved)
Done when: 7a–7d are merged; AC-005 and AC-006 are PASS in `docs/evidence.md`.

The increment-3 kernel (`crates/pleat-kernel`) is a Ropey `Buffer` with one caret and selection, grapheme movement and simple undo. The editor uses `Buffer` and `Selection` only. Four slices, in this order; each is one pull request.

#### 7a. Buffer interface and the full property suite (R-006)
Depends on: none in 7
Tests first: the property suite of AC-006 as a contract test generic over a backend: 100 fixed seeds × 1,000 random operations (insert, delete, replace, set selection, caret moves, undo, redo) on mixed text (ASCII, combining marks, ZWJ emoji, Arabic, Hebrew, CRLF and LF); after every operation the text, the selection and the undo/redo state equal a `String`-based reference model. It runs on the rope backend first. A failing seed prints its seed and operation index.
Work: a `TextStorage` trait (read, slice, edit, line index, UTF-16 conversion) that `Buffer` holds instead of a Ropey `Rope`; the Ropey storage implements it. The `Buffer` API that the editor uses does not change, so `crates/pleat` needs no change.
Verification: `cargo test -p pleat-kernel` with the full suite; `cargo tree -p pleat-kernel` shows no `gpui`.
Needs OK: none.

#### 7b. Chunked backend (R-006)
Depends on: 7a
Tests first: the 7a suite, run on the chunked backend unchanged, plus tests at chunk boundaries (a grapheme or CRLF split across chunks, edits that empty or split a chunk).
Work: a second `TextStorage`: the text in a list of UTF-8 chunks of bounded size, each with its byte, line and UTF-16 counts. Not used by the editor; it proves the interface for later mapped and chunked large-file work (R-007 is [Vision]).
Verification: `cargo test -p pleat-kernel` runs the suite on both backends.
Needs OK: none.

#### 7c. Navigation and the clipboard port (R-005)
Depends on: 7a
Tests first: headless tests for character movement (one Unicode scalar value, so it can stop inside a grapheme such as `e` with U+0301, where grapheme movement does not), word movement (Unicode word boundaries, UAX #29), line start and end, line up and down with a remembered column, page up and down by a given row count, each with and without selection; copy, cut and paste through an in-memory clipboard that implements a `Clipboard` port; a byte-exact open/save round trip of each fixture through the kernel's own open and save (reading and writing files under a temporary directory, no GPUI).
Work: the movements in `Buffer`; headless `Buffer::open(path)` and `Buffer::save(path)` in the kernel for UTF-8 files (encodings, BOMs and atomic save follow in increment 8), and the editor's open and save call them instead of their own file code; a `Clipboard` trait in the kernel with an in-memory implementation for tests; the editor's clipboard wired through an adapter to GPUI's clipboard. The prototype gets the new keys (Ctrl+Left, Ctrl+Right, Up, Down, Page Up, Page Down), listed in the checklist's key table.
Verification: kernel tests; the smoke suite in CI; one agent run of the changed keys on Bazzite.
Needs OK: none.

#### 7d. Instruction-count gate (R-042)
Depends on: 7a, 7c (it benchmarks word movement)
Tests first: an injected regression: a pull request on a scratch branch that makes one kernel benchmark > 5 % slower in instruction count; CI flags it. A change of ≤ 5 % passes. Three negative cases of the exception path: a `docs/perf-exceptions.md` row without a rationale, a row with a rationale but without the owner's approval, and an approved row for another metric (such as binary size); each leaves the job failing. The existing size-gate tests (`scripts/test-gates.sh`) cover the same path, extended to the new metric.
Work: iai-callgrind benchmarks of the kernel (insert and delete in the 10,000-line fixture, grapheme and word movement, undo of 1,000 edits), run in Linux CI on every pull request against the `main` baseline; > 5 % worse fails the job unless `docs/perf-exceptions.md` has a row for that metric and pull request with the owner's approval, through the size gate's exception path; `scripts/perf-exception.sh`, which today ignores the metric, learns to match it. iai-callgrind and valgrind versions follow the 14-day rule; a new exception needs the owner.
Verification: the injected-regression run is flagged, then closed unmerged; the gate passes on 7d's own pull request.
Needs OK: a required-check change on `main` (adding the job as a required check is a branch-protection change). Given 2026-12-21.

Done (2026-12-21): 7a–7d merged (#37, #38, #40, #41). AC-005 and AC-006 are PASS. The `instructions` CI job runs on every pull request; the injected +10 % regression in scratch pull request #42 was flagged and closed unmerged. With the owner's OK (2026-12-21), `instructions` is a required check on `main`, next to `rust (ubuntu-22.04)`, `rust (windows-latest)` and `validate`.

### 8. Files and persistence (R-008, R-009, R-010a, R-011, R-047)
Depends on: 7
Done when: 8a–8f are merged; AC-008 (its file parts; the Japanese IME stays with D-017's release gates), AC-009, AC-010a, AC-011 and AC-047 are PASS in `docs/evidence.md`, or each part that cannot run here has a named release-gate check.

The kernel stays headless and UTF-8. A new crate `pleat-files` holds the file layer: decoding and encoding, atomic save, recovery checkpoints and external-change checks, all without GPUI, so each behavior has headless tests first. The prototype shows outcomes in its status line and takes choices by key; the full banners and dialogs come with the shell (increment 12). "Configurable" values (recovery cap, undo budget, autosave, reload prompt) are parameters of the file layer with the spec's defaults; the settings UI that sets them comes with the shell. Six slices, each one pull request. 8c and 8f do not depend on the others and can run in parallel.

Progress (2026-12-22): merged 8a (8a1 #47, 8a2 #48), 8b (#49), 8c (#45), 8d (#50, with the lock fix #51), 8e (external changes #52, autosave #54) and 8f (#55, with AC-047's two-installation test). AC-009, AC-010a and AC-011 are PASS. AC-008's caret movement over combining characters, ZWJ emoji and mixed-direction lines is checked in the window. Open: AC-008's Japanese IME (D-017) and AC-047's other user on Windows, both release-gate checks (increment 15).

#### 8a. Encodings, BOM and line endings (R-008)
Depends on: none in 8
Two pull requests: 8a1, the headless `pleat-files` crate with its tests and the pinned grapheme data; 8a2, the editor's open and save through it, the status line and keys, and the smoke cases.
Tests first: a byte-exact round trip (open, edit nothing, save) of one fixture per encoding (UTF-8 with and without BOM, UTF-16LE and UTF-16BE with BOM, Windows-1252, Shift_JIS, GB18030, EUC-KR) and per line-ending style (LF, CRLF, CR, mixed); detection order: BOM, valid UTF-8, then the chardetng guess; reopening with an explicit encoding; a file with invalid bytes for its encoding opens read-only with a warning, and a save attempt does not write; a save whose text the target encoding cannot represent fails before the file is touched (byte-identical after), naming the first such character and its line; Save as UTF-8 from that state writes UTF-8. The pinned Unicode 18 grapheme break test data (spec 0.3.5, D-018) (`GraphemeBreakTest.txt`, checked in with its SHA-256) runs against the kernel's grapheme movement.
Work: `pleat-files` with `decode(bytes, explicit: Option<Encoding>) -> Decoded { text, encoding, bom, read_only_reason }` and `encode`; encoding_rs for all encodings except UTF-16 output, which needs a small own encoder; chardetng for the guess. The kernel's text keeps the file's line endings as they are (7c already round-trips them); the BOM is kept as a flag, not as text. The editor opens and saves through `pleat-files`, shows the encoding and read-only state in the status line, reopens with an explicit encoding by a key, and on an unrepresentable save offers Save as UTF-8 or cancel by key.
Verification: `cargo test -p pleat-files`; a smoke case for the read-only warning and for the unrepresentable save; size gate (encoding_rs is already in the binary through GPUI).
Needs OK: none expected. New dependency chardetng 1.0.0 (Apache-2.0 OR MIT, released 2026-03-30). encoding_rs 0.8.44 becomes a direct dependency; its BSD-3-Clause part is in the license allowlist and needs a notice (AC-043).
Resolved risk: unicode-segmentation 1.14.0 (Renovate #16) implements Unicode 18; 5 of the 1,093 Unicode 16 cases failed on rules changed after 16, and the owner approved spec 0.3.5, which pins the Unicode 18 data (D-018).

#### 8b. Atomic save and write failures (R-009 save, R-011 write failures)
Depends on: 8a
Tests first: a save writes a temporary file in the target directory, flushes it and renames it over the target; the file's permissions are kept (Unix mode; on Windows the attributes `ReplaceFileW` keeps); killing the process at each point of a save (a test hook between write, flush and rename, and a loop of kills at random times in a child process) leaves either the old or the new file complete, never a mix, and no stray temporary file is mistaken for the document; a read-only path, a permission error and a full disk (a small tmpfs on Linux in CI) each keep the buffer dirty, give an error that names the path and the reason, and offer Save As; Save As to a writable path then succeeds. 8d tests that such a buffer is also recoverable.
Work: `pleat-files::save` with the temporary-file protocol; on Windows `ReplaceFileW` for an existing target and `MoveFileExW` for a new one; the editor keeps the buffer dirty on failure, says why in the status line and offers Save As by key.
Verification: `cargo test -p pleat-files` on Linux and Windows CI; the kill loop on Linux.
Needs OK: `ReplaceFileW` has no safe wrapper in std, so the slice extends the `pleat-os` unsafe exception (AGENTS.md, today clock and input only) to file replacement. Given by the owner 2026-12-21.

#### 8c. Undo budget (R-010a)
Depends on: none in 8 (kernel only)
Tests first: the AC-010a property test: without eviction, full undo restores the original text; after eviction, full undo restores the state just before the oldest kept transaction; full redo restores the final text in both cases; over the budget, the oldest whole transactions go first and the current text never changes; a reopened document has an empty history.
Work: the kernel counts the bytes each undo transaction holds and evicts the oldest whole transactions over a budget (default 64 MB, set by a constructor parameter).
Verification: `cargo test -p pleat-kernel`; the instruction gate (undo is benchmarked).
Needs OK: none.

#### 8d. Recovery checkpoints (R-009 recovery)
Depends on: 8b
Tests first, headless with a controllable clock: a dirty document (also untitled) is checkpointed 2 s after the last edit, at most 5 s after any edit while typing goes on, and on focus loss; each checkpoint is flushed to disk; at the 256 MB cap, eviction removes checkpoints of closed or saved documents first, then older revisions of dirty documents, never the latest checkpoint of a dirty document; when eviction cannot free enough, the existing checkpoints stay, the new one is skipped, a warning names the documents whose latest edits are unprotected, and checkpointing resumes when space is free; the warning stays until then, and unrelated status messages do not replace it; a buffer whose save failed (8b) is still checkpointed and recoverable. E2E: kill the prototype 6 s after the last edit; the relaunch offers recovery with the latest text, and the original file is unchanged.
Work: a checkpoint store in `data/recovery` in the installation directory (spec R-001, D-004: all recovery data stays under the installation directory; a store that cannot be written turns recovery off with a persistent warning), with one session per process and a lock that shows which sessions crashed; the editor's timers and focus hook; a recovery offer at launch (keys: recover or discard).
Verification: tests; a smoke case with the kill and the recovery.
Fixed later (2026-12-23): a quit with a window still open, as at a Windows sign-out, closed the session, so its unsaved edits were not offered. The app now writes their last checkpoint and leaves the session open. The smoke cases `quit-recover` and, on Windows, `sign-out-recover` check it. Not covered: a logout on Linux where the desktop closes each window, which counts as the user's close.
Needs OK: none.

#### 8e. External changes and autosave (R-011, R-009 autosave)
Depends on: 8b, 8d
Tests first: before each save, the file's modification time and size are compared with the values at open or last save; a clean buffer whose file changed reloads and says so (or prompts, by parameter); a dirty buffer keeps its edits and offers Compare, Reload (after a confirmation that discards the edits), Save As and Overwrite; a deleted file leaves the buffer open, marked dirty and deleted; a save after a conflict happens only through one of those explicit choices; autosave (off by default) saves 30 s after the last edit and never overwrites a conflict.
Work: notify 9.0.0 (CC0-1.0, released 2026-11-21; 9.0.1 is held back by the 14-day rule) watches the open file, and the check before each save covers what a watcher can miss; the prototype shows the conflict in the status line with the choices on keys. Compare opens the file's current text read-only in a second window.
Verification: tests; smoke cases for a clean reload, a dirty conflict and a deleted file.
Needs OK: none expected (new dependency notify, CC0-1.0, already allowed). Given: notify always pulls xxhash-rust (BSL-1.0); the owner allowed BSL-1.0 (2026-12-21).
Delivery: two pull requests. External changes first; autosave second, on top of the save check. Autosave (`PLEAT_AUTOSAVE=on` until the settings exist) writes only while the file is as the document knows it: it leaves a conflict, a deleted file, a pending Save as UTF-8 offer, recovered edits and an untitled document to the user.

#### 8f. Single instance (R-047)
Depends on: none in 8
Tests first: a second launch with a file argument forwards it to the running process and exits; after the first process is killed, the next launch becomes the running process (no lock file); forwarding works from a read-only installation directory; a failed forward shows an error and writes no shared state; separate installation directories are independent; within one process one canonical path maps to one buffer.
Work: an endpoint keyed by the hash of the canonical installation path. Linux: an abstract Unix domain socket; both peers check `SO_PEERCRED` before any application data and close connections from other users; if another user holds the endpoint, the launch shows an error and does not run. Windows: a named pipe whose security descriptor allows only the current user. The credential and pipe calls go in `pleat-os`. Whichever of 8e and 8f merges second also carries AC-047's two-installation test: the same file open from two installation directories, saved in one, shows R-011's behavior in the other.
Verification: tests on Linux and Windows CI. The other-user case runs on Linux CI with a second local user (`sudo useradd`); on Windows it runs on the notebook if the owner allows a second local account, else it becomes a release-gate check.
Needs OK: `SO_PEERCRED` and the pipe's security descriptor have no safe API in std, so the slice extends the `pleat-os` unsafe exception to this IPC (given by the owner 2026-12-21). A second local user on the Windows notebook only if the owner wants that case run before the release gates.

## Phase C: plugin platform (detail after increment 6 and 5)

### 9. Plugin host core (R-012, R-013, R-015, R-019, R-020, R-021, R-025)
Depends on: 5, 6
Done when: 9a–9f are merged; AC-012, AC-013, AC-015, AC-019, AC-020, AC-021 and AC-025 are PASS in `docs/evidence.md`, or each part that needs the shell names the increment that completes it (AC map).

`pleat-plugins` stays the host: the ABI records, the runtimes behind the internal trait and the plugin rules, without GPUI. The prototype's F5 command is the way to see each slice in the window until the shell has commands (increment 12). Values that configuration sets later (trust policy, digests, activation mode) are parameters of the host. Capability grants, limits, quarantine, services and events stay in increment 10, extension points other than commands in increment 11. Six slices, each one pull request.

#### 9a. Refuse a plugin from its metadata, before any of its code loads (R-015, R-020)
Depends on: none in 9
Tests first: the golden manifest in a WASM custom section reads back with every field; a missing, duplicated, truncated or malformed section, non-zero bytes after the blob, and each malformed header or span fail with the status of `docs/abi/v1.md` sections 3.4 and 12; a file cut at every length and with every value of every byte never panics; the JSON rules of 11.1 and 11.2 (unknown and duplicate keys, nesting, identifiers, capability names, triggers, versions); another ABI version, another `0.MINOR` and a manifest for a native plugin in a WASM file are refused. A refused plugin creates no Wasmi engine.
Work: a reader for the WASM section and the manifest blob, the manifest with its rules, the version check; the runtime reads the manifest before it creates the engine or the module; the sample plugin carries the golden manifest. The module interface behind it is still the prototype's until 9b.
Verification: `cargo test -p pleat-plugins`; the smoke case `plugin` still runs the sample, and the new case `plugin-refused` shows the refusal of an incompatible sample in the window; the size gate, `cargo deny` and `scripts/check-lock.sh`; the Windows gate on the notebook.
Needs OK: none expected. serde and serde_json become dependencies of a shipped crate (they are in the binary through GPUI); semver 1.0.28 is new in the binary.

#### 9b. A WASM plugin runs its command through ABI v1 (R-012, R-013, R-021)
Depends on: 9a
Tests first: the records that the host writes (command, text chunk, edit result, batch) equal the golden payloads byte for byte; the ones it reads (range, edit, and batches of them) read back, and each malformed golden of these types, each broken rule, every length and every byte value is refused without a panic; staged edits are one undo step at the revision that `edit` returned, and a trap, an error status or an exhausted message limit after an edit leaves the buffer as it was; the first revision is not 0; stale call and document handles, another plugin's handle, an undeclared capability and a request that comes later are refused; every place outside the plugin's memory gives `PLEAT_ERR_BAD_LENGTH`; another import, a wrong type, a missing export, a start function and a second memory are refused.
Work: `pleat-plugin-api`, a crate without dependencies, holds the statuses, limits and records; `pleat-plugins` answers the host functions on byte slices, so 9d's native adapter shares the rules, with Wasmi behind the internal runtime trait; `pleat-kernel` gets `replace_all`, several replacements as one undo step and one revision; the sample plugin is ported. The selection keeps its place through a plugin's edit (`docs/abi/v1.md` 7.6), so it now stays on the uppercased text.
Not in 9b: a declared capability counts as granted, and fuel, memory and table limits, cancellation, settings, services, events and jobs come with increment 10; surfaces and the other extension points with 11; the local log with 14, so `log` checks its message and drops it; `deactivate` is a required export that 9e calls first. The goldens `bad-span`, `bad-utf8` and `bad-empty-span` are records that only plugins read, so their reader comes with the SDK (11); the same faults in an edit are tested here.
Verification: `cargo test -p pleat-kernel -p pleat-plugin-api -p pleat-plugins`; `scripts/check-api-deps.sh` (AC-013); the smoke cases `plugin` and `plugin-refused`; the size and instruction gates; the Windows gate on the notebook.
Needs OK: none.

#### 9c. Only a trusted plugin loads (R-025)
Depends on: 9a
Tests first: under `digest`, a file loads only with its recorded SHA-256; no record and one changed byte are refused. Under `signed`, a file loads only with a `.minisig` by a configured publisher; no signature, an unknown publisher, another file, a changed trusted comment, a malformed signature, a signature that is not pre-hashed and a key that is not Ed25519 are refused. The fixture signatures come from minisign itself. An untrusted plugin creates no engine and no store, lists no command, and blocks the plugins that require it.
Work: the policy, the publisher keys and the recorded digests are parameters of the host, as the modes are. The host checks the bytes that it loads later and never reads the file again. A digest is recorded for a plugin identifier, so the host reads the manifest first, as data; a disabled plugin is not checked. An untrusted file still counts for a duplicate identifier (R-019).
Not in 9c: the settings in `pleat.toml` and the wording for digest-only trust in the window come with 12, the digests of the bundled plugins from the signed release manifest with 15, and `native_trusted` with 9d. Until 12, F5 takes the digest of the sample plugin from `PLEAT_PLUGIN_DIGEST` and refuses the plugin without it.
Verification: `cargo test -p pleat-plugins`; the smoke cases `plugin`, `plugin-refused` and `plugin-dependency` with the digest of each copy, and the new case `plugin-modified`; the size gate, `cargo deny` and `scripts/check-lock.sh`; the Windows gate on the notebook.
Needs OK: a signature crate (given by the owner 2026-12-22): minisign-verify 0.3.0.

#### 9d. A native plugin runs the same command (R-012, R-015)
Depends on: 9b, 9c
Tests first: the manifest reads back from the section `.pleatmd` of an ELF and a PE file, on either system; a missing, duplicated or writable section, a file for the other system or another processor, a program, a WASM manifest in a library, a file cut at every length and with every value of every byte are refused without a panic. The sample as WASM, C11 and Rust gives identical results: commands, text, selection, revision, undo and the message of a refused edit. A fixture in C with one fault or edge case at a time checks the entry function, its table, null pointers, stale handles, a call from a thread of the plugin, and that a failed call or an exhausted message limit leaves the buffer as it was. A fixture whose load-time code writes a file leaves none after discovery and after each failed trust check, and does write it when it starts.
Work: `pleat-native` loads a library, checks its table and turns the C calls into calls with byte slices; it is the second crate that may use `unsafe`. The rules stay in `pleat-plugins`, where `Call` answers the host functions of both kinds of plugins. The host functions get no context, so a thread-local names the running call. `object` finds the section.
Trust: a native plugin needs its recorded SHA-256 and `native_trusted` under both policies. `dlopen` and `LoadLibrary` read the file again, so Pleat loads exactly the bytes that it checked: on Linux a sealed copy in memory, on Windows the file itself while an open handle keeps others from changing or replacing it, after a second look at its content. Each window has its own plugin: Windows gives a file that is loaded again the same library, so from the second load on Pleat writes a copy beside it, `<library>.<process>-<number>.pleat-copy`, and loads that; a later process removes it. In a folder that Pleat cannot write to, only the first window gets the plugin. This does not cover other libraries that the plugin loads.
Lifecycle: a library stays loaded until Pleat ends (R-027). So a native plugin that fails to start gets no second try, unlike a WASM plugin (9e): each trigger repeats the first error.
Not in 9d: the settings in `pleat.toml` (12); until then F5 takes the file and the trust from `PLEAT_PLUGIN_FILE` and `PLEAT_PLUGIN_NATIVE_TRUSTED`. The C11 sample for wasm32, the SDK and the templates come with 11, fuzzing and AddressSanitizer with 9f.
Verification: `cargo test -p pleat-plugins`; the smoke cases `plugin-native`, which runs the script of `plugin`, and `plugin-native-untrusted`; the size gate, `cargo deny` and `scripts/check-lock.sh`; the Windows gate on the notebook.
Needs OK: `unsafe` for the adapter's FFI, a second exception to the workspace ban (given by the owner 2026-12-22).

#### 9e. Several plugins with dependencies and lazy start (R-013, R-015, R-019, R-020)
Depends on: 9b
Tests first: a disabled plugin never starts, an eager one starts when the host starts, a lazy one on its first trigger and only once; without an eager plugin the host creates no Wasmi engine and no store. Graph fixtures for each case of R-019, each with an unrelated plugin that still runs its command: a duplicate identifier; a required dependency that is missing, refused, disabled, of another version or itself blocked; the same for an optional one; a required cycle, also of one plugin; an optional edge in a cycle. `deactivate` is called once and last, a `register` in it is refused, and the plugin's commands are gone after it, also when it fails. Then the version rules from 1.0 (same major, minor at most the host's) and deprecation with version and date fixtures.
Work: the host takes every plugin file with its mode, reads the manifests, resolves the graph, a pure function over them, and reports each problem with the plugin's name, before any code loads. A trigger starts the lazy plugins that declare it; a command that a lazy plugin contributes is listed before it starts, and running it is its trigger. A plugin's required dependencies start before it, whatever their mode but disabled, and it does not start if one fails; optional ones only come first in the order of the eager start. A plugin that is disabled while it runs is deactivated after the plugins that require it. A failed start gets a new instance on the next trigger until quarantine exists (10). Deprecated API is a table with one rule for removal: the next major version, and 6 months after the notice. A removal that breaks the rule does not compile.
Delivery: two pull requests. Lifecycle and dependencies first; API versions, deprecation and the compatibility matrix second.
Not in 9e: the modes come from the caller until `pleat.toml` exists (12), and so do the triggers other than commands; the window calls `deactivate` at exit once fuel limits it (10), so a plugin cannot hang the exit.
Verification: `cargo test -p pleat-plugins`; the smoke cases `plugin` (the sample is now lazy) and `plugin-refused`, and the new case `plugin-dependency`, which shows a missing dependency in the window; the size and instruction gates; the Windows gate on the notebook.
Needs OK: none.

#### 9f. The long ABI runs of AC-021 (R-021)
Depends on: 9d
Rust and C11 fixtures exchange valid and malformed payloads; one hour of fuzzing per entry point under AddressSanitizer; balanced allocation counts. The nightly toolchain that AddressSanitizer needs is only for `fuzz/`, in the workflow `fuzz` and in `scripts/fuzz.sh`.

| AC | Slices |
| --- | --- |
| AC-012 | 9b (WASM), 9d (native, identical results, wrong format and architecture); wrong ABI version 9a and 9d |
| AC-013 | 9b (`cargo tree` of the API crate), 9e (no engine and no store at startup without an eager WASM plugin); `cargo tree` of the SDK crate with increment 11, which adds it |
| AC-015 | 9a and 9d (metadata without running code), 9e (disabled, eager, lazy) |
| AC-019 | 9e |
| AC-020 | 9a (refusal before execution), 9e (deprecation, matrix); the matrix row of the first release with increment 15 |
| AC-021 | 9a, 9b, 9d (malformed payloads per reader), 9f |
| AC-025 | 9c, 9d (native); the wording in the UI with the shell (increment 12) |

### 10. Sandboxing and failure handling (R-014, R-022, R-018)
Depends on: 9b, 9d, 9e. Not on 9f, whose long runs change no behavior.
Done when: 10a–10f are merged; AC-014, AC-018 and AC-022 are PASS in `docs/evidence.md`, or each part that needs a later increment names it (AC map).

As in 9, values that configuration sets later are parameters of the host, and F5 shows each slice in the window. Six slices, each one pull request.

#### 10a. A plugin that uses too much is stopped (R-014)
Depends on: 9b, 9d, 9e
Tests first: an endless loop in `activate`, in a command and in `deactivate` ends with the fuel limit, after a staged edit too, and the document stays as it was; the next call and another plugin still run; each call gets a whole budget. Memory grows to 976 pages and not to 977, at the start or later; a module's own maximum stays an ordinary failure of `memory.grow`. All tables together hold 4,096 elements and not 4,097. A smaller message limit holds, also for a native plugin. Endless recursion traps. Loops of host functions run out of fuel too.
Work: `Limits` for each plugin, with the defaults of R-014; Wasmi meters fuel and asks the host before a memory or a table grows; `PluginError::Limit` names the limit, so quarantine (10c) can count it. Code is compiled when a plugin loads, so the fuel of a call does not depend on earlier calls. The host's work costs fuel: 100 units for each host function, 1 for each 8 bytes of a message, 20 for each range or replacement, and 1 for each command that a registration is compared with. Texts of an edit may overlap in its message, so each one counts. The fuel is taken before the work. What a plugin registers stays after the call, so all its commands together take no more room than one message; more is `PLEAT_ERR_LIMIT_EXCEEDED`. Without that, a loop of large edits could use gigabytes of Pleat's memory within its budget. The window calls `deactivate` when it closes (from 9e).
Consequence: with 10,000,000 units, the sample plugin uppercases about 365,000 bytes in one command. A longer selection fails and changes nothing.
Not in 10a: the values in `pleat.toml` (12), the fuel of background jobs (with jobs), and a limit on the time of native code, which the host cannot stop.
Verification: `cargo test -p pleat-plugins`; the smoke cases `plugin-limit` and `plugin-stop`; the size and instruction gates; the Windows gate on the notebook.
Needs OK: none, unless a gate grows by more than 5 %.

#### 10b. Capabilities need a grant (R-014)
Depends on: 10a
Tests first: a hostile WASM plugin makes each request and uses each extension point of API 0.1 without a declaration, with a declaration but no grant, and with a grant but no declaration: each is `PLEAT_ERR_DENIED`, and the document stays as it was. With both, the request goes on. The sample without one of its three grants fails with a message that names it. An unknown capability cannot be granted.
Work: `Grants`, a parameter of the host for each plugin, empty by default; a request needs the declaration and the grant. The check also binds the requests of a native plugin, whose code can do anything that Pleat can all the same (C-002).
Not in 10b: the grants in `pleat.toml`, and showing the declared capabilities to the user (12); until then F5 takes them from `PLEAT_PLUGIN_GRANTS`. The scopes of files and origins come with the requests that use them.
Verification: `cargo test -p pleat-plugins`; the smoke case `plugin-ungranted`; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 10c. A plugin that keeps failing is quarantined (R-022)
Depends on: 10a, 10b
Tests first: the third trap within ten minutes, on an injected clock, disables the plugin; one a millisecond later does not. Limits and failed starts count too, a success in between does not help, and an error that a command returns does not count. The windows of one Pleat count together. A plugin that requires it stops but is not in quarantine itself; the other plugins run. After a restart it does not load, also as a new version, until it is no longer in the file. A file that Pleat cannot read is never overwritten.
Work: `Quarantine`, one record that the hosts of all windows share; the host counts and stops, the application reads and writes `data/quarantine.toml`. A trap in `deactivate` counts. Native code that failed to start is not tried again, so that counts once. A plugin without a grant that it needs in `activate` fails to start, which counts.
Not in 10c: enabling a plugin in the settings (12), until then the user removes it from the file while Pleat is closed; the local log (14). Failures are counted from the start of Pleat, not across a restart.
Verification: `cargo test -p pleat-plugins`; the smoke cases `plugin-quarantine`, `plugin-quarantined` and `plugin-enabled`; the size gate, as `toml` is new in the binary; the Windows gate on the notebook.
Needs OK: none, unless a gate grows by more than 5 %.

#### 10d. Safe mode after two failed starts (R-022)
Depends on: 10c, only for the files that both change
Tests first: two starts that crash before the window has drawn a frame make the next one offer safe mode; one does not, and neither does a crash after that. A start that ends early, because the file to open cannot be read, changes nothing. Until the user chooses, no plugin runs. `--safe-mode` runs none, and editing works.
Work: `data/startup` gets one byte for each start, and is removed when the first window has drawn a frame. The offer is in the status line: F7 keeps plugins off, Shift+F7 turns them on. The answer is for all windows of this Pleat. With `--safe-mode`, a launch does not hand its file to a running Pleat, which may have plugins: it fails and says so. A read-only installation cannot count, and starts as before.
Not in 10d: eager plugins, which come with the configuration (12). They must start after the offer is answered and before a start counts as ready, or a plugin that crashes Pleat as it starts is not found.
Verification: `cargo test -p pleat`; the smoke cases `safe-mode`, `safe-mode-refused`, `safe-mode-accepted` and `safe-mode-not-offered`; every other smoke case, whose start must not count as failed; the Windows gate on the notebook.
Needs OK: none.

#### 10e. Plugins publish and receive events (R-018)
Depends on: 10b, 10c
Tests first: two plugins that do not know each other: one publishes, the other receives exactly `{"event", "payload", "source"}`, with the payload as it was written. Events arrive in publishing order, after the publishing call, and not at their publisher. A call that fails publishes and subscribes to nothing. A plugin can publish from `activate`, from a command, from an event and from `deactivate`. A name that is not the publisher's own is refused, and so is a subscription to a `pleat.` name. A payload past the sender's room is `PLEAT_ERR_LIMIT_EXCEEDED`; one past a receiver's room skips that receiver with a diagnostic. A receiver that fails gives a diagnostic and counts for its own quarantine; the publisher's command succeeds. An event call edits the document through a handle that the plugin has from an earlier command, as its own undo step. Two plugins that answer each other's events for ever are stopped. The same between a native and a WASM plugin.
Work: subscriptions and events are staged in the call's transaction. The host has one queue and empties it before a public function returns, so `start`, `trigger` and `disable` get the document too. The receivers of an event are the plugins that have subscribed when its turn comes; a lazy plugin that has not started gets nothing, as no trigger of R-015 names an event. `stop` delivers nothing: Pleat shuts down. The payload stays the raw text of the publisher, so no number changes.
Limits that the ABI document does not name, because without them a plugin could hang Pleat or fill its memory: after one action the host makes at most 100 event calls and drops the rest with a diagnostic, which is together the fuel of one background job; the events of one call take together no more room than one message; subscriptions count with the commands that a plugin registers. A second subscription to the same event succeeds and changes nothing.
Not in 10e: events of the host. `pleat.job.finished` comes with jobs, so every `pleat.` name is `PLEAT_ERR_NOT_FOUND`. The window loads one plugin until configuration lists them (12), so F5 cannot show an event. From then on a failed command can leave a changed document, if an event of a plugin that it started edited it, and the window must look at the revision.
Verification: `cargo test -p pleat-plugins`; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 10f. Plugins call each other's services (R-018)
Depends on: 10e
Shape (settled 2026-12-23): `docs/abi/v1.md` needs no change. Each plugin has its own WASM store or native library, and `pleat-native` already puts the host of the outer call back after an inner one. What stands in the way is that `PluginHost` is borrowed while a plugin runs. So the host moves into the running call, which gives it back when the plugin returns, and the program of a plugin is out of the host while it runs. No state is shared, so nothing can be borrowed twice. A plugin whose program is out is running, which is `PLEAT_ERR_REENTRANT`. A test of one Wasmi store that runs another from a host function, also when the inner one traps, left the outer one's fuel and memory as they were. A plugin in quarantine is stopped only after the outermost call returned, as it may be the caller of the one that failed; its handles are stale at once. Until then, neither it nor a plugin that requires it starts. A plugin that runs its `deactivate` counts as running.
Tests first: two plugins that do not know each other: one finds the other's service by identifier and version and calls it; the provider receives exactly `{"service", "method", "params", "caller"}`, and the caller gets its output as it was written. No provider is `PLEAT_ERR_NOT_FOUND`, only other versions `PLEAT_ERR_INCOMPATIBLE`, no grant `PLEAT_ERR_DENIED`, a handle of a stopped provider or of another plugin `PLEAT_ERR_STALE_HANDLE`; after each, both plugins still run. A plugin that calls itself, directly or over another one, gets `PLEAT_ERR_REENTRANT`; the ninth nested call is `PLEAT_ERR_LIMIT_EXCEEDED`. A third trap of a provider that its caller requires stops both after the call. The provider sees the caller's staged edit, and its own effects commit or fail with the caller's. If the provider traps, returns an error or no valid object, its effects are gone, the caller's stay, and the caller reads the provider's message. A trap counts for the provider's quarantine only. `params` past the provider's room and a result past the caller's limit are `PLEAT_ERR_LIMIT_EXCEEDED`. A provider that waits for its service is found from its manifest and starts at the first `service_call`, as `service_find` has no effects; it stays started if the caller fails. If it does not start, or does not register the service, the call is `PLEAT_ERR_PLUGIN_FAILED`. Native calls WASM, and WASM calls native.
Work: `register` with the point `service`; `output_write`, which this is the first invocation to use; `service_find` and `service_call`. The staged effects of a transaction name the plugin that they belong to, and the staged document is one for all of them, with a handle for each plugin.
Limit that the ABI document does not name: each provider call has its own fuel, so one caller could buy 100,000 of them. After one action, a provider call starts only while the calls inside other ones have used less than ten times the provider's fuel limit, 100,000,000 units by default; from then on `service_call` is `PLEAT_ERR_LIMIT_EXCEEDED`. That also bounds what they can stage. A native provider has no fuel, and the host cannot stop it anyway.
Two commits: first the host that moves into the call, with no change in behavior, then the services.
Not in 10f: the background fuel of a provider that a job calls, and cancellation, both with jobs (12). The window loads one plugin until configuration lists them (12), so F5 cannot show a call.
Verification: `cargo test -p pleat-plugins`; every smoke case; the size gate; the Windows gate on the notebook. AC-018 can then be PASS.
Needs OK: none, unless the ABI document must change after all.

Moved out of 10, which 9b's note named: background jobs and cancellation need the worker pool, so they come with 12; `settings_get` needs the configuration files, also 12. AC-014 names capabilities for which plugin API 0.1 has no request (files, clipboard, workspace, private storage, HTTP); each is checked with the API version that adds it. The local log of R-022 comes with 14; until then a failure is in the host's diagnostics.

### 11. SDK and extension points (R-016, R-017, R-023, R-024a, R-045)
Depends on: 10
Done when: 11a–11f, with 11c2 and 11c3, are merged; AC-016, AC-017, AC-023, AC-024a and AC-045 are PASS in `docs/evidence.md`, or each part that needs a later increment names it (AC map).

The extension points of R-016 fall into three groups. `docs/abi/v1.md` defines transforms, highlighters, panels and surfaces, so the host can offer them now. Commands, services and events are done (9b, 10e, 10f). Themes, renderers, file types and workspace providers are only reserved names there, so they need an addition to the document first. Eight slices, each one pull request.

What waits for the shell (12): the keymap, so `shortcut` stays checked only; a live theme change (AC-017); jobs and cancellation, which need the worker pool; loading from `plugins/` by configuration, which AC-023 and AC-024a use.

#### 11a. A plugin transforms the selected text (R-016)
Depends on: 10f
Tests first: a transform receives its name, the selected text and its place, and its answer replaces the text as one undo step; without a selection it can insert. No output, a part of one, a batch, another document, an old revision, a place outside the text or inside a character: each is an error with the status of the ABI document, and the text stays as it was. The same after an error status or a trap, which counts for quarantine. Registering needs `document.read` and `document.edit`; a name is taken once across commands, transforms and services; what a stopped plugin or a failed service registered is gone.
Work: `register` with the point `transform`; the record `pleat_transform`; the invocation `transform`, whose output the host checks and stages like the input of an `edit` request, for the fuel that the call has left; `PluginHost::transforms` and `run_transform`.
Limits: a selection that does not fit in one message is refused before the plugin runs. No trigger names a transform, so a lazy plugin offers its transforms only once it has started.
Not in 11a: a way to run one in the window, which comes with the commands and the palette of the shell (12), so there is no new smoke case.
Verification: `cargo test -p pleat-plugin-api -p pleat-plugins`; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 11b. A plugin highlights text (R-016)
Depends on: 11a
Tests first: a highlighter receives its name, the language, and the place and revision of the text, reads the text, and its answer comes back as spans with the revision they are for; no spans is an answer too. No output, a part of one, a batch, spans that are empty, unsorted or overlap, a style it did not register, another document, another revision, a place outside the text or inside a character: each is an error with the status of the ABI document. A highlighter that edits the text makes its own answer stale, and nothing is changed. An error status or a trap gives no spans; a trap counts for quarantine. Registering needs `document.read`; more than 256 styles are refused; a name is taken once across commands, transforms, highlighters and services; what a stopped plugin or a failed service registered is gone.
Work: `register` with the point `highlighter`; the records `pleat_highlight_request` and `pleat_highlight`; the invocation `highlight`, whose output the host checks for the fuel that the call has left; `PluginHost::highlighters` and `highlight`.
Limits: one range each call. A span may reach outside the range, as a long comment does, but not outside the text. The names of styles are checked against theme tokens when there are themes (12).
Not in 11b: colors in the window, which need theme tokens; highlighting on the worker pool, with cancellation (both 12). So there is no new smoke case.
Verification: `cargo test -p pleat-plugin-api -p pleat-plugins`; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 11c. A plugin describes panels and surfaces (R-016, R-017)
Depends on: 11b
Tests first: a panel and a surface are registered with a handle; a tree that `surface_update` sends, alone or in a batch, and one that `render` answers with, is what the host shows for that surface. The rules of 7.8 for the tree, its nodes, tables and image paths, each with the status of the ABI document; a handle of another plugin, a style that is not registered, another document or revision, the same surface twice in a batch: each changes nothing. A tree commits only if it names the revision that the text has after the commit, also when a provider made the edit. A failed call or service leaves the tree before it. Registering and updating need `ui.render`; a name is taken once across all extension points; a plugin that stops takes its surfaces with it.
Work: `register` with the points `panel` and `surface`; the record `pleat_render_tree`; the request `surface_update`; the invocation `render`; `PluginHost::surfaces` and `render_surface`.
Limits: the trees of one plugin together take at most 16 times its message limit in memory. A tree of a closed document is dropped. Image files are not read yet.
Not in 11c: drawing (11c2, 11c3); choosing when to render, closing a surface and the names of styles, which come with the shell and themes (12). So there is no new smoke case.
Verification: `cargo test -p pleat-plugin-api -p pleat-plugins`; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 11c2. The window shows the panel of a plugin (R-017)
Depends on: 11c
Tests first: a smoke case opens the panel of a second sample plugin with F4 and reads the texts that a frame painted; F4 closes it, and the text area has its width back. After an edit, a tree of the older revision stays and says that it is out of date (R-036); a new document drops it. A valid tree that is nested thousands deep, or that has too many nodes or too much text, shows a message and does not end Pleat. A plugin without a panel, or one that failed, leaves the window as it was and says why.
Work: the sample `samples/lines.wat` with `ui.render`, bound to the document; the key F4; one host panel beside the text that draws columns, rows, texts, borders and tables; the smoke steps `expect-panel` and `expect-no-panel`.
Limits: Pleat draws a tree of at most 64 levels, 4,096 nodes and 64 KiB of text. F4 refuses a read-only document, because an event of the call could edit it.
Not in 11c2: images (11c3); when to render again, more than one panel and the colors of styles, which come with the shell and themes (12). AC-017 stays open.
Verification: the tests; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none.

#### 11c3. The panel of a plugin shows local images (R-017)
Depends on: 11c2, 11d2
Its own slice because it reads files that a plugin names.
Tests first: a path or a link that leaves the folder, a pipe and a file over 16 MiB are refused. A PNG has its pixels, also when it is made smaller; an SVG is drawn in the pixels of the display. A picture over 8,192 pixels in one direction or over 8 Mi pixels, a damaged file and another format give a reason. An SVG that names a file that exists, in each way it can, draws nothing of it. An SVG whose masks or whose noise would take years ends with a reason. Two smoke cases: a panel shows images from both folders in their size, narrower in a narrow window, and the reason in the place of one that is missing or no image; typing goes on while one keeps its decoder busy.
Work: the crate `pleat-images` with the rules for the path, the decoder and its process; in the window, the image nodes of a panel; the smoke step `wait-for-panel`; the test plugin `crates/pleat-plugin-sdk/tests/pictures`, whose panel shows the images that the document names.
Decoder process: `pleat --decode-image` decodes one image from its standard input and ends. A small SVG can keep the parser of `usvg` busy for ever or take gigabytes, and a panic ends the process in a release build, so none of this may happen in Pleat's own process. It ends itself after 5 s, and on Linux over 512 MiB. It takes no part in R-047: it opens no window, claims no endpoint, and reads or writes no file of the installation.
Limits: one image at a time is decoded, at most 64 different ones in a panel, with 64 MiB of pixels together. An SVG shows no image inside it, and no compressed SVG is read. So a character that its font has only as a bitmap, as in some emoji fonts, stays blank. Pleat reads the images again only with a new tree. On Windows only the time limits the memory of the decoder. The decoder has the rights of the user: it is no sandbox.
Not in 11c3: images of a custom surface, which is not in the window yet (12).
Verification: the tests; every smoke case; the size gate; the Windows gate on the notebook.
Needs OK: none. `image` and `resvg` become direct dependencies; GPUI has both already. The binary is 2.8 % larger on Linux: the crates that only the decoder uses are built for size, and the GPUI fork leaves out the decoders of `resvg` for JPEG, WebP and GIF.

#### 11d. A plugin written in Rust uses an SDK (R-023, R-045)
Depends on: 11c2
Tests first: the example `examples/rust-plugin`, a crate outside the workspace that forbids `unsafe`, builds as a WASM module and as a native library, and both do exactly what the samples in WAT and C do (AC-012). A test plugin keeps its state, reports its own errors and those of the host, and panics: nothing of that call happens, Pleat goes on, and later calls fail with the reason. The golden records read back, and `bad-span`, `bad-utf8` and `bad-empty-span` are refused, which 9b left to the SDK.
Work: the crate `pleat-plugin-sdk` with the trait `Plugin`, the macro `plugin!`, and `Host` with `register_command`, `read_text` and `edit`; in `pleat-plugin-api` the readers of a plugin (command, text chunk, edit result) and its writers (range, edit). It replaces the hand-written `samples/uppercase.rs`. `scripts/check-api-deps.sh` checks that the SDK depends on `pleat-plugin-api` alone, `scripts/check-sdk.sh` lints the plugin crates outside the workspace.
Limits: a plugin that panics, traps or uses up a limit in the middle of a call does nothing more in that instance, because its memory may be half changed. 11d1 starts a WASM plugin anew.
Not in 11d: the other extension points (11d2); templates and the build guide (11e), so AC-023 and AC-045 stay open.
Verification: `cargo test -p pleat-plugin-api -p pleat-plugin-sdk -p pleat-plugins`; the two scripts; every smoke case; the Windows gate on the notebook.
Needs OK: a third exception for `unsafe`, for the imports, the exports and the entry table; the Rust target `wasm32-unknown-unknown` on the build machines (both given by the owner 2026-12-23).

#### 11d1. A plugin that stopped starts anew (R-022)
Depends on: 11d
Tests first: a WASM plugin that traps or uses up a limit in a transform, a highlighter, a render, an event or a service answers its next call from a new instance, with everything registered once. An error that it returns keeps its instance. The third failure in ten minutes disables it and starts none. One that fails as it starts anew counts again, and the next action tries once more. Its service handles are stale, and `service_find` works again, also inside the same call. What it registered, subscribed to and showed in its caller's call is gone; the edits and events of its earlier calls that succeeded hold, as does the rest of the caller's call. A plugin that requires it runs on, and starts anew also while it waits.
Work: the host drops the instance without `deactivate`, keeps the compiled code of a WASM plugin that runs, and starts the plugin again when the user's action is over, or earlier if a service call needs it. The state that the plugin kept in memory is lost, and its panels are empty until the next render.
Limit: F4 is two actions for the plugins, the trigger and the render, so another plugin that fails as it starts anew gets two tries from it. The shell (12) joins them.
Not in 11d1: native plugins. Pleat cannot load a library a second time (R-027), and the SDK's error is all that it sees of a panic there.
Verification: `cargo test -p pleat-plugins`; the smoke case `plugin-restart` with the example of the SDK; the size gate; the Windows gate on the notebook.
Needs OK: the change itself, and a clarification of `docs/abi/v1.md` (8.4, 10) on instances that were stopped; both given by the owner 2026-12-23.

#### 11d2. The SDK covers every extension point of API 0.1 (R-016, R-023)
Depends on: 11d1
Tests first: `crates/pleat-plugin-sdk/tests/points`, a plugin that forbids `unsafe` and registers one contribution at each extension point that the host has: a command, one with a shortcut, a highlighter, a transform, a panel, a surface, a service and an event. As a WASM module and as a native library, what it registers, receives and answers is what the host has, and its peers for services and events are plugins in WAT that share no code with it. An error that it returns arrives with its status and message, a transform without changes changes nothing, and a batch of requests to highlight gets a batch of answers.
Work: a method of the trait `Plugin` for each invocation, which fails as unsupported unless the plugin has it; `Host` with a method for each request that the host answers, `log` and `is_cancelled`; `Node`, which builds a render tree; the JSON of the requests and their answers, written and read without a dependency. In `pleat-plugin-api`, the readers of a transform and of a request to highlight, and the writers of a highlight and of a render tree.
Not in 11d2: the effect of a shortcut, which the host only checks until the keymap (12); jobs and settings, which the host does not have yet (12); the extension points of plugin API 0.2 (11f). So AC-016 stays open.
Verification: `cargo test -p pleat-plugin-api -p pleat-plugin-sdk -p pleat-plugins`; `scripts/check-sdk.sh`; `scripts/check-api-deps.sh`.

#### 11e. A plugin written in C11, and templates (R-023, R-045)
Depends on: 11d2
Tests first: the sample in C11 builds as a WASM module too, from the same source as the native library, and does exactly what the other samples do (AC-012). `templates/rust-plugin` and `templates/c-plugin`, copied out of the repository, each build as both kinds; their command inserts a text at the caret, and their manifests differ only in `kind`. A clean container with nothing but the packages that the guide names runs the commands of the guide, and the plugins it builds pass the smoke suite in the release binary.
Work: `include/pleat_plugin.h`, an optional header that gives the host functions one name for both kinds, exports the plugin and embeds its manifest, which is JSON in the source; `examples/c-plugin`, which replaces `samples/uppercase.c`; the two templates; the guide `docs/plugin-guide.md`; `scripts/check-guide.sh`, which runs the guide's own commands, and a CI job for it.
Decided: the Rust template takes the SDK from the Git repository, because no crate is published yet (AR-001) and a plugin elsewhere has no checkout of Pleat. The tests link WASM modules in C with the `wasm-ld` of the pinned Rust toolchain, so a build machine needs only `clang` in addition; without it the tests fail. Plugin authors take `wasm-ld` from their system (package `lld`).
Not in 11e: loading from `plugins/` by configuration, and running a command with any other identifier than the sample's in the window (both 12). So AC-023 stays open. AC-045 stays open until the release build has the bundled plugins (13).
Verification: `cargo test -p pleat-plugins`; `scripts/check-abi.sh`; `scripts/check-sdk.sh`; `scripts/check-guide.sh` in an Ubuntu 22.04 container; the smoke case `plugin-c` and the rest of the suite.

#### 11f. Themes, renderers, file types and workspace providers (R-016)
Depends on: 11e
Four slices, each one pull request. Each moves its part of [abi/api-0.2.md](abi/api-0.2.md) into `docs/abi/v1.md`, and gives the point to the host, the SDK, the API documentation and the test plugin `points`, as a WASM module and as a native library (AC-016). They change the same files, so they come one after the other.
Needs OK: the proposal, with its four decisions (given by the owner 2026-12-26). `docs/abi/v1.md` is final for 0.1.
Not in 11f: everything that the user sees, which comes with the shell (12): colors, the preview and split modes, the choice of a theme or a renderer, and opening a workspace. So there is no new smoke case. The storage that the `workspace` plugin needs is an addition to the API before 13.

##### 11f1. A plugin says which language a file has
Tests first: a name wins over an extension and a longer extension over a shorter one; case, dots and characters that are not allowed; a lazy plugin and an eager one give the same language, also for `a.D.TS`; two plugins for one extension give the same answer in either order of loading, and a diagnostic; a plugin without the grant is refused; a plugin for API 0.1 is refused before any of its code loads.
Work: API version 0.2 in the host, the header, the SDK, the samples, the templates and the compatibility matrix; the point `file_type`; the host answers which language a file name has (`PluginHost::language_of`).
Decided: the signed test plugin stays at API 0.1, and its tests give the host that version, because its signing keys no longer exist.
Not in 11f1: the user's configuration and Pleat's own file types, rules 1 and 4 of the order (12).
Verification: `cargo test -p pleat-plugin-api -p pleat-plugin-sdk -p pleat-plugins`; `scripts/check-abi.sh`; `scripts/check-sdk.sh`; the smoke suite, because every sample changes its API version.

##### 11f2. A plugin renders a preview of a document
The point `renderer` and its views: several at a time, stale handles, new revisions, a new instance, and a tree without the document of its view, which is refused, also in a batch. A change of the mode keeps the view, or moves it to another plugin if each has only one of the modes.
Tests first: a renderer is registered as written, and each broken rule is refused with its status; the input of a render for a view, exactly; two views of one renderer have their own handles; a tree without the document, with another one, or of another revision is refused, from `render` and from `surface_update`, also in a batch, and nothing of the batch is shown; the handle of a closed view, of a closed document and of an instance that stopped is stale; a new instance gets a new handle and the reason `open`; a failed render leaves the text and the view; two plugins for one language give the same answer in either order, and a diagnostic; a lazy plugin and an eager one give the same renderer.
Work: the point `renderer`; `PluginHost::open_view`, `change_view`, `render_view`, `close_view` and `views`; the SDK.
Not in 11f2: the window, and with it rules 1 and 4 of the order, the message in the view and the layout of only the visible part (12).
Verification: `cargo test -p pleat-plugin-sdk -p pleat-plugins`; `scripts/check-sdk.sh`; CI.

##### 11f3. A plugin brings a theme
The point `theme`: colors, missing tokens and tokens that nobody knows.
Tests first: a theme is registered as written, with and without alpha, in either case of the digits; a token that nobody knows is kept, and a missing one has no color; each broken rule is refused with its status; the capability; the name is taken once; the tokens count towards what a plugin keeps.
Work: the point `theme`; `PluginHost::themes`; the SDK.
Not in 11f3: Pleat's own themes, which give the missing tokens their colors, and the choice of a theme (12).
Verification: `cargo test -p pleat-plugin-sdk -p pleat-plugins`; `scripts/check-sdk.sh`; CI.

##### 11f4. A plugin keeps workspaces
The point `workspace_provider` and the invocation `workspace`: list, open and save, bad identifiers and paths, and no access through a root. The host gives the shell the roots as text, and a test shows that it touches neither the file system nor the network for them.
Tests first: a provider is registered as written, and needs both capabilities; it receives each action as the document says; each broken rule of an answer is refused with its status and undoes what the call did; the host refuses its own bad input before the plugin runs; the rules of a path for both systems; roots come back as they were written, whatever is there; a root changes no grant. A plugin of the SDK keeps a workspace, as WASM and as native.
Work: the point `workspace_provider`; the invocation `workspace`; `PluginHost::{workspace_providers, list_workspaces, open_workspace, save_workspace}`; the SDK.
Not in 11f4: asking the user about a root and remembering the answer (12); keeping workspaces when Pleat closes, which needs a request for storage (before 13).

## Phase D: shell and bundled plugins (detail after increment 5)

### 12. Shell (R-004, R-026, R-027, R-029, R-030, R-031, R-035, R-036, and the shell of R-028)
Depends on: 8, 10, 11
Done when: 12a to 12n are merged; AC-004, AC-017, AC-022, AC-023, AC-024a, AC-025, AC-026, AC-027, AC-029, AC-030, AC-031, AC-035 and AC-036 are PASS in `docs/evidence.md`, or each part that needs a later increment names it.

Until now, the prototype takes its settings and its one plugin from environment variables, has one document in each window and shows each message in the status line. The slices replace that one part at a time; Pleat works after each. Configuration comes first: most notes above that wait for 12 wait for it. 12a to 12c change nothing in the look of the window.

For each slice: tests first; a smoke case for what the user sees, run on Xvfb and Weston before the pull request leaves draft; the size and instruction gates; the configuration reference for each new key.

Answers of the owner (2026-12-26):

1. **The look of the shell** (tabs, panes, palette, banners, the two themes): tabs and a status line, with a document list on the left that collapses. [DESIGN.md](../DESIGN.md) records it.
2. **Names and form of the configuration**: as in the tables of 12a and 12b. No Pleat is released, so a name can still change until then.
3. **Command-line flags** (R-026): one for all, `--set <key>=<value>`, which can be given several times.
4. **Storage for plugins**, an addition to the plugin API, so that a WASM provider keeps its workspaces: a proposal as for 0.2, after 12c and before 13.

| Slice | What someone can do after it | Depends on |
| --- | --- | --- |
| 12a | Set autosave, its delay, the reload prompt, the undo budget and the recovery cap in `pleat.toml`, or for one start by a flag | |
| 12b | Install plugins in `plugins/` and give each its mode, digest, trust, grants and limits in `pleat.toml`; all of them run, also eager ones, and the environment variables of the sample plugin are gone (AC-023, AC-024a, the rest of AC-025) | 12a |
| 12c | Save a configuration file and see it apply within 1 s; a broken file keeps the last good state; a revoked grant holds from the next call; what needs a restart says so; a plugin reads its settings from `config/plugins/<id>.toml` (AC-026, AC-027 but for theme and shortcut) | 12b |
| 12d | Run each command of Pleat and of plugins, also text transforms, from the palette and by a shortcut, with the precedence of R-030 (AC-030) | 12c |
| 12e | Use `pleat-dark`, `pleat-light`, a theme in TOML or one of a plugin, and change it live, also in panels (AC-031, themes of AC-004, AC-017) | 12c, question 1 |
| 12f | Open several documents as tabs of one window, and see them all in the document list on the left, which collapses | 12d, 12e |
| 12g | Split a window into panes | 12f |
| 12h | Answer conflicts, failed saves, recovery and safe mode in banners and dialogs, and enable a plugin that Pleat disabled (AC-022, the rest of AC-004) | 12f |
| 12i | Close Pleat and find windows, tabs, panes, caret and scroll position again; only visible documents load (AC-029) | 12g |
| 12j | Type without waiting for slow work: a bounded pool of workers, cancellation, and no result for an old revision (AC-036). Background jobs of plugins use it | 12c |
| 12k | See the text in the colors of a highlighter, with only the visible part and the changed block computed again (AC-035) | 12e, 12j |
| 12l | See the preview or the split view of a renderer | 12g, 12k |
| 12m | Have several panels and custom surfaces open, which render again when they need to (AC-017) | 12g, 12j |
| 12n | Open a workspace of a provider and confirm each of its directories once | 12h, 12i |

12d and 12e can run in parallel with 12j: they change other files.

#### 12a. Settings come from `pleat.toml` (R-026)
Depends on: none
Tests first: without a file, each setting has the default of the spec; the file changes each one, and a flag wins over the file. An unknown key gives a warning with its line, and the other keys hold. A syntax error, a wrong type and a value out of range each give the file, the line and the reason; at startup, Pleat then runs with the defaults and says so in the window. A file that is not UTF-8 or that cannot be read is such an error too, and a missing one is not. The reference lists each key with its type and default: a test compares it with the code. Pleat never writes the file.
Work: a crate `pleat-config` without GPUI, which reads a text into settings and problems; the window takes from them what `PLEAT_AUTOSAVE` and the variable of the reload prompt set today, and those two go; the undo budget and the recovery cap; `docs/configuration.md`. The cap becomes 256 MB of 10^6 bytes, as the spec counts; today it is 256 MiB.
Keys:

| Key | Type | Default |
| --- | --- | --- |
| `files.autosave` | boolean | `false` |
| `files.autosave_delay` | integer, seconds, 1 to 3,600 | `30` |
| `files.reload` | `"auto"` or `"prompt"` | `"auto"` |
| `editor.undo_budget` | integer, MB, 1 to 4,096 | `64` |
| `recovery.cap` | integer, MB, 1 to 65,536 | `256` |

Not in 12a: reading the file again while Pleat runs (12c); a window for settings, which the spec does not ask for in the first release.
Verification: `cargo test -p pleat-config`; new smoke cases for a setting from the file, for a flag and for a broken file; the existing cases of autosave and of the reload prompt, now with a file.
Needs OK: none.

#### 12b. Plugins come from `plugins/` by configuration (R-015, R-024a, R-025)
Depends on: 12a
Tests first: each plugin in `plugins/` next to the program loads as its table says; one without a table does not run, and the window gives its identifier and SHA-256, which the user can record. A table without a plugin gives a warning. A wrong mode, digest, capability, publisher or limit gives its line, as in 12a. An eager plugin starts with the window, a lazy one on its trigger, a disabled one never. Under `signed`, the `.minisig` next to the file counts. A file that cannot be read stops no other plugin. In safe mode, nothing in the folder is read.
Work: the keys below in `pleat-config`, which takes their types from `pleat-plugins`; a module of the app that reads the folder; the host of a window gets all plugins, and starts the eager ones once the window is there. The environment variables of the sample plugin go, and the smoke suite and the plugin guide install by copy and configuration. F5 and F4 still use the command and the first panel of the sample plugin, until the palette (12d).
Keys:

| Key | Type | Default |
| --- | --- | --- |
| `trust.policy` | `"digest"` or `"signed"` | `"digest"` |
| `trust.publishers` | list of minisign public keys | `[]` |
| `plugins."<id>".mode` | `"disabled"`, `"eager"` or `"lazy"` | `"lazy"` |
| `plugins."<id>".digest` | SHA-256, 64 hexadecimal digits | none |
| `plugins."<id>".native_trusted` | boolean | `false` |
| `plugins."<id>".grants` | list of capabilities | `[]` |
| `plugins."<id>".limits.memory` | integer, MB, 1 to 4,096 | `64` |
| `plugins."<id>".limits.table_elements` | integer, 1 to 1,000,000 | `4096` |
| `plugins."<id>".limits.fuel` | integer, 1 to 1,000,000,000 | `10000000` |
| `plugins."<id>".limits.background_fuel` | integer, 1 to 4,000,000,000 | `1000000000` |
| `plugins."<id>".limits.message` | integer, MB, 1 to 64 | `1` |

Not in 12b: a change while Pleat runs, and the settings of a plugin (12c); a window that lists the plugins.
Verification: `cargo test -p pleat-config`; the plugin cases of the smoke suite, with new ones for two plugins, an eager one, a disabled one, one without a table, and two without a good signature under `signed` (the good one is in the tests of `pleat-plugins`); `scripts/check-guide.sh`.
Needs OK: none.

#### 12c. A saved configuration applies at once (R-026, R-027)
Depends on: 12b
Three parts, each with its own pull request:

- **12c1: `pleat.toml` while Pleat runs.** Tests first: a saved change of autosave, its delay, the reload prompt, the undo budget or a grant applies within 1 s in every window, and no text is lost. A broken or missing file changes nothing, and the window says so until the file is good again. A revoked grant holds from the next call. A plugin that is disabled, or whose table goes, loses its commands and panel at once. What needs a restart is named in the window and does not apply before, also not in a new window: the recovery cap, the trust policy and its publishers, a plugin that is new or enabled again, and the mode, digest, native trust and limits of one. The flags of the start go on winning over the file. Work: `Settings::reloaded` in `pleat-config` gives the settings that hold and the ones that wait; the app watches the file and tells the windows.
- **12c2: a replaced plugin file.** The window asks for a restart when a file of a loaded plugin changes, and nothing unloads (the rest of AC-027 but for theme and shortcut). Tests first: a plugin or its signature that is replaced or deleted is named in every window within 1 s, until the file is back as it was; the loaded library goes on; a new window runs the plugins that the others have, not the new file. Work: Pleat reads the files in `plugins` once, for all windows, and watches those files with one watch. A file that is new in the folder needs a table too, which asks for the restart (12c1).
- **12c3: the settings of a plugin** from `config/plugins/<id>.toml`, next to `pleat.toml`, through `settings_get` of the ABI (the rest of AC-026). Tests first: a plugin gets the values of its own file and never those of another one, all of them or the keys that it names; a saved change is there within 1 s, at its next call; a broken file changes nothing, and every window gives the file, the line and the reason; a missing file, and a key that is not there, give no value; an answer that is longer than one message is refused. Work: `pleat-config` turns the text into JSON values, a date into a string, and refuses what the ABI cannot carry (`inf`, `nan`, U+0000, too many levels) with its line. The app reads and follows the files of the plugins that have a table at the start; a new table needs a restart in any case (12c1). The host keeps the values apart from the grants and the mode, so that a change of them never asks for a restart. The SDK gets the request, and the plugin guide shows it.

  Not in 12c3: an event that tells a plugin about a change, since it reads them when it needs them; a check of the keys, which only the plugin knows; a flag for one of these settings.

#### 12d. Every command from the palette and by a shortcut (R-030)
Depends on: 12c

- **12d1: the palette.** `Ctrl+Shift+P` opens it; typing narrows the list, the arrow keys select and Enter runs. Tests first: it lists each command of Pleat and of the plugins that run, and each text transform, with its title and its shortcut; a transform changes the selection as one undo step; a command of a lazy plugin, which its manifest names, starts the plugin; Escape changes nothing, and neither the palette nor its text loses the focus, the selection or an edit of the document; a plugin that stops takes its commands out of an open palette; a command that fails says so. F5 goes, and with it the fixed identifier in the plugin guide. Work: one registry of commands, each with an identifier (`pleat.save`), a title and a context, from which the window also takes its actions.
- **12d2: shortcuts.** Tests first: a fixture for each rule of precedence gives the stated winner: a more specific context, then the user over Pleat over a plugin; two plugins with the same shortcut both lose it and the window names them; a saved change of the user's shortcuts applies within 1 s (the shortcut of AC-027); a wrong shortcut gives the file, the line and the reason. Work: the table `[keys]` of `pleat.toml`, `"ctrl+shift+u" = "example.upper.run"`, and an empty text for no command; the keys that write text stay as they are; `docs/configuration.md` lists the commands and their defaults, and a test compares it with the code.

A plugin proposes a shortcut when it registers its command, so the proposal of a lazy plugin holds once it runs. To list it in the manifest would need a new API version.

Not in 12d: contexts that need the panes, dialogs or tabs of later slices (each adds its own); a window for the shortcuts, so a tie is reported in the status line; sequences of several keys.

Verification: tests of `pleat-config`, `pleat-plugins` and `pleat`; smoke cases that change the file while Pleat runs.
Needs OK: none.

#### 12e. Themes (R-004, R-031)
Depends on: 12c, `DESIGN.md`

- **12e1: the colors of the window.** `ui.theme` in `pleat.toml` is `"pleat-dark"`, the default, `"pleat-light"`, or the name of a file `themes/<name>.toml`. Tests first: a fresh start is dark; each token of both themes has the color of `DESIGN.md`, and each text has at least 4.5:1 on each ground that it is drawn on (AC-004); a saved `ui.theme`, and a saved theme file, apply within 1 s in every window, and no text is lost (the theme of AC-027); a theme without a token has the one of Pleat's theme of the same `appearance`; a broken file gives its line and the reason, and the colors before it hold; a theme that is not there is named, and the colors before it hold too, or `pleat-dark` at the start. Work: the tokens in `pleat-config`, the reader of a theme file, and every color of the window from them, with none left in the code.
- **12e2: plugins and themes.** Tests first: a node of a panel has the color of the token that its style names, and a changed theme restyles an open panel without a call of its plugin (AC-017, AC-031); a token with the namespace of a plugin works, and a theme file can set it; `ui.theme` can name the theme of a plugin that runs, and `pleat-dark` holds until it does and after it stops. Work: the themes of the host (11b4) in the window.

Form of a theme file:

```toml
appearance = "dark"

[tokens]
accent = "#e0a458"
"example.lines.count" = "#8fb8de"
```

Not in 12e: the theme of the system, which the spec does not ask for; a window that lists the themes; the sizes and spaces of `DESIGN.md`, which come with the tabs (12f).
Verification: tests of `pleat-config` and `pleat`; smoke cases that change the theme and its file while Pleat runs; screenshots of both themes.
Needs OK: none.

#### 12f. Tabs and the document list (R-028, R-047)
Depends on: 12d, 12e, `DESIGN.md`

- **12f1: the window owns what is not of a document.** Nothing changes for the user, and no smoke script changes: the suite is the proof. A view at the root of the window has the host of the plugins, their panel, the shortcuts and the title; the editor has one document. The palette stays with the document that it was opened over, and closes when another one shows (12f2), so it never runs a command on a hidden one. The tools of the window are an entity of their own: an editor borrows them for a call, they never read an editor, and nothing calls the root from below, because GPUI does not allow an entity to be read while it is updated. What looks for editors goes through the documents of each window: the edits kept at the end of the process (R-009), one buffer for each path (R-047), and the smoke driver.
- **12f2: tabs.** Tests first, as smoke cases: Ctrl+O opens a file in a new tab, but in place of an untitled document without edits; a file that is open has its tab shown, in whichever window it is, and Save As over the file of another tab is refused, so one path keeps one buffer; Ctrl+Tab and Ctrl+Shift+Tab go to the next and the previous tab; text, undo history, caret, scroll position and recovery stay with each document while another tab shows; Ctrl+W closes the tab, and the window with the last one; with edits that no file has, the first Ctrl+W only says so and the second one closes, until 12h brings the dialog; edits of every tab are offered after a crash; a reload of a file in a hidden tab changes neither the title nor the panel of the shown one. A dot marks a document with unsaved edits. The plugins of a window run once, whatever the number of tabs: after another tab shows, a handle of the document before is stale, as after Ctrl+O today.
- **12f3: the document list.** Tests first: Ctrl+B shows and hides the list on the left; it names all documents of the window, with their dots; a press on a line shows that document; arrow keys and Enter work in it. Tabs that do not fit go behind a button with their number, which opens the list. Two documents with one name show their folders, in the tabs too. The list is closed in a new window; that it stays open after a restart comes with 12i.
- **12f4: the status line.** The path is on the left; the caret, the encoding and the line ending on the right, in the sizes of `DESIGN.md`. The language comes there with the highlighters (12k), which bring the first one. Its notices stay on the left until the banners of 12h.

Not in 12f: moving a tab, also to another window; tabs that come back after a restart (12i). A later launch opens its file in a window of its own until 12i1.
Verification: smoke cases on X11, Wayland and Windows; tests of the order of the tabs without a window; screenshots of both themes.
Needs OK: none.

#### 12g. Panes (R-028, R-039a)
Depends on: 12f

A document is in one pane at a time: an editor is the text and its view in one, and one path keeps one buffer (R-047). So a split moves the shown tab into a new pane, and the old one keeps the others.

- **12g1: the window draws what it has once.** Nothing changes for the user, except that the palette stands in the middle of the text alone, and no smoke script changes: the suite is the proof. The panel of a plugin and the status line go from the editor to the view of the window, which draws them for the shown document. The palette stays with its document. A length that depends on the room of a document comes from its bounds, not from the size of the window.
- **12g2: panes side by side.** Tests first, as smoke cases: `Ctrl+\` moves the shown tab into a new pane on the right, and says so if the pane has no other tab; `Alt+Right` and `Alt+Left` go to the next and the previous pane, and around the end; a click into the text of the other pane makes it the one with the focus, and then the title, the status line, the panel and the commands of plugins are the ones of its document; Ctrl+Tab stays in its pane; Ctrl+O and a press in the document list go to the pane that has the document, else a file opens in the pane with the focus; the last tab closes its pane, and the last pane the window; an edited document in each pane is offered after a crash; a reload in the pane without the focus changes neither the title nor the panel. Work: the tabs, the shown one and the first one of the bar go into a pane; the window has a row of panes of equal width, whose layout is plain data that 12i can keep; three commands with their rows in the reference; the tab bar of a pane without the focus, as `DESIGN.md` says. The document list has all documents of the window.

Not in 12g: one document in two panes, which needs a buffer that two views share; panes above each other or inside each other; a border to drag; moving a tab to a pane that exists.
Verification: smoke cases on X11, Wayland and Windows; tests of the layout without a window; screenshots of both themes.
Needs OK: none.

#### 12h. Banners and dialogs (AC-022, R-011, the rest of AC-004)
Depends on: 12g, `DESIGN.md`

Pleat draws its dialogs itself: a dialog of the system on Windows would block the window, and the smoke driver runs in it. Today a confirmation holds only while its exact text is the status line. Each one becomes a state of its document instead, which an edit, `Esc`, another document or a save ends.

- **12h1: a dialog for unsaved edits.** Today the close button of the window drops them without a word. Tests first, as smoke cases: `Ctrl+W`, the button of a tab and the close button of the window ask with Save, Don't save and Cancel; the keyboard starts on Save, `Tab` and the arrow keys go around the three, `Enter` chooses and `Esc` cancels; keys and clicks do not reach the text behind it. Save closes only what was saved: after a conflict, a text that the encoding cannot hold, a write error or a Save As that the user cancels, the tab stays and says why. A window with several edited documents asks for each of them in turn and shows it; one Cancel keeps the window with all tabs that are left. Whatever shows another document, such as a second launch of its file, cancels the dialog and never answers it. An end of the process from outside, as when the user signs out, asks nothing and keeps the edits for the next start, as today. Work: the dialog as a part of the window; a step of the driver that takes the way of the close button, not the one that removes the window.
- **12h2: banners of a document.** Tests first: a conflict has Compare, Reload, Save as and Overwrite; a file that changed under a clean document, when `files.reload` asks, has Reload and Compare; a deleted file has Save and Save as; a failed save has its reason, Try again and Save as; a text that the encoding cannot hold has Save as UTF-8; edits of an earlier session have Recover and Discard. Reload over edits asks in a dialog. The banner stands between the tabs and the text of its own document, also in a pane without the focus: a press on its button acts on that document, whatever had the focus. The keyboard reaches the choices through the same commands as today, and the banner names their shortcuts. The panel of a plugin learns its true height. Work: every smoke case that reads such a message in the status line reads it in the banner; no expectation goes away.
- **12h3: plugins that are off.** Tests first: the offer of safe mode is a banner over all panes, with its two answers; a plugin that Pleat disabled is named in a banner with Enable, and has the command `Enable <plugin>` in the palette, since Pleat has no window for settings (R-022 says "in settings"). An enabled plugin starts with no failures counted, in all windows without a restart, and stays enabled after one; if `data/quarantine.toml` cannot be written, the plugin runs and the banner says that it is off again after a restart.

What is wrong with the configuration, a theme, the shortcuts or the files of the plugins stays in the status line: it asks for no answer.

Not in 12h: a list of all problems, a history of messages, "Save all".
Verification: smoke cases on X11, Wayland and Windows; tests of the order of the questions without a window; screenshots of both themes.
Needs OK: none.

#### 12i. The session comes back (AC-029, R-029)
Depends on: 12g

The owner approved the stored format on 2026-12-27, and that a launch with a file restores the session too. A file of a launch gets a tab in the window used last.

The file: `data/session.toml`, next to `quarantine.toml`. It is written with a delay after a change and when Pleat quits, first to another file that then takes its place.

```toml
version = 1

[[windows]]
bounds = [100, 80, 1200, 800] # logical pixels: x, y, width, height
state = "normal" # or "maximized", "fullscreen"
list = true # the document list is open
focus = 0 # the pane with the focus

[[windows.panes]]
width = 0.5 # the part of the window
shown = 1

[[windows.panes.tabs]]
path = "/home/user/a.txt"
caret = 120 # bytes in the text
anchor = 120
line = 14 # the first line that shows
```

- The file has no text of a document. Unsaved edits stay in `data/recovery`, whose offer appears in the tab of its file.
- A document that was never saved does not come back, unless recovery has it.
- A path on Linux that is not UTF-8 gets `path_bytes`, in hexadecimal digits, in place of `path`.
- Pleat ignores a file with another `version`, keeps it as `session.toml.old` and says so in the log. An unknown key is ignored.
- A caret after the end of a file that has changed goes to its end.
- The windows stand in the order of their use, the one used last at the end.
- A launch with a file restores the session and opens the file as a tab of the window used last.

- **12i1: a later launch opens a tab.** Tests first, as smoke cases: the file of a later launch gets a tab in the window used last, or in place of its untouched untitled document; one that is open is shown where it is; the new command "New window" (`Ctrl+Shift+N`) opens an empty window, since a launch no longer does.
- **12i2: the session is saved and comes back.** Tests first: the round trip of the format, a broken file and another version, without a window. As smoke cases: windows, tabs, panes, size, caret, first line and the open list come back; 100 tabs of 1 MB read only the shown file, and a shown tab reads its own; a file that is gone has a placeholder, which no save writes over; after a crash the windows come back too, and its edits are offered in the tab of their file; `--safe-mode` restores nothing and keeps the file. It is one slice, because a tab that comes back is from its first line on one that waits for its file.

What 12i2 decided:

- The file is written 2 s after a change and when Pleat ends. The text is written only if it differs.
- The last window that closes is the session. A window that closes before another one does not come back.
- A window without a file comes back only if it is the only one. A document whose file was never saved does not come back.
- A start that offers safe mode restores nothing either: a session that Pleat cannot start with must not come back each time. The file stays for the next start.
- A tab whose file is gone tries again each time it shows and when the window becomes active.
- The benchmark has no session, and a smoke run only with `PLEAT_SESSION_FILE`.
- On Wayland, no program can say where its window opens, so only the size comes back.

Not in 12i: the undo history; what an untitled document holds, unless recovery has it.
Verification: smoke cases on X11, Wayland and Windows.
Needs OK: none open.

#### 12n. Folders and workspaces (R-016, R-028)
Depends on: 12h, 12i2

- **12n1: a window has folders.** The command "Open folder…" (`pleat.open-folder`) asks for a folder and adds it to the window, and "Close folder" takes one away. The document list shows the folders under the documents. They come back with the session.
- **12n2: workspaces of a provider.** Pleat remembers each folder that the user opened with "Open folder…", in `data/folders.toml`. "Open workspace…" lists the workspaces of all providers in the palette, with the provider beside each. The chosen one takes the place of the folders of the window; the documents stay. "Save workspace…" takes a title in the palette and saves the folders of the window with a provider; if the window has a workspace, it is saved under its name again. Without a provider the two commands are not in the palette.

Tests first: the round trip of the file, also with a path that is not UTF-8, one that is broken and one of another version. The provider of the smoke cases is a test plugin with a fixed list, one of whose folders is gone. As smoke cases: a folder comes back after a restart; a workspace with a known and an unknown folder asks once for the unknown one, not again after a restart, and again for the same path from another provider; "Leave out" opens the rest; a folder that is gone is shown as missing; before the answer, Pleat does not touch the unknown path (`strace` in the container).

Decided here:

- A provider only names a folder (decision 3 of plugin API 0.2). If the user opened exactly this path himself before, it opens at once and plugins with `workspace.read` can read it. Otherwise a dialog shows the path and the provider. After "Show" the folder is in the list, without access for plugins, until the user opens it with "Open folder…". So a workspace file from somebody else gives no plugin a file.
- What a workspace may read is kept with the folder, also in the session: a folder that came back as "shown" is not readable after a restart either.
- Pleat trusts the place that the user chose, not the folder that was there then: the user can replace a folder, as a new clone does. A link is no such folder (owner decision 2026-12-29). When the user opens a folder, the look that this starts keeps where it is without a link on the way. If the path leads elsewhere later, since a link took the place of the folder or of one around it, or a link leads to another folder, the list says "leads elsewhere" and no plugin reads it until the user opens it again. If that look cannot find it out, as on some RAM drives of Windows or when the folder is gone by then, or if it did not end before Pleat closed, no plugin reads the folder until the user opens it again. The list says "missing" while nothing is there, and else "cannot be checked". The same holds once for each folder that was opened before this rule. The window that takes the result of a look compares it with the place that is kept at that moment, since another window can have learned it meanwhile. Limit: the rule is about folders that plugins read: a document that the user opened, and the images beside it, are read again by the path of the document, also through a link.
- The dialog has all unknown folders of the workspace at once, with "Show", "Leave out" and "Cancel". It starts on "Leave out". Each path is whole, on lines of its own with a number, and the list scrolls. A control character and a character that changes the direction of text stand as their code. The dialog names the plugin by its identifier, not only by the title that it gave itself.
- To find out whether the user opened or confirmed a path, Pleat compares it byte by byte, and follows no link before that. In the list of a window, `a/b`, `a/./b` and `a//b` are one folder, since they name one place on every system.
- A window has the workspace that it opened, unless the user left a folder out: to save it under its name would drop that folder. Then "Save workspace…" makes a new one, as it does when the provider does not know the workspace any more.

The file `data/folders.toml`, next to `session.toml` and written the same way:

```toml
version = 1

[[opened]] # by the user, the one used last at the end
path = "/home/user/notes" # or path_bytes, as for a tab
real = "/home/user/notes" # or real_bytes: without a link on the way, when the user opened it; a version of Pleat without this key ignores it

[[shown]] # what the user said "Show" to
provider = "pleat.workspace.workspaces"
path = "/srv/shared"
```

Each of the two lists has at most 1,000 folders; the oldest goes, and Pleat asks again. If the file is broken or has another version, nothing is known, and it is kept as `folders.toml.old`. So is a file, also `session.toml`, with more than 64 MB. One process runs for an installation (8f). If two installations or computers share one `data/`, the last one that writes wins, and Pleat asks again for a folder of the other one.

In `session.toml`, a window gets two optional keys. A version of Pleat without them ignores them and writes a session without them, so `version` stays 1. The key `real` came later (owner decision 2026-12-29):

```toml
workspace = { provider = "pleat.workspace.workspaces", id = "home", title = "Home" }

[[windows.folders]]
path = "/home/user/notes"
opened = true # by the user; else only shown
real = "/home/user/notes" # or real_bytes, as in folders.toml: it counts when the list there has dropped the folder
```

Not in 12n: a tree of the files, which is the plugin `file-explorer` (13); a workspace that also has its documents and panes, as the session of the window has them.
Needs OK: none. The owner approved the two additions to stored files on 2026-12-27.

#### 12j. The worker pool (AC-036, R-036, the rest of R-019)
Depends on: 12c

- **12j1: the pool.** Tests first, without a window: no more work runs at once than there are threads, by default min(4, logical cores - 1) and at least 1; a thread starts only for work that would wait; work runs in its order; to drop a job cancels it, and one that still waits never runs; a panic ends only its job. As smoke cases: 100 characters while a renderer that takes 500 ms begins again with each, and then its result for the last text; 20 characters while no job is cancelled, and no result for an older text is shown. The benchmark gets the group `render`: the keystrokes of AC-036, within the ceiling of R-041. Work: the crate `pleat-workers`; `Editor::compute`, which gives work the text and drops a result for another revision; the images of a panel move to a pool of one thread, since a decoder takes a lot of memory. The first renderer that uses the pool of the windows is the highlighting of 12k.
- **12j2: jobs of plugins.** The requests `job_spawn` and `job_cancel` and the event `pleat.job.finished` (`docs/abi/v1.md`, section 11.7), on the pool. Tests first, without a window: a job runs on another thread and commits its edits only to the revision that it saw; each way in which it ends gives the status of section 11.7; a command of the plugin cancels its running job, and a WASM job that does not stop within 100 ms loses its instance, which is not counted as a failure; events wait for the job; a job has the limit `limits.background_fuel`. As conformance tests: a plugin of the SDK runs a job, as WASM and as native. As the smoke case `plugin-job`: typing goes on while a job runs, its edit appears by itself, the next command cancels it, and so does closing the window.

Not in 12j: services in a job, whose provider may be in use on the thread of the windows (`PLEAT_ERR_UNSUPPORTED` until a plugin needs it); search, which comes with 13; recovery and the watch on files stay on the threads of GPUI, as they wait for a disk.
Verification: tests of the pool; smoke cases on X11, Wayland and Windows; the benchmark on the reference machine by the owner, in 15.
Needs OK: none.

#### 12k. Colors in the text (AC-035)
Depends on: 12e, 12j

Tests first. In the host, without a window: a highlighter answers on another thread, with the revision that it saw; a question that nobody asks any more is cancelled; a plugin that runs something else is busy; a highlighter that fails is reported once. In the editor, without a window: after each of 2,000 random edits and scrolls, the visible part has the colors that a highlight of the whole text gives (the differential test of AC-035); after an edit only the visible lines are asked for, and after a scroll at most as many lines more above and below; an answer for an older text is dropped. As smoke cases: `colors`, where a quote in the first line changes the colors of all lines after it, with a second document and Save As to a name without a language; `colors-large`, an edit in 100,000 lines.

Work: `PluginHost::start_highlight`, on the pool of 12j; the name of the file gives the language by the file types of the plugins (11f1), which the status line shows; the highlighter with the lowest identifier for that language; its styles are tokens of the theme, and one that the theme does not have gives the color of the text. Until the answer comes, the old colors stay and move with the edit.

Decided here: a plugin has one call at a time, so its highlighter waits for its job, and a command waits for its highlighter, at most as long as its interactive fuel lasts. A highlighter that traps or uses up a limit is not asked again for that document, so a bad one does not disable its plugin by itself.

Not in 12k: a highlighter that calls a service, which is refused as in a job (12j2); a highlighter for real languages, which comes with the plugin syntax-highlight of 13; a choice of the language by the user.
Verification: smoke cases on X11, Wayland and Windows; the tests above.
Needs OK: none.

#### 12l. The preview and the split view (R-016)
Depends on: 12g, 12k

Tests first. In the host, without a window: a view renders on another thread and shows the same tree as before; a result for an older text, for a closed document or for a render that nobody wants any more is dropped; a plugin that runs something else is busy; a render that never began has not told the plugin the handle, so the next one has the reason `open`; a renderer that fails is reported once; a render of a view cannot edit. In the editor: when a renderer is asked again, and why. As the smoke case `views`: the split view follows typing; the preview scrolls and takes no text; each document has its own view, also in another pane; a renderer that fails says so in the view, and one that traps is not asked for each key; Save As to a name without a language closes the view.

Work: `PluginHost::start_view`, on the pool of 12j; the commands `Show or hide the preview` (`ctrl+shift+v`) and `Show or hide the split view` (`alt+v`), each of which also goes back to the text; the language comes from 12k. A view draws its tree as a panel does (11c2), in the size of the text. Until a new tree comes, the old one stays with "(out of date)", and so do its images.

Decided here: the preview has the keyboard, but no key types into a text that is not there to see; undo and redo work. The host knows only the document with the focus, so a view in another pane renders again when its document gets the focus. The view closes, and the status line says why, when no renderer has the language or the plugin is off. A renderer that traps or uses up a limit is asked again only when the user opens the view again.

Not in 12l: a renderer that calls a service, which is refused as in a job (12j2); views that scroll together with the text (R-034); the views that were open, after a restart (12i); a renderer for real languages, which comes with the plugin markdown of 13.
Verification: smoke cases on X11, Wayland and Windows; the tests above; screenshots of both modes.
Needs OK: none.

#### 12m. Panels and custom surfaces (R-017, AC-017)
Depends on: 12g, 12j, 12l

Tests first. In the host, without a window: a panel and a custom surface render on another thread and show the same tree as before; a surface that is bound to the document drops a result for an older text, and one that is not keeps it; one that fails is reported once; its render cannot edit. As smoke cases: `plugin-panel`, where the panel follows an edit by itself; `panels`, where a panel and a custom surface of one plugin and the panel of another are open together, each of them opens and closes from the palette, `F4` hides all and shows the same ones again, and a changed theme restyles all of them (AC-017); a plugin that is disabled takes only its own along.

Work: `PluginHost::start_surface`, which shares the way of the views of 12l; a surface renders again when it has another size, when the document that it shows changes, and when its plugin started anew. The palette has `Show or hide <title>` for each panel and each custom surface of a plugin that runs. The command of the sample plugin that F4 ran goes.

Decided here: panels and custom surfaces stand in one column on the right, with equal heights, in the order in which they were opened. `F4` hides all of them and shows them again; if none was open, it opens every panel, but no custom surface. No trigger of R-015 is for a panel, so a plugin that has only panels needs the mode `eager`; one that has not started has nothing to list. A document that is read-only leaves a surface that shows it empty, with the reason. A surface that stopped its plugin renders again only when the user opens it again. A failure stands in the panel and not only in the status line, as in a view.

Not in 12m: another place or size for a panel; the open panels after a restart (12i); a panel that opens by itself.
Verification: smoke cases on X11, Wayland and Windows; the tests above; screenshots.
Needs OK: none.

### 13. Bundled plugins (R-028, R-032a, R-033, R-046)
Depends on: 11, 12

[Plugin API 0.3](abi/api-0.3.md) has what they need beyond 0.2. The owner asked the agent on 2026-12-27 to design and build it.

| Slice | What someone can do after it | Depends on |
| --- | --- | --- |
| 13a1 | Write a highlighter that is exact in a text of any length; the steps of API 0.3 | 12k |
| 13a2 | See Rust, Markdown, TOML and JSON in colors with the plugin `syntax-highlight` (AC-046) | 13a1 |
| 13b | Read a Markdown document as a preview and in the split view (AC-033); text styles and paragraphs of API 0.3 | 12l, 13a1 |
| 13c | Keep workspaces with the plugin `workspace`; private storage of API 0.3 | 12n, 13b |
| 13d | Go through the folders of a workspace and open a file with `file-explorer` (AC-028); folders, buttons and opening of API 0.3 | 12m, 13c |
| 13e | Search a document or a workspace, plain or with a regular expression, and go to a result (AC-032a, the rest of AC-039a); files, the input line and "Stop" of API 0.3 | 12j, 13d |
| 13f | See all of a long document in the preview and the split view, with only the visible part drawn (AC-035); parts of API 0.4 | 13b |

13a1 raises the API version to 0.3 for all samples, templates and test plugins. The later slices add their parts to 0.3, which is open until 13e, since no Pleat is released.

The plugins are crates in `plugins/`, members of the workspace, that use only the SDK. All five are WASM modules: the sandbox costs speed, and 13e measures whether `search` stays usable with it on the fixture of AC-032a.

The spec has no such limits. The owner approved them on 2026-12-27:

1. A search stops at 1,000,000 results and says so.
2. A search names a line over 16 MB as not searched.
3. A read that hangs in the system, as on a network drive, can outlive the 250 ms of R-032a.

What 13e has to do within the limits: one job works on a part of the files and then spawns the next one. How large that part is comes from the measured fuel of the slowest pattern of the fixture, with half of the fuel to spare. The plugin keeps each result as numbers (file, line, column, length) and each file with the handle of its folder, never its place in the list. When the workspace changes, it stops the search and says that the results are old. It keeps 1,000,000 results at most, because of its 64 MB of memory, and says so when there are more. The panel shows a page of 200 in the order of R-032a, with buttons for the next and the previous page; the test goes through all pages. A line that several reads share is searched whole, up to 16 MB. A longer one and a file that is not UTF-8 are named as not searched.

#### 13a1. A highlighter that goes on from marks (AC-035)
Depends on: 12k
Evidence first: in the kernel, the first place that changed since the last look, for each way to change a text. In the host, each rule of section 6 of `docs/abi/api-0.3.md`. In the editor, without a window: a highlighter that reads only a little in each call gives, after each of 2,000 random edits, jumps, undos and changes of several places, the colors of the whole text; it never begins at a mark that an edit made wrong; a line longer than 16 KiB gets all its colors.
Work: the requests `highlight_resume` and `highlight_keep`, in the host and in the SDKs for Rust and C11; the marks in the editor, with the colors; parts of at most 16 KiB; the API version 0.3.
Decided here: Pleat keeps the marks, not the plugin. So an instance that is lost costs nothing, a document in another pane has its own marks, and no plugin can forget to follow an edit.
Not in 13a1: marks after a restart.
Needs OK: none. The owner asked on 2026-12-27 for exact colors and an addition to the API for them.

#### 13a2. Colors for four languages (AC-046, R-046)
Depends on: 13a1
Evidence first: pinned fixtures for each language: the tokens of a file, the same after each of a series of edits, and the same for each part of the file and for each way to cut it. As a smoke case: a Rust file has colors, an edit changes them, and with the plugin off the saved bytes are the same.
Work: the plugin `pleat.syntax-highlight`: its file types for `rs`, `md`, `markdown`, `toml` and `json`, one highlighter for all four, written by hand and without a dependency. It goes through the text in steps. Before each one, a small state says what is open: a comment and its depth, a string and its kind, a block of code. A step looks only a fixed distance ahead, so the state after it depends on a known part of the text, and any place between two steps can have a mark.
Decided here: what has no end within that distance is something simpler, always and not only at the edge of a part. An example is a key of JSON that is longer than the distance: it has the color of a string.
A limit of this: the first jump to the end of a long file reads all of it before the colors come, in the background.
Not in 13a2: a grammar that a user can add; colors inside the code blocks of Markdown.
Needs OK: none.

#### 13b. Markdown as a preview and in the split view (AC-033, R-033)
Depends on: 12l, 13a1
Evidence first: golden payloads of each new kind and flag, and of each wrong use of them; all 652 examples of the CommonMark suite 0.31.2 through the parser; the look of each part of GitHub Flavored Markdown as a tree; a raw script, a `javascript:` address and an image from the network are text and load nothing; ten long texts of different kinds stay under the limits of a view and under four fifths of the fuel. As a smoke case: a preview and a split view follow an edit.
Work: text styles, paragraphs and the left border of API 0.3, in the host, the SDK and the window; the plugin `pleat.markdown` with its file type and a renderer for both modes. The parser is `pulldown-cmark` without its default features.
Decided here:

1. A render has the fuel of a background job. No window waits for one: it runs on another thread and a newer one cancels it. A parser that is not written for the sandbox needs 100 to 400 million units for 64 KiB of Markdown, and a call that a user waits for has 10 million.
2. Raw HTML is shown as text. An image shows only if it lies beside the document, as section 7.8 of `v1.md` has it for each image. An address is shown and cannot be followed.
3. The view shows all of the text, in parts (13f).

Not in 13b: links that the user can follow, check boxes that change the text, colors inside blocks of code, and a preview that scrolls with the text.
Needs OK: none.

#### 13c. Workspaces that stay (R-016, a part of R-014)
Depends on: 12n, 13b
Evidence first: in the host, each rule of section 11.11 of `docs/abi/v1.md`: a value exactly at the limit, two windows that fill a storage together, a failed service call, a file that cannot be read. In the editor: a broken file, a folder and a link in place of the file stay as they are. As smoke cases: a workspace that one run saved is there in the next one, which has no session.
Work: the requests `storage_get` and `storage_set` in the host and the SDK; the files in `data/plugins/`; the plugin `pleat.workspace` with one provider, which keeps each workspace under a key of its own.
Decided here:

1. Pleat writes the file in the background after each call that changed a value, and waits for it when a window closes. If that fails, the status line says so, and Pleat tries again with the next change and at the end. It never writes over a file that somebody else changed since: then the new values are only in memory until Pleat starts again.
2. The plugin has to start with Pleat (`mode = "eager"`), as each provider of workspaces: no trigger is for one.

Not in 13c: renaming and removing a workspace. The interface of a provider has no such action.
Needs OK: none. The owner approved the files on 2026-12-27.

#### 13d. The file explorer (AC-028, R-028)
Depends on: 12m, 13c
Evidence first: in `pleat-files`, a folder that a link replaces while a plugin reads it: nothing outside of the opened folder is listed or opened. In the host, each rule of sections 11.12 to 11.14 of `docs/abi/v1.md`: a plugin has the folders of its window alone, a button is pressed only in the tree that shows it, and a file opens only in the call that a user asked for. Golden payloads of a tree with buttons and of each wrong one. As smoke cases: each button with the keyboard alone, a file that opens at a place, and AC-028: files of two folders in two panes that are there after a restart.
Work: the requests `workspace_roots`, `folder_read` and `document_open`, buttons in a panel, and panels on the left with a shortcut, in the host, the SDK and the window; the plugin `pleat.file-explorer` with one panel (`Ctrl+Shift+E`).
Decided here:

1. A press of a folder only says that it is open. A job reads the folder and draws the panel, since a press has 10 million units of fuel and a large folder needs more. Pleat stops a job when the user does something with its plugin, and the plugin then starts the next one.
2. The panel shows 1,900 lines and 60,000 bytes of names at most, and says how many more there are. This is what a tree of a panel can hold.
3. A link is shown and does not open, because Pleat follows none out of a folder.
4. The plugin has to start with Pleat (`mode = "eager"`), as the plugin `workspace`.

Not in 13d: a tree that follows changes on the disk (a folder that is closed and opened is read again), and making, renaming or removing files.
Needs OK: none.

#### 13e. Search (AC-032a, R-032, R-032a)
Depends on: 12j, 13d
Parts: 13e1 the requests `file_read` and `document_select`; 13e2 the input line of a panel; 13e3 "Stop" in the title of a panel; 13e4 the plugin `search`.
Evidence first: in the host, each rule of sections 7.8 and 11.7 to 11.14 of `docs/abi/v1.md` for them, and golden payloads of an input line and of each wrong one. As a smoke case: an input line with the keyboard alone, its text for the plugin, and work without an end that the user stops with `Escape` and with the mouse. For 13e4: AC-032a on its fixture.
Decided here:

1. The text of an input line belongs to the user: it stays when the plugin draws a tree, unless the plugin gives the line another start.
2. Undo and the other commands on the selection of the document do nothing in an input line. It has no undo and no selection of its own.
3. "Stop" shows after 200 ms, since most jobs are shorter. `Escape` stops the work only while the title says "Stop"; otherwise it gives the keyboard back to the text.
4. The panel of `search` stands on the left (`Ctrl+Shift+F`). It searches the folders of the window if there are any, or else the document, until the user chooses.
5. A match never goes over the end of a line, and an empty match is no result.
6. The folders `.git`, `.hg` and `.svn` are left out, and Pleat follows no link. Every other file is searched, also one that `.gitignore` names.
7. A search in folders reads the disk, so edits that are not saved are not in it. A result opens the file at the place that it had on the disk.
8. The panel shows columns as the status line of Pleat does.

9. A lazy automaton of `regex-automata` finds the lines that have a match, and an own simulation of the same expression finds the places in them. Both count what they do and can stop at each byte, so each expression can search each line, and "Stop" keeps the results. A test compares the simulation with the one of the library.

Not in 13e: replacing, a history of searches, and results that follow edits: another text needs another search.
Limits: an expression that is larger than 1 MB when it is compiled is refused. The time for a line with a match grows with the length of the line and with the size of the expression, so one like `a{1000}` takes hours in a line of 16 MB. An expression that looks at the rest of the line for each match, like `a.*b|a`, takes a time that grows with the square of the length. The user can stop it at any time. Making the engine is one step, which takes some tenths of a second for a large expression like `\w{60}`. A stop in it starts the plugin again, without its results and options. The paths of the files with a result take 14 MB at most, each without what it shares with the one before: a million files with usual names fit, and else the search stops and says so.

Needs OK: none. The dependency for regular expressions in 13e4 is one of the plugin alone.

#### 13f. A long document in a view (AC-035, R-035)
Depends on: 13b
Evidence first: in the host, each rule of section 11.15 of `docs/abi/v1.md` and each wrong answer; golden payloads. For the parts that Pleat keeps, without a window: after each of many random edits of several places, what is kept equals a fresh outline. For the plugin: the trees of the parts, joined, equal the tree of the whole text, for each example of the CommonMark suite, for random documents of them with random cuts, and after random edits. In the window, without one: an edit asks for the changed block alone, and at 100 places of 100,000 lines less than three screens are laid out. As a smoke case: a document of 100,000 lines from its beginning to its end, a link whose address is in the last line, and an edit.
Work: the invocation `outline`, the key `part` of `render` and `parts` of a renderer (API 0.4), in the host and the SDK; the changed ranges of a text in the kernel; the parts, their trees and their heights in the window; the parts of the plugin `pleat.markdown`.
Decided here (the reasons are in `docs/abi/api-0.4.md`):

1. The plugin says where the document can be cut, Pleat keeps the cuts, and the plugin draws one part at a time.
2. The view keeps its place in the text and not in pixels, so nothing moves when a part above it gets its height.
3. A paragraph of more than 4,096 bytes is cut where the user can see it. Every other cut cannot be seen.
4. After an edit, the parts that are asked for anew keep their old trees until the new ones come. The view says that it is out of date only if a visible part is.

5. Wasmi runs with `portable-dispatch`. In an optimized build, `auto-dispatch` leaves a frame on the stack of the thread for each `call_indirect` and for some `br_table`, so a plugin could end Pleat with about 14,400 of them, and the parser of Markdown did. The fuel of a call stays the same, but a plugin takes about twice as long for it.

Not in 13f: a scroll bar, a preview that scrolls with the text, and the parts of a view for the reader of a screen.
Limits: `End` shows the end once the plugin has found all parts before it. In a document that is one long list, table or block of code, the parser has to read all of it for that. A view keeps 64 trees, more only if more are visible, and 1,000,000 parts. More than 1,024 parts in a row that show nothing but use a name can hide what follows. A few blocks of more than 32 KiB without a place to cut them show in another way; `docs/abi/api-0.4.md` names them.
Needs OK: point 5, as it takes speed from every plugin. The owner approved the goal on 2026-12-29 and point 5 on 2026-12-30.

### 14. Diagnostics and accessibility (R-039a, R-040)
Depends on: 10, 12; the keyboard-only search workflow of AC-039a completes after 13
Work: structured logs and rotation, crash reports, profiling command, UI string table and lint, keyboard-only workflows.

Slices: 14a structured logs and rotation; 14b crash reports; 14c the profiling command with the metrics of each plugin; 14d the table of UI strings and its lint; 14e keyboard-only workflows; 14f the texts of the libraries; 14g those of the plugin host; 14h a report of a crash that is no panic; 14i those of the plugin API, the SDK, the kernel and the bundled plugins. 14a and 14b need only the shell up to 12h, not 12i or 12n.

#### 14a. Local logs (R-040, a part of AC-040)
Depends on: 12h
Evidence first: unit tests of the new crate `pleat-logs`: an entry is one line of JSON with its time, level, process, message and fields; a file has its limit; what is too old or over the total goes, the oldest first; a file with another name stays; several processes together stay under the total; repeats are counted and not written. A smoke case: a plugin fails with the text of the document in its message, and the log has the entry and not the text.
Work:

1. Crate `pleat-logs`, without a UI. A message is a constant of the source. A field is a path, a number, an identifier or the kind of a system error. Text that a plugin, a document or a settings file can fill has no kind of field, so it stays out: only standard error shows it, as before. Of a command that fails, the entry names the plugin and not the command, since the plugin gives that a name while it runs. A path can have what a setting gives, as `ui.theme` names a file.
2. A process writes its own file in `logs/`, named by its start in UTC and its number, so that two processes never share one. It makes the file at its first entry: a launch that hands its file over, the decoder of images and a process with nothing to say leave none. A folder that cannot be written changes nothing else. It writes only to files that it made: if someone deletes or replaces the file, it begins another. A thread writes the entries, so that no window waits for the disk; the end of the process waits for it at most 1 s, and more than 1,024 waiting entries are lost.
3. A file takes at most a tenth of the total, then the process starts another. After each entry, after the first window is there and once an hour, Pleat deletes its own files that are older than the limit or over the total, also the one that it writes to. Before the settings are read, it deletes nothing.
4. Keys `logs.days` (1 to 365, default 7) and `logs.size` (whole MB, 1 to 1000, default 25). A change applies at the next look for old files.
5. `PLEAT_LOG_DIR` names another folder, for the smoke suite.

Decided here: Pleat never reads an entry, so the format can change. The same message with the same fields is written once a minute at most, as long as it is one of the last 256 different ones, and the next one has the count of the ones left out, since a failure to paint comes with every frame.

Not in 14a: crash reports, metrics, a view of the logs; messages of the instance endpoint, which stay on standard error.
Verification: the tests above on Linux and Windows; the smoke case on X11, Wayland and Windows.
Needs OK: none.

#### 14b. Crash reports (R-040, a part of AC-040)
Depends on: 14a
Evidence first: unit tests in `pleat-logs`: a report has the version, the system, the time, the thread, the place and the calls; it has no message that was put together, since that can quote the text; it is there also when the thread that crashed holds the log, and old files go then too; an old one goes as a log does. A smoke case: Pleat panics with the text of the document in the message, and the report and the log do not have it.
Work:

1. A panic writes `logs/crash-<time>-<process>-<count>.txt`, a text for a person, and an entry that names it. If the thread that writes the entries is the one that panics, there is only the report. Standard error has the panic as before, then the path of the report. The process then ends, as before.
2. A message that is a constant of the source is in the report. Another one is left out.
3. The limits of the logs count the reports too.

Decided here: a release has no names of functions, so a report has the addresses of the calls and that of `main`. With them, a build of the same version that keeps its symbols gives the names.

Not in 14b: a crash that is no panic, such as a fault in a native plugin or in a driver, a full stack or no memory left. The process cannot safely write after one: a report that is there for certain needs a second process that watches it. 14h writes one from the process itself, which is there most of the time. The system may keep its own report. Also not: a message at the next start that there is a report.
Verification: the tests above on Linux and Windows; the smoke case on X11, Wayland and Windows.
Needs OK: none.

#### 14h. A report of a crash that is no panic (R-040, a part of AC-040)
Status: proposed on 2026-12-27. The owner approved way A on 2026-12-29, with both crates, knowing that `crash-handler` replaces `pthread_create` of the C library in the whole program on Linux and takes locks, so that now and then there is no report or Pleat hangs. Built.
Depends on: 14b
The gap: a fault in a native plugin or a driver, a full stack and an abort ended Pleat without a report. A WASM plugin cannot cause them.

The ways to close it, with the crates that Pleat did not have then, on Linux and Windows (crates.io, 2026-12-27):

| Way | New crates | What it gives | What speaks against it |
| --- | --- | --- | --- |
| A. `crash-handler` 0.8.1 in the process | 2 (with `crash-context` 0.8.1) | A text with the kind of the fault and the place in the code, on both systems, also after a full stack on Linux | It runs in the process that is broken, and it takes locks of its own. Now and then there is no report, and Pleat can hang instead of ending. Its Windows part reserves no stack for itself, so a report of a full stack there is not certain. For an abort, the place is one in the C library on Linux and in the handler on Windows, not the call that ended Pleat |
| B. A second process that writes a minidump: `minidumper` 0.11.0 with A | 18 | The calls of each thread, also when the process is badly broken | A minidump has the memory of the stacks, which can have text of the document: R-040 forbids that. `minidump-writer` can blank most of it on Linux, but `minidumper` does not turn that on, and small numbers and the memory around the fault stay. One more process runs the whole time |
| C. The same with `minidumper-child` 0.7.1 | 18 | As B, with less code of our own | As B, with older versions of the same crates |
| D. Our own handlers through `libc` and `windows-sys` | 0 | As A, with the same limits | About 1,600 lines of code in A for the two systems, much of it unsafe, such as the second stack of each thread, would be ours to prove |

Recommended: A, for a report that is there most of the time. 14b says that a second process has to write such a report, since the broken one cannot do it safely. That stays true: A gives up the certainty, not the promise of R-040, because its report has only numbers and the names of the modules that Pleat knows. B and C are no way to go on from A: a minidump cannot keep that promise as it is. `crash-handler` is MIT or Apache-2.0, `crash-context` is MIT; both are older than 14 days.

How A works: at the start Pleat opens `logs/crash-<time>-<process>-fault.txt` and writes the version and the system into it, with the place in memory of the program and of each native plugin when it is loaded. A normal end removes the file. A fault adds its kind, the address of the instruction and, for a wrong access, the address that it wanted. The code of Pleat for that allocates nothing and takes no lock; the one of `crash-handler` around it takes one. The system then ends the process as it does today, with its own report if it keeps one. The next start keeps a file that has a fault, by the rules of 14b, and removes one that has only its beginning and whose process is gone.
Evidence first: a native test plugin that reads a wrong address, one that fills the stack, also on a thread of its own, and one that aborts, each on X11, Wayland and Windows: Pleat ends, the report is there with the kind of the fault, and with the place in the plugin except for an abort, and fixture secrets in the document, in the clipboard and on the stack are not in it. If the full stack gives no report on Windows, the plan says so as a limit.

Decided here:

- The process holds a lock on its file as long as it runs. So the next start knows that a process is gone, also when another one has its number now, and `logs.days` and `logs.size` delete no file that a running Pleat may still need. On a file system without locks, a file that has only its beginning stays until it is too old.
- 14b names its report in the log when Pleat crashes. The handler cannot do that, so the next start does, once for each report, and notes it in the file. The window says nothing, as in 14b.
- A panic ends with an abort. It has the report of 14b, so that of 14h goes.
- The handler lets the ones before it go on, so standard error has the message of Rust about a full stack as before.
- On Linux, a wrong access within 64 KiB of the stack pointer is called a full stack.

Measured on 2026-12-29 on Linux, with 50 runs of each fault on X11 and on Wayland: 400 reports, none missing, no hang. 50 more runs on X11 with eight threads that read a wrong address at the same time, and 50 with a broken heap before the abort, gave 100 reports and no hang.

Limits:

- A hang or a missing report stays possible, since `crash-handler` takes a lock and, when two threads break at once, can ask for memory. The runs above did not show one.
- On Windows only CI runs the faults. A full stack may leave no report there. An abort of a plugin that has its own C library is expected to leave none, since the handler is that of the C library of Pleat; an abort of Pleat itself does not reach the handler at all. The suite prints `not checked` for these, and fails only if the wrong address leaves none or if Pleat does not end.
- A fault while the system loads a plugin, before its entry function, has an address, but no line says where the plugin is.
- An address can come from memory that was written over, so the wanted address or that of the instruction can be up to 8 bytes of a text, as a number.
- While the handler runs, `crash-handler` lets each process of the same user read the memory of Pleat, on a Linux that forbids it otherwise.
- A kill, no memory left on Linux and a fault after the normal end leave nothing.
Verification: the tests of `pleat-os` and `pleat-logs` on Linux and Windows; `scripts/smoke-faults.sh`, which the smoke suite runs, on X11, Wayland and Windows. Each start in it has 60 s, so that one that hangs fails.
Needs OK: given on 2026-12-29, see above.

#### 14c. Metrics and a profile (R-040)
Depends on: 14b
Evidence first: unit tests in `pleat-plugins`: a plugin has the starts, calls, failed calls, time, fuel and memory of its own calls, also those of a background job; a profile begins at nothing while the metrics go on; an instance that is gone has no memory. A smoke case: a plugin runs, and both documents name what it used and have no text of the document.
Work:

1. The host counts for each plugin: how often it started and how long the last start took, from its file to the end of `activate`; the calls and how many failed; their time and the longest one; the fuel of WASM; the memory after the last call. The time of a call has that of the services which it calls.
2. The command `pleat.show-plugin-metrics` shows them as a new document, for each installed plugin of the window.
3. The command `pleat.toggle-profile` starts a profile, and ends it at the second run. Its document has the same for the plugins that ran meanwhile, and how many texts Pleat drew and how long that took.

Decided here: both are untitled documents, so that a user can search, copy and save them; nothing is written by itself. They have no shortcut.

Not in 14c: the memory and the fuel of a native plugin, which the host cannot know; a job that never returned; what a plugin used before the window started its plugins anew.
Verification: the tests above on Linux and Windows; the smoke case on X11, Wayland and Windows.
Needs OK: none.

#### 14e. Keyboard-only workflows (R-039a, a part of AC-039a)
Depends on: 12h
Evidence first: a smoke case that runs each common workflow with keys alone: open, select, edit, undo, save, save as, close, switch tab and pane, palette, dialog, document list and a banner of a plugin. The suite refuses the case if a step is anything else than a key, typed text, a check or the answer of a dialog of the system.
Work:

1. The answer of a script also takes the place of the Open dialog, as it does for Save As.
2. Command `pleat.close-banner`, without a shortcut: until now only the mouse could close the banner of a disabled plugin. The palette had Enable already.

Not in 14e: the search, which comes with 13; the keys of the dialogs of the system.
Verification: the smoke case on X11, Wayland and Windows.
Needs OK: none.

## Phase E: release readiness

#### 14d. The table of UI strings (R-039a, a part of AC-039a)
Depends on: 14e
Evidence first: a test that reads the tokens of each source file of the crate `pleat` and fails on a text for the user outside the table, with its file and line; tests of that test, with one text for each place that it must see and each that it must leave alone. The smoke cases and the unit tests keep the texts as they were, so they prove the move.
Work:

1. `crates/pleat/src/strings.rs` has each text that a window shows and that the command line answers. A text with values is a function, so the compiler checks the values, and an unused text is an error.
2. The check is a test of `pleat`, so `cargo test --workspace` runs it on Linux and Windows.

Decided here: the table is a source file that is built in, not a file beside the program; another language (R-039b) can replace it then. A text of the user is one with a space between words, one with a word that begins with a capital letter, or any word that is the child of an element. One word in small letters that reaches the window another way is not found. Outside of the check stay the log and the lines on standard error, which are for a developer, the smoke driver and the benchmark.

Not in 14d: the texts of the other crates that a message of the window has inside, such as the errors of `pleat-files`, `pleat-config` and `pleat-plugins`, and the texts of the operating system. AC-039a is not proved before those of the other crates have a table too.
Verification: the check, which fails on the code before the move; all smoke cases on X11, Wayland and Windows.
Needs OK: none.

#### 14f. The texts of the libraries (R-039a, a part of AC-039a)
Depends on: 14d
Evidence first: the check of 14d reads the sources of each crate that has its texts in the table, and a second test fails on a text of the table that no crate uses.
Work:

1. The table moves from the crate `pleat` to the crate `pleat-strings`, without a UI and without a dependency. It has a part for each crate: `shell`, `config`, `files`, `images`, `instance` and `native`.
2. `pleat-config`, `pleat-files`, `pleat-images`, `pleat-instance` and `pleat-native` take their messages from it.

Decided here: one crate for the whole table, since R-039a asks for one; it adds a small dependency to each crate that has messages. A name that is the same in each language stays where it is: encodings, whose names the recovery files have too, and fonts. So do the errors of `pleat-kernel`.

Not in 14f: the messages of `pleat-plugins` (14g). The texts of the operating system and of other libraries inside a message stay as they are.
Verification: both checks; the unit tests and the smoke cases, whose texts did not change, on X11, Wayland and Windows.
Needs OK: none.

#### 14g. The texts of the plugin host (R-039a, a part of AC-039a)
Depends on: 14f
Evidence first: the check of 14f reads `pleat-plugins` too, and fails on the code before the move.
Work: the part `plugins` of the table has what the window says about a plugin: errors of a call, problems, limits, missing or failed dependencies, a file that is not trusted, and each reason for which the host refuses a file, a request or an answer.

Decided here: the reasons are in the table although a plugin can get one through `error_get`, because the same checks read the file and the answers of a plugin, and then only the user sees the reason.

Not in 14g: the reasons of `pleat-plugin-api`, which a plugin links too and which may have no dependency, and the errors of an edit from `pleat-kernel`. The window shows one inside the message "the plugin's output is wrong: ..", so AC-039a stays open for them after 14g; 14i has them.

Verification: the check; the unit tests and the smoke cases, whose texts did not change, on X11, Wayland and Windows.
Needs OK: none.

#### 14i. The texts of the other crates and of the bundled plugins (R-039a, a part of AC-039a)
Depends on: 14g
Evidence first: the check of 14g reads `pleat-plugin-api`, `pleat-plugin-sdk`, `pleat-kernel`, `pleat-os` and the bundled plugins (`plugins/`) too, and fails on the code before the move. A test fails on a member of `crates/` or `plugins/` that the check neither reads nor names, with the reason, as one without texts for a user.
Work: the parts `plugin_api`, `plugin_sdk`, `kernel`, `os`, `file_explorer`, `markdown`, `search` and `workspace` of the table have their texts, with the same wording.

Decided here: `pleat-plugin-api` may have no dependency (AC-013) and `pleat-plugin-sdk` only that one (AC-017), so each builds `texts.rs` and the file of its part in as private modules with `#[path]`; `pleat-strings` has the same files as modules, so there is one table. The kernel, `pleat-os` and the plugins depend on `pleat-strings`, which also builds for WASM. The errors of `pleat-kernel`, which 14f left where they were, move too, since the window can show them. Of `pleat-os`, the one message that can reach a user moves; the ones of the key injection, which only the benchmark uses, stay, and the check names each. The names of programming languages, a keyword of Rust and the word that `regex-automata` puts before its message stay too.

The names in the `plugin.json` of a plugin, such as "File explorer", are not in the table: they are data of the plugin, outside the code, which each plugin brings for itself, also one of others.

Verification: the check; the unit tests, whose texts did not change; the smoke cases on X11 and Wayland; the WASM build of the bundled plugins; `scripts/check-api-deps.sh`; `scripts/check-guide.sh`.
Needs OK: none.

### 15. Distribution and release gates (R-001, R-002, R-003, R-038a, R-041, R-042, R-043, R-044)
Depends on: 8, 13, 14

| Slice | What someone can do after it | Depends on |
| --- | --- | --- |
| 15a | Build the portable archive with one command, unpack it and use all bundled plugins; CI starts Pleat from it on each system (AC-045, a part of AC-001 and AC-002) | 13 |
| 15b | Read the licenses of everything that the archive holds (the rest of AC-043) | 15a |
| 15c | Turn off, delete and restore each bundled plugin; use a read-only installation; see that Pleat writes nowhere else (AC-002, AC-001 on Linux) | 15a |
| 15d | See in CI that a pull request makes the archive more than 5 % larger (AC-042, the rest of the size gate) | 15b, 15c |
| 15e | Check a signed release manifest with `minisign` and with Pleat's verifier (AC-038a), with keys of the tests | 15a |
| 15f | Read in `docs/evidence.md` how each criterion is proved, with mutation and fuzz runs (AC-044) | 15e |
| 15g | The runs of the owner, below | 15f |

The size gate comes after what makes the archive larger, since a larger archive then needs an exception with the OK of the owner.

15g holds the wall-clock regression runs on the reference machine, the keystroke run on the notebook at 60 Hz with real keys (D-019), the platform matrix with Windows 11 on the notebook of the owner, the audits there with Process Monitor (what Pleat writes, AC-001, and that no diagnostics case uses the network, AC-040), and the release-gate check from 8f (AC-047): on Windows, a second local account can neither open the endpoint of a running Pleat nor, holding its name first, get a byte from a launch, which says so and ends.

Needs OK: the owner creates the Ed25519 release key; the owner runs the reference-machine measurements, the Windows manual E2E and AC-001 portability run (dual boot), and the Windows 11 notebook smoke run; release itself is owner-only.

#### 15a. The portable archive (AC-045, a part of AC-001 and AC-002)
Depends on: 13
Evidence first: unit tests of the generated `pleat.toml`, read as Pleat reads it; `scripts/smoke-archive.sh` unpacks the archive, starts Pleat with no other setting, uses each bundled plugin, then moves the folder and finds the settings, the session and the workspace again.
Work:

1. `scripts/package.sh <folder>` builds the program and the bundled plugins and writes `pleat-<version>-<system>-x64.tar.gz`, or `.zip` on Windows. The same files of the same commit give the same bytes on Linux.
2. The tool `pleat-package` writes the `pleat.toml` from the plugin files: the digest of each file, and as grants all capabilities that its manifest asks for. A plugin without a trigger is eager, since nothing else starts it. A file that is no WASM plugin stops the archive.
3. CI builds the archive with this script and starts Pleat from it on each entry of the smoke matrix.

Not in 15a: the notices, the manifest, the size gate.
Verification: the tests above on X11, Wayland and Windows.
Needs OK: none.

#### 15b. The licenses of others (the rest of AC-043)
Depends on: 15a
Evidence first: unit tests: a crate that is needed only to build is not listed, a text that several crates have is there once, a license in a folder of a crate is found, and a crate without a license stops the archive. `scripts/smoke-archive.sh` looks for crates of the program, of a plugin and of the standard library in the file.
Work: `pleat-package` reads `cargo tree` for the program and for the plugins, the license files of each crate and of what it has from others, and the notices that the toolchain has for its standard library, and writes `THIRD-PARTY-NOTICES.txt`. No new crate and no new tool.
Limit: the list can name a crate that only runs in the compiler, as a macro, or of which the linker has left nothing in the program.
Verification: the tests above on Linux and Windows.
Needs OK: none.

#### 15c. Without a plugin, and read-only (AC-002, AC-001 on Linux)
Depends on: 15a
Evidence first: `scripts/smoke-archive.sh` turns off, deletes and restores each bundled plugin and edits a document each time; it starts a read-only installation, which says so and saves a document; `strace` finds no write outside the installation and the document.
Work:

1. A plugin with a table in `pleat.toml` and no file is no warning any more: the log has one entry of the new level `info` for each start of Pleat. A file that cannot be read or was refused is still said in the window.
2. If the folder of Pleat refuses new files, every window says what is not kept: settings changes, the session, unsaved edits, plugin data, logs, disabled plugins and the count of failed starts. It keeps none of them then, also where one of their folders alone takes files; what plugins kept before can still be read.

Limits: the audit of the writes on Windows needs Process Monitor, so it is one of the runs of the owner (15g). The CI jobs of Fedora and Bazzite have no `strace` and run as root, so only the Ubuntu jobs do the audit and the read-only start.
Verification: the tests above on X11 and Wayland, and the ones of the plugins on Windows too.
Needs OK: none.

#### 15d. The size of the archive (the rest of the size gate of AC-042)
Depends on: 15b, 15c
Evidence first: `scripts/test-gates.sh`: an archive whose files are 6 % larger than the ones of the baseline is flagged, 5 % is not, and one over 50 MB fails; a row and an approval for the distribution let it pass.
Work: `scripts/size-gate.sh` takes an archive too and counts the files in it. CI builds the archive of the base branch as it builds the base binary, and compares the two on Linux. A flagged one needs a row `Distribution size` in `docs/perf-exceptions.md` and the OK of the owner.
Verification: the tests above on Linux and Windows; CI of the first pull request after it, which has a baseline.
Needs OK: none.

#### 15e. The signed release manifest (R-038a, AC-038a)
Depends on: 15a
Evidence first: unit tests of each refusal, with signatures that minisign made for the tests; `scripts/smoke-archive.sh` compares the manifest of the archive with its files, runs `pleat --verify` and, where minisign is there, signs the manifest with a key of the run.
Work:

1. `release-manifest.toml`: `format = 1`, the version, the commit, the system and each file with its path, with `/`, and its SHA-256. It covers each file of the archive but `pleat.toml`, itself and its signature. `pleat-package` writes it; `pleat-package --release` writes the one of the release page, which lists the archives.
2. `scripts/package.sh` signs it with minisign if `PLEAT_SIGNING_KEY` names the secret key.
3. `pleat --verify` checks the signature, then what the manifest says, then each file. It refuses the list of the archives and one for another system, which the same key signs. It names the entries of `plugins/` that the release does not have, and says that it checks no other extra file. The code is `pleat_plugins::release`.
4. The release key is the one of `docs/trust/release-key.pub` at the build. Without the file, the build has none and verifies nothing.
5. [trust](trust/README.md): the key, signing, the checks of a user and the change of the key.

Limits: `pleat --verify` with the real key and a release that the owner signed waits for the key. A replaced program can lie, so `minisign -V` with a key from elsewhere is the stronger check.
Verification: the tests above on Linux and Windows.
Needs OK: the owner creates the Ed25519 release key.

#### 15f. The evidence (AC-044, the libraries of AC-001)
Depends on: 15d
In two parts. 15f1: the rows of increment 15 in `docs/evidence.md`; `scripts/check-linkage.sh` allows only the libraries of R-003 and DLLs of Windows 11; a test finds a direct dependency without a rationale. 15f2, after 15e: `cargo mutants` on the kernel and the plugin host, and the row of each criterion that is still open.
Verification: the linkage check fails on a program that needs another library; the test names a dependency without a row.
Needs OK: none.

## AC map

An AC is checked in full in the listed increment. Some get partial checks earlier (noted) and some need later UI to complete: AC-008 IME and bidi E2E, AC-013 startup instrumentation, AC-017 live theme, AC-022 and AC-025 UI checks and AC-045 full release build complete once 12 and 13 exist.

| AC | Increment |
| --- | --- |
| AC-001, AC-002, AC-003 | 15 (CI smoke from 4a) |
| AC-004 | 12 |
| AC-005, AC-006 | 7 (slice in 3) |
| AC-008, AC-009, AC-010a, AC-011, AC-047 | 8 |
| AC-012, AC-013, AC-015, AC-019, AC-020, AC-021, AC-025 | 9 (AC-021 document in 6) |
| AC-014, AC-018, AC-022 | 10 |
| AC-016, AC-017, AC-023, AC-024a, AC-045 | 11 |
| AC-026, AC-027, AC-029, AC-030, AC-031, AC-035, AC-036 | 12 |
| AC-028, AC-032a, AC-033, AC-046 | 13 |
| AC-039a, AC-040 | 14 |
| AC-038a, AC-041, AC-042, AC-043, AC-044 | 15 (harness in 2; binary-size gate exists; instruction-count gate in 7; distribution-size gate in 15) |
| AC-048 | 5 |

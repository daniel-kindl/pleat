# Plan: Pleat first release

Issue: none
Specification: [spec.md](spec.md) 0.3.1, APPROVED (requirement text @ 8fee449).
Repository state: bootstrap merged at 33d8322 (workspace, CI gates, no feature code).
Status: DRAFT. A plan does not authorize implementation; each increment starts on the owner's instruction.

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
- Dependency age: Renovate requires 14 days since release. Pin the newest version of each dependency that is at least 14 days old when the increment starts (as of 2026-12-15: gpui 0.3.0 and wasmi 2.0.6 are newer than that). Wasmi 2.x and GPUI licenses are re-verified by `cargo deny`.
- Size gate: the first GPUI dependency grows the binary far beyond 5%. That pull request needs a `docs/perf-exceptions.md` row and the owner's approval comment (R-042). Expect this on most Phase A pull requests.
- Linux CI needs GPUI's system packages (Vulkan, Wayland, X11, xkbcommon, fontconfig, freetype headers) and a headless display (Xvfb, headless Weston, Mesa lavapipe). Windows CI uses WARP.
- Manual measurements need the owner: the Windows install on the reference machine is a dual boot that agents cannot reach, and the Windows 10 22H2 VM does not exist yet.
- No open questions on the spec.

## Phase A: feasibility and contracts

Increments 1, 2 and 6 touch disjoint files and can run in parallel. 3 and 4 can run in parallel after 1.

### 1. Deterministic fixture generator (`fixtures-v1`)
Depends on: none
Tests first: same seed and version give byte-identical output (SHA-256 asserted for small fixtures); line count and line length match the request; generated text is valid UTF-8 LF.
Work: crate `crates/pleat-fixtures` (binary, `publish = false`) that generates the protocol fixtures: 100,000,000-byte UTF-8 LF file with 100-byte lines; 10,000-line and 100,000-line text files. Output under `target/fixtures/`; never committed. Record fixture hashes in a manifest file.
Verification: `cargo test -p pleat-fixtures`; generate twice and compare hashes.
Needs OK: none
Done when: one command regenerates every protocol fixture with stable hashes.

### 2. Benchmark harness and environment manifest
Depends on: none
Tests first: unit tests for the statistics (median, p95, frame-time p95, CPU percent of one core) on fixed samples; manifest serialization round trip; Linux PSS parsing from a sample `smaps_rollup`.
Work: crate `crates/pleat-bench` (binary) that launches a target binary and measures, per the spec's benchmark protocol: cold startup (file-cache eviction via `vmtouch -e` on Linux; documented RAMMap step on Windows), idle memory (Linux PSS of the process tree, Windows private working set, RSS reported), idle CPU (30 s settle, 60 s window), binary and distribution size. Startup end and in-app latency come from instrumentation events that the app writes to a file named by an environment variable (format defined here, implemented in 4). Writes a report with the environment manifest (OS build, kernel, GPU, driver, compositor, power profile, display mode, toolchain, candidate and baseline commits, fixture hashes).
Verification: tests pass; run against the placeholder binary on Linux and get a report.
Needs OK: none
Done when: one command produces a report in the protocol's format on Linux.

### 3. Kernel slice
Depends on: none
Tests first: headless tests for insert, delete, replace, caret movement by grapheme, single selection, undo/redo of one transaction kind; property test against a `String` model (small seed count here; full R-006 suite in increment 7).
Work: crate `crates/pleat-kernel`: a rope-backed (Ropey) buffer with revision numbers, single caret and selection, grapheme navigation (unicode-segmentation), simple undo. No GPUI dependency. This is the real kernel's start, kept minimal.
Verification: `cargo test -p pleat-kernel`; `cargo tree -p pleat-kernel` shows no `gpui`.
Needs OK: none
Done when: the tests pass and the crate has no UI dependency.

### 4. Shell prototype
Depends on: 3 (kernel slice); 2 for the instrumentation event format
Tests first: an automated smoke test (launch, type a fixed string, save, close, compare file) runnable under Xvfb, headless Weston and WARP.
Work: in `crates/pleat`, a GPUI window with a text view over the kernel slice: typing, IME composition, bidi display and caret, clipboard, resize, open/save via the file dialog, clean shutdown, scrolling through the 100,000-line fixture. Instrumentation events: process start, first presented input-ready frame, per-keystroke input timestamp (monotonic, QPC on Windows) and presentation time (Wayland presentation-time, DXGI frame statistics), per-frame times. Wasmi: load one sample WASM module that exports a command (for example, uppercase the selection) through a throwaway prototype interface, marked unstable; increment 9 replaces it with ABI v1. CI: install GPUI system packages, run the smoke test on Linux X11 and Wayland and on Windows.
Verification: smoke test green in CI on all three; `scripts/check-linkage.sh` still passes; size gate passes with an exception entry.
Needs OK: perf exception approval for the size jump (owner comment).
Done when: the prototype runs, is instrumented, and the CI smoke test passes on Linux X11, Linux Wayland and Windows.

### 5. Feasibility run and report (R-048 gate)
Depends on: 1, 2, 4
Tests first: none (measurement increment).
Work: functional checklist (window, text rendering, keyboard, IME with Japanese commit/cancel, bidi Arabic/Latin and Hebrew/Latin caret, clipboard, resize, file dialog, clean shutdown) on every R-003 environment: CI for Ubuntu 22.04/24.04 X11 and Wayland and Windows 11; manual on Bazzite and the Windows dual boot of the reference machine; manual on a Windows 10 22H2 VM. Numeric gates with the prototype profile on both reference installations: startup, idle memory, binary size, idle CPU, keystroke p95, scrolling. Write `docs/feasibility-report.md` with results and manifests.
Verification: the report lists every check with PASS or FAIL and its environment manifest; no check is marked PASS without a recorded run.
Needs OK: owner runs or hosts the Windows dual-boot measurements and provides the Windows 10 22H2 VM; owner records a disposition in the spec for each FAIL.
Done when: the report exists and either every check passes or the owner has recorded dispositions. Phase B starts only then.

### 6. Plugin ABI v1 document (R-021)
Depends on: none (docs only; can run during 1 to 5)
Tests first: golden payload files and a C11 header that compiles with `-std=c11 -Wall -Werror` in CI.
Work: `docs/abi/v1.md`, `pleat_abi.h`, the WASM import/export list and golden payloads: magic/version/size headers, `(pointer, length)` UTF-8 strings, ownership (allocator frees), opaque handles, status codes and messages, binary records for frequent operations with batch variants, UTF-8 JSON messages for infrequent ones, threading, reentrancy, cancellation and maximum lengths per call, metadata sections `pleat.manifest.v1` and `.pleatmd` (`__TEXT,__pleatmd`), capability names of R-014.
Verification: header compiles in CI; independent review by two reviewers finds no blocking issue.
Needs OK: none for writing; the reviewed document is final before increment 9 starts.
Done when: the document, header and golden payloads are merged after independent review.

## Phase B: kernel and persistence (detail after increment 5)

### 7. Kernel complete (R-005, R-006)
Depends on: 5
Work: unified buffer interface, rope backend, a second backend (chunked) for AC-006, word/line/page navigation, injectable clipboard port; full property suite (100 seeds × 1,000 operations per backend).

### 8. Files and persistence (R-008, R-009, R-010a, R-011, R-047)
Depends on: 7
Work: encodings and detection, line-ending and BOM preservation, own UTF-16 encoder, unrepresentable-save handling, atomic save, recovery checkpoints and cap, undo budget, external change handling, single-instance endpoint. Can split into parallel increments per requirement after 7.

## Phase C: plugin platform (detail after increment 6 and 5)

### 9. Plugin host core (R-012, R-013, R-015, R-019, R-020, R-021, R-025)
Depends on: 5, 6
Work: metadata reading without loading code, trust and digests, dependency resolution, API version checks, Wasmi adapter behind the runtime trait, native adapter, ABI conformance and fuzzing.

### 10. Sandboxing and failure handling (R-014, R-022, R-018)
Depends on: 9
Work: capability grants and limits, quarantine, safe mode and startup sentinel, services and events.

### 11. SDK and extension points (R-016, R-017, R-023, R-024a, R-045)
Depends on: 10
Work: Rust SDK, C11 samples (native and wasm32), templates, one fixture per [Initial] extension point, declarative surfaces, external SDK example built outside the workspace.

## Phase D: shell and bundled plugins (detail after increment 5)

### 12. Shell (R-004, R-026, R-027, R-029, R-030, R-031, R-035, R-036)
Depends on: 7, 9
Work: windows, tabs, split panes, configuration and reload, themes and tokens, commands, palette and keymap, session restore, incremental rendering, worker pool and revision checks.

### 13. Bundled plugins (R-028, R-032a, R-033, R-046)
Depends on: 11, 12
Work: file-explorer, workspace, search, markdown, syntax-highlight. The five plugins can be built in parallel.

### 14. Diagnostics and accessibility (R-039a, R-040)
Depends on: 12
Work: structured logs and rotation, crash reports, profiling command, UI string table and lint, keyboard-only workflows.

## Phase E: release readiness

### 15. Distribution and release gates (R-001, R-002, R-003, R-038a, R-041, R-042, R-043, R-044)
Depends on: 8, 13, 14
Work: portable archive layout, release manifest and signing verifier, third-party notices, platform matrix E2E, write and dependency audits, wall-clock regression runs on the reference machine, mutation and fuzz evidence, final evidence matrix.
Needs OK: the owner creates the Ed25519 release key; the owner runs the reference-machine measurements; release itself is owner-only.

## AC map

| AC | Increment |
| --- | --- |
| AC-001, AC-002, AC-003 | 15 (CI smoke from 4) |
| AC-004 | 12 |
| AC-005, AC-006 | 7 (slice in 3) |
| AC-008, AC-009, AC-010a, AC-011, AC-047 | 8 |
| AC-012, AC-013, AC-015, AC-019, AC-020, AC-021, AC-025 | 9 (AC-021 document in 6) |
| AC-014, AC-018, AC-022 | 10 |
| AC-016, AC-017, AC-023, AC-024a, AC-045 | 11 |
| AC-026, AC-027, AC-029, AC-030, AC-031, AC-035, AC-036 | 12 |
| AC-028, AC-032a, AC-033, AC-046 | 13 |
| AC-039a, AC-040 | 14 |
| AC-038a, AC-041, AC-042, AC-043, AC-044 | 15 (harness in 2; deterministic gates already in CI) |
| AC-048 | 5 |

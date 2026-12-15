# Pleat — product and system specification

- Related area/domain: Portable desktop text editing and extensibility
- Complexity: Very High (native desktop UI, large-file editing, third-party binary execution and cross-platform distribution)
- Specification version: 0.3.3
- Status: REVIEWED - AWAITING OWNER APPROVAL (0.3.3). The approved revision 0.3.2 stays authoritative until the owner approves 0.3.3.
- Author: ChatGPT, on behalf of Daniel Kindl (0.1.0); revised by Claude Opus 5.5 as editor (0.2.0–0.3.3)
- Revision date: 2026-12-15
- Approval reference: 0.3.1 and 0.3.2 approved by the owner (Daniel Kindl), explicit approvals in agent session, 2026-12-15; 0.3.3 not yet approved
- Independent review: 0.1.0 and 0.2.0 reviewed by GPT-6.3 Astra and Gemini 4 Neon (REQUEST CHANGES, both rounds); 0.3.0: Astra REQUEST CHANGES (R-047), Neon READY; 0.3.1 @ 8fee449: READY FOR OWNER APPROVAL from GPT-6.3 Astra, Gemini 4 Neon and Claude Opus 5.5 (editor); 0.3.2 @ 77bc432: READY FOR OWNER APPROVAL from Astra, Neon and Claude; 0.3.3 @ f8fa092: READY FOR OWNER APPROVAL from Astra, Neon and Claude
- Approved snapshot: 0.3.2, requirement text `docs/spec.md` @ 77bc432
- Supersedes: 0.3.2 (`docs/spec.md` @ 77bc432), once approved
- Revision reason: 0.3.3: no VMs (D-016): Windows 10 becomes best-effort; R-048 manual checks only on the reference machine and the Windows 11 notebook; other Linux distributions get automated CI evidence. 0.3.2: AC-003 Windows 11 evidence from the owner's notebook.

## 1. Problem statement

The owner wants a fast, lightweight desktop text editor capable of presenting text in multiple useful forms without inheriting the resource consumption or feature burden of a general-purpose IDE. Existing tools motivate the concept, but no comparative performance study establishes a market-wide deficiency. The primary stakeholder is the owner; additional stakeholders are users of the public distribution and third-party plugin authors.

## 2. Goal and intended outcome

Pleat (Portable Lightweight Extensible Advanced Text editor) provides immediate, reliable editing, extensible document rendering, and an opinionated ready-to-use distribution built on an unopinionated core. Users can replace or remove optional functionality without recompiling. Plain text remains authoritative. The application is portable, local-first and usable offline. Performance is an acceptance constraint rather than an optimization deferred until after release.

## 3. Use cases

- Launch the editor from an extracted archive, open a text file, edit and save without installing another runtime.
- Edit Markdown while viewing source, preview or split views; where supported, edit through an inline rendered representation.
- Open a very large log file, navigate and edit supported regions without allocating memory proportional to the entire file.
- Open directories or multi-directory workspaces, search files and restore an earlier session.
- Copy a compatible plugin binary into the installation, grant capabilities through configuration and activate it without recompiling the core.
- Disable a bundled plugin, change its settings or replace a renderer with a third-party alternative.
- Recover unsaved edits after a crash; start in safe mode after a faulty plugin.
- Install an approved, verified update without losing configuration or documents; recover from a failed update.
- Use keyboard navigation, IME and multilingual text on Windows and Linux.

## 4. Scope and boundaries

### Release tags

- [Initial]: required for the first public release. Every [Initial] AC must pass.
- [Foundation]: a contract or constraint that must exist and pass in the first release, even when related features are deferred.
- [Vision]: wider product. Not required for the first release and never represented as shipped before its AC passes.

Each requirement carries exactly one tag. Requirements that 0.1.0 tagged with two scopes are split into `a` and `b` IDs with separate ACs.

### Initial release

Foundation-first: polished editing kernel; GPUI desktop shell; portable distribution; WASM and trusted native plugin support; SDK; tabs and split panes in the core shell; file explorer, workspace management, search, syntax highlighting and Markdown rendering as bundled plugins; configuration, themes and shortcuts; signed release archives; performance and reliability checks.

Curated [Initial] distribution: core executable; bundled plugins `file-explorer`, `workspace`, `search`, `syntax-highlight`, `markdown`; themes `pleat-dark` (default) and `pleat-light`.

### Longer-term scope ([Vision])

Additional renderers (Mermaid, JSON/YAML, CSV), inline rendered editing, exceptionally large-file editing (10 GB+), persistent undo history, background indexing, decentralized plugin discovery, update checking/installation/rollback, localization, screen reader integration, multiple cursors and optional Git, terminal and LSP integration. These are capabilities, not a commitment to a release date.

### Out of scope

A full IDE, mandatory cloud services or accounts, centralized marketplace, automatic dependency downloads, mandatory background updater, remote telemetry, browser-engine-based primary UI, mandatory machine-wide installation, or guaranteed macOS, ARM64 or Windows 10 support. Approval of this specification does not authorize implementation.

### Owner decisions

| ID | Decision | Source |
|---|---|---|
| D-001 | Pleat name, Apache 2.0, public GitHub identity | Owner discussion |
| D-002 | Rust, GPUI without comparative UI evaluations, Cargo workspace monorepo | Owner discussion |
| D-003 | Windows 10/11 and supported Linux LTS, X11/Wayland; x64 primary, ARM64 practical, macOS best-effort | Owner discussion |
| D-004 | Single core executable, separate single-binary plugins, portable adjacent data/configuration; curated distribution | Owner discussion |
| D-005 | Capability-based hybrid WASM/native runtime, Wasmi initially behind replaceable interface; hybrid binary/message contract | Owner discussion |
| D-006 | Lazy/eager lifecycle, hybrid UI, mediated communication, required/optional dependencies and independent API version | Owner discussion |
| D-007 | Hybrid configuration storage/reload, resilient failure handling, safe mode | Owner discussion |
| D-008 | Own headless editing engine using specialized libraries; rope and large-file backing; incremental rendering and hybrid processing/views | Owner discussion |
| D-009 | Configurable history, crash recovery, workspace/session management, unified commands, themes and encoding | Owner discussion |
| D-010 | On-demand search, optional indexing, curated plugin collection and adaptive dark-first UI | Owner discussion |
| D-011 | GitHub Releases, optional update checker, explicit approval, signed official releases, staged updates, rollback | Owner discussion |
| D-012 | Rust SDK and language-independent contracts, decentralized discovery, configurable trust | Owner discussion |
| D-013 | Strict performance budgets with feasibility validation, 5% regression limit, selective dependencies, risk-based testing | Owner discussion |
| D-014 | Progressive accessibility, localization readiness, local diagnostics and no remote telemetry | Owner discussion |
| D-015 | Foundation-first initial release; additional capabilities incrementally | Owner discussion |
| D-016 | Windows 10 becomes best-effort (amends D-003): no Windows 10 test machine; local and manual testing only on the reference machine and the owner's Windows 11 notebook, no VMs; GitHub-hosted CI stays in use | Owner, agent session 2026-12-15 |

The release tags, numeric defaults, platform matrix, benchmark protocol and plugin contracts in this revision are reviewer resolutions of 0.1.0's open questions. They become owner decisions only through owner approval of this exact revision.

### Assumptions

- A-001: Verified. Repository `github.com/daniel-kindl/pleat` at eb4d880 is greenfield: `AGENTS.md`, `LICENSE` (Apache-2.0), `README.md`, `.editorconfig`, `docs/spec.md`; no code, no glossary.
- A-002: Retired. The release boundary is normative in "Release tags" and "Initial release" above.
- A-003: Library candidates in §6 are provisional. AC-043 gates each adoption on pinned version, platform compatibility, license and footprint. Locked: Rust, GPUI, Wasmi as the initial WASM runtime.
- A-004: Retired. The benchmark protocol in §5 is normative.
- A-005: Retired into C-010.

### Accepted risks

- AR-001: The owner keeps the name Pleat despite preliminary trademark conflicts and the occupied `pleat` crate on crates.io. No legal clearance is claimed. Workspace crates set `publish = false`; any crate published later uses an available name such as `pleat-plugin-sdk` (R-045).
- AR-002: GPUI is pre-1.0. Its API can change between versions. Pleat pins one GPUI revision per release and upgrades deliberately; R-048 validates the pinned revision.

### Open questions

None.

### Blockers

None. 0.1.0's blockers are resolved as follows: B-001 by independent review (see header); B-002 by the feasibility gate R-048; B-003 by AR-001; B-004 by the resolutions in this revision.

## 5. Requirements and constraints

Each AC is the acceptance criterion for the same-numbered R. Trace convention: R-NNN -> AC-NNN -> named evidence method. All listed tests are future evidence, not completed checks. Units: MB = 10^6 bytes, GB = 10^9 bytes. Configuration keys named below are the normative defaults; their exact TOML paths are fixed in the configuration reference produced with R-026.

### Product, portability and platform

- R-001 [Initial]: Distribute one core executable and separate single-binary plugins in a portable directory. All application-managed configuration, data, caches, recovery and logs stay under the installation directory. Windows binaries link the C runtime statically; no redistributable, .NET, WebView2 or other runtime is required. Linux binaries are built against glibc 2.35. If the installation directory is not writable, Pleat starts, shows a persistent warning that settings changes, session, recovery, logs, quarantine and the startup sentinel are disabled, and still allows open/edit/save of documents. AC-001: On each R-003 environment: extract the archive as a standard user, launch offline, edit and save, move the directory while stopped, relaunch with settings intact. Write audit (Linux `strace -f -e trace=%file`, Windows Process Monitor) shows zero Pleat-initiated writes outside the installation directory and user-chosen document paths (C-010 exclusions apply). Dependency audit (`ldd`, `dumpbin /dependents`) shows only the system libraries listed in R-003. Read-only installation shows the warning and saves documents. Trace: portability E2E and write audit.
- R-002 [Initial]: Ship the curated distribution in §4. Any bundled plugin can be disabled in configuration or removed from `plugins/` without recompilation. AC-002: For each bundled plugin: disable it, restart, verify plain editing works and its commands, menus and panels are absent; delete its binary, restart, same result plus no error beyond one informational log entry; restore it and verify its function returns. Trace: distribution E2E.
- R-003 [Initial]: Supported x64 matrix: Windows 11 24H2 (build 26100) or later with a DirectX 11 GPU; Ubuntu 22.04 LTS and 24.04 LTS on X11 and Wayland, and Fedora 45 / Bazzite 45 on Wayland, with a Vulkan 1.3 driver. Required Linux system libraries: glibc ≥ 2.35 (including libm, libdl, libpthread, librt), libgcc_s, Vulkan loader, libxkbcommon, Wayland client, X11/xcb, fontconfig, freetype. Required Windows libraries: only DLLs present in a default Windows 11 24H2 installation (Win32, DirectX 11, DXGI, DirectWrite, Direct2D); no VCRUNTIME*/MSVCP* or third-party DLLs. ARM64, macOS and Windows 10 are best-effort and reported separately, never as supported (D-016). AC-003: Release artifacts exist for Windows x64 and Linux x64. Automated smoke E2E (launch, type, save, close) passes on each matrix entry: Linux in CI with Xvfb and headless Weston on Mesa lavapipe; Windows 11 24H2 or later on the owner's physical Windows 11 notebook, run locally per release candidate and at the R-048 gate. GitHub-hosted Windows Server runners also run it on every pull request; that run is extra coverage, not Windows 11 evidence. Per release candidate, manual E2E with real GPU and input on the reference machine (Windows dual-boot and Bazzite). Results record OS build, GPU and driver. Trace: CI matrix and release checklist.
- R-004 [Initial]: Dark-first, minimal, adaptive UI. Default theme `pleat-dark`; `pleat-light` and user themes selectable live. Controls of a plugin appear only while the plugin is enabled and its context applies. AC-004: Fresh start uses `pleat-dark`; both bundled themes meet WCAG 2.1 AA text contrast (≥ 4.5:1 for body text, checked from theme tokens). At 1280×720 and at 100% and 150% scaling, no controls overlap and all editing controls are reachable. Opening a `.txt` file shows no Markdown preview controls. Theme switch applies without restart. Trace: UI E2E, token contrast check, screenshot review.

### Editing and persistence

- R-005 [Initial]: Headless editing engine supports insert, delete, replace, single selection with one caret, navigation by character, grapheme, word, line and page, clipboard through an injectable port, undo/redo and file open/save, all without GPUI. Multiple cursors are [Vision]. AC-005: Headless tests with an in-memory clipboard reproduce edits, caret and selection positions, undo/redo and byte-exact file round trips; the kernel crate has no `gpui` dependency (`cargo tree`). Trace: unit and property tests.
- R-006 [Foundation]: Text storage uses a rope by default behind a unified buffer interface; other backends (mapped or chunked) implement the same interface. AC-006: 100 seeded runs × 1,000 random operations per backend; after every operation text, selection and undo/redo state equal a `String`-based reference model. A second backend passes the same suite without changes to public edit semantics. Trace: property and contract tests.
- R-007 [Vision]: Files of 10 GB and larger support navigation and insert/delete/replace without full-file allocation. AC-007: On deterministic 10 GB and 20 GB UTF-8 fixtures: navigate to start, middle and end; insert, delete and replace at each; save; SHA-256 of the result equals the expected output. Peak memory stays ≤ 256 MB above idle (Linux PSS, Windows private working set). Unsupported operations are listed in the documentation and refused with a message, never silently truncated. Trace: large-file E2E and benchmark.
- R-008 [Initial]: UTF-8 internally. Grapheme-aware caret movement and deletion. IME composition on Windows and Linux. Bidirectional text displays in visual order with logical-order storage and correct caret movement. Supported encodings: UTF-8 with and without BOM, UTF-16LE and UTF-16BE with BOM, Windows-1252, Shift_JIS, GB18030, EUC-KR. Detection order: BOM, valid UTF-8, then chardetng guess; the user can reopen with an explicit encoding. Line endings LF, CRLF and CR, including mixed, and BOM presence are preserved unless the user converts them. A save whose text cannot be represented in the target encoding aborts before touching the file, names the first unrepresentable character and line, and offers Save as UTF-8 or cancel. Files with invalid bytes for the chosen encoding open read-only with a warning and are never rewritten implicitly. AC-008: Byte-exact round trip of a fixture per encoding and line-ending style; pinned Unicode 16 grapheme break test data passes; combining characters, ZWJ emoji and mixed Arabic/Latin and Hebrew/Latin lines show correct caret movement; Japanese IME commit and cancel on Windows and Linux; a fixture with invalid bytes opens read-only with a warning; unrepresentable save leaves the target file byte-identical. Trace: encoding/Unicode tests and platform E2E.
- R-009 [Initial]: Explicit save by default. Saves are atomic: write a temporary file in the target directory, flush to disk, rename over the target (Windows: `ReplaceFileW` for an existing target, `MoveFileExW` for a new one), preserving file permissions. Crash recovery is on by default: each dirty document, including untitled ones, is checkpointed 2 s after the last edit and at most 5 s after any edit during continuous typing, and on focus loss. Checkpoints are flushed to disk. Recovery storage cap 256 MB (configurable); eviction removes checkpoints of closed or saved documents first, then older revisions of dirty documents, and never the latest checkpoint of a dirty document. If eviction cannot free enough space, existing checkpoints stay, the new checkpoint is skipped, and a persistent warning names the documents whose latest edits are unprotected; checkpointing resumes when space is available. Optional autosave is off by default; when on, it saves 30 s after the last edit and never resolves a conflict (R-011). AC-009: Kill the process 6 s after the last edit; relaunch offers recovery with the latest text; the original file is unchanged. Kill during a save leaves either the old or the new file complete. With autosave on, verify it saves 30 s after the last edit and does not overwrite an R-011 conflict. Fill the cap and verify eviction order; fill it with latest checkpoints of dirty documents and verify the skip, the warning naming the documents, and resumed checkpointing after space is freed. Failed write keeps the buffer dirty and recoverable with an error naming the path and reason. Trace: fault-injection E2E.
- R-010a [Initial]: Session undo/redo per document with a default budget of 64 MB (configurable); over budget, the oldest complete transactions are evicted; the current text never changes. History does not survive closing the document. AC-010a: Property test: without eviction, full undo restores the original text; after eviction, full undo restores the state immediately before the oldest retained transaction; full redo restores the final text in both cases; exceeding the budget evicts oldest transactions first; reopen a closed document and verify empty history. Trace: property tests.
- R-010b [Vision]: Optional persistent undo history with configured storage limits. AC-010b: With persistence on, close and reopen a document and undo to its original text; with the file changed externally, persisted history is discarded with a notice. Trace: persistence tests.
- R-011 [Foundation]: External changes, write failures and malformed content never silently destroy unsaved work. Pleat watches open files and checks the file's modification time and size before each save. Clean buffer changed externally: reload and show a notification (configurable to prompt). Dirty buffer changed externally: keep the edits and show a banner with Compare, Reload (requires confirmation of discarding edits), Save As and Overwrite. File deleted externally: keep the buffer, mark it dirty and deleted. Read-only path, permission error or disk full: keep the buffer dirty, show an error naming path and reason, offer Save As. AC-011: Simulate each case; verify the stated behavior, that no edit is lost, and that saving after a conflict happens only through an explicit user choice. Trace: failure E2E.
- R-047 [Foundation]: One Pleat process per installation directory. A second launch against the same directory forwards its arguments to the running process through a local endpoint keyed by the hash of the canonical installation path (Linux: abstract Unix domain socket; both peers verify credentials before exchanging application data and close connections from other users; if another user holds the endpoint, the launch shows an error and does not run; Windows: named pipe restricted to the current user) and exits. Binding the endpoint is the instance lock: the OS releases it when the process ends, so no lock file exists and a read-only installation works; the running process opens the files in a new or existing window. If forwarding fails, the second launch shows an error and writes no shared state. Separate installation directories are independent; the same document can be open in both, and R-011 handles the resulting external changes. Within one process, one canonical path maps to one buffer. AC-047: Launch twice with a file argument and verify forwarding; kill the first process and verify the next launch becomes the running process; repeat forwarding from a read-only installation; a different user cannot forward arguments or receive application data (on Linux both peers verify credentials before exchanging application data and close unauthorized connections); open one file from two installations, save in one, verify R-011 behavior in the other. Trace: multi-instance E2E.

### Plugin execution and contracts

- R-012 [Initial]: A plugin is one WASM core module or one native dynamic library. Both expose the same logical API through backend-specific binary interfaces defined in R-021. AC-012: Equivalent sample plugins in WASM and native form register and execute the same command through the host contract with identical observable results; a binary with a wrong format, architecture or ABI version fails with a diagnostic naming the plugin and the reason. Trace: SDK conformance tests.
- R-013 [Initial]: Wasmi is the initial WASM runtime behind an internal runtime trait; the engine is created only when the first WASM plugin activates. The WASM contract uses core modules only, without the Component Model. AC-013: `cargo tree` shows no `wasmi` dependency in the public API and SDK crates; startup instrumentation shows zero Wasmi engine or store creations when no WASM plugin is eager. Trace: instrumentation and dependency check.
- R-014 [Initial]: Plugins declare capabilities; configuration grants them; everything else is denied. Initial capability vocabulary: `document.read`, `document.edit`, `workspace.read`, `workspace.write`, `fs.read`, `fs.write` (both scoped to granted directories), `clipboard.read`, `clipboard.write`, `ui.render`, `commands.register`, `events.subscribe`, `events.publish`, `services.provide`, `services.call`, `jobs.spawn`, `storage.private`, `network.http` (scoped to granted origins; off by default). WASM modules get no WASI or ambient access; every host call checks grants. Default WASM limits per plugin, configurable: one instance, linear memory ≤ 64 MB, tables ≤ 4,096 elements, 10,000,000 fuel per interactive call, 1,000,000,000 fuel per background job call, messages ≤ 1 MB. Limit exhaustion traps the call and returns a diagnostic; the editor continues. Native plugins are not sandboxed; their declared capabilities are advisory and shown to the user; they load only when trusted (R-025). AC-014: A malicious WASM fixture attempts each undeclared and each declared-but-ungranted capability and is denied; infinite loop, memory growth past the limit and an oversized message each fail contained while typing continues and documents stay unchanged; an untrusted native plugin is not loaded. Trace: security and fault tests.
- R-015 [Initial]: Lifecycle is configuration-driven: disabled, eager (activate at startup) or lazy. Lazy triggers: `on_command:<id>`, `on_language:<id>`, `on_extension:<ext>`, `on_view:<mode>`, `on_service:<id>`. Metadata (manifest) is read without executing plugin code: WASM custom section `pleat.manifest.v1`; native plugins a read-only section named `.pleatmd` (ELF, PE; Mach-O `__TEXT,__pleatmd`), parsed from the file without `dlopen`/`LoadLibrary`. Integrity and trust checks (R-025) run before any code is loaded. AC-015: Instrumented sample plugin: disabled never initializes; eager initializes at startup; lazy initializes on its first trigger only. A native fixture with a load-time initializer that writes a sentinel file shows no sentinel after metadata discovery and after a failed trust check. Trace: lifecycle tests.
- R-016 [Foundation]: Extension points functional in [Initial]: commands, shortcuts, syntax highlighting, text transforms, host UI panels, declarative custom surfaces (R-017), themes, source/preview/split renderers, file-type handlers, workspace providers, mediated events, versioned services and cancellable background jobs. [Vision]: inline rendered editing with source mapping. AC-016: One SDK conformance fixture per [Initial] extension point registers and exercises it; the API documentation lists the [Vision] points as unavailable. Trace: contract tests.
- R-017 [Initial]: Plugins build UI from shared host components and from declarative custom surfaces: a retained tree of styled text runs, layout containers, borders, tables and local images (PNG, SVG) rendered by the host. Both inherit theme tokens. No GPUI type, handle or callback crosses the plugin boundary. AC-017: A sample plugin renders a host panel and a custom surface; a live theme change updates both; `cargo tree` shows no `gpui` dependency in SDK and ABI crates. Trace: UI and API conformance.
- R-018 [Initial]: The core mediates inter-plugin events and versioned services. A service call requires the caller's `services.call` grant and a provider registered under a compatible version. AC-018: Two plugins communicate through a service and an event without a binary dependency on each other; calling an unregistered, incompatible-version or ungranted service returns a typed error and both plugins remain usable; a stale handle returns a typed error. Trace: integration and security tests.
- R-019 [Initial]: Manifests declare required and optional dependencies with SemVer ranges. Duplicate plugin IDs: neither loads, diagnostic shown. Missing or incompatible required dependency: the dependent plugin does not load. Missing optional dependency: the plugin loads with reduced function. Cycles of required dependencies block every plugin in the cycle; optional edges in a cycle are ignored with a diagnostic. Nothing is downloaded. AC-019: Graph fixtures cover each case; unrelated plugins stay usable in all of them. Trace: dependency graph fixtures.
- R-020 [Initial]: The plugin API has its own SemVer. While `0.x`, host and plugin must match `0.MINOR`. From `1.0`, the plugin's API major must equal the host's and its required minor must be ≤ the host's. Compatibility is checked from metadata before any code loads. From 1.0, deprecated API stays functional until the next major version and for at least 6 months after the deprecation notice, and emits a diagnostic when used. AC-020: Compatible fixture versions load; incompatible ones fail before execution; the published compatibility matrix lists host and API versions per release; with a controlled clock and version fixtures, a deprecated call stays functional and emits a diagnostic until both removal conditions are met. Trace: API compatibility suite.
- R-021 [Foundation]: Binary contract rules: C calling convention for native; WASM linear-memory offsets and lengths; fixed-width integers; opaque handles; every table and struct starts with a magic number, ABI version and size; strings are `(pointer, length)` UTF-8; the side that allocates frees; no Rust types, GPUI types, unwinding or cross-allocator frees cross the boundary; numeric status codes plus an error message. Frequent operations (text reads, edits, highlight spans, render trees) use versioned binary records with batch variants; infrequent operations (registration, settings, service discovery) use versioned UTF-8 JSON messages. Threading, reentrancy, cancellation and maximum lengths are specified per call. The exact layouts are a versioned deliverable: `docs/abi/v1.md`, `pleat_abi.h`, the WASM import/export list and golden payloads. It is produced and independently reviewed before any plugin runtime code beyond R-048's prototype is written. AC-021: Rust and C11 fixtures exchange valid and malformed payloads (bad magic, version, size, lengths, invalid UTF-8, stale handles); the host rejects malformed ones without out-of-bounds reads (fuzzing under AddressSanitizer for 1 hour per entry point without findings); allocation and release counts balance. Trace: ABI conformance and fuzzing.
- R-022 [Initial]: Plugin failures are isolated where possible and recorded in the local log. A plugin with 3 failures (traps, activation errors or limit exhaustion) within 10 minutes is quarantined: disabled and recorded in `data/quarantine.toml` until the user re-enables it in settings. A startup sentinel detects 2 consecutive startups that did not reach a ready state and offers safe mode on the next launch. `--safe-mode` starts without any optional plugin and without changing configuration. A native plugin crash may terminate the process. AC-022: Trap a WASM plugin while typing; the editor stays usable and the edit is kept. Three failures in 10 minutes quarantine the plugin, which persists across restart until re-enabled. Two simulated crashed startups produce the safe-mode offer; `--safe-mode` loads no optional plugin. Trace: fault injection.
- R-023 [Initial]: Distribute a Rust SDK, the ABI documentation of R-021, plugin templates and sample plugins. The non-Rust reference language is C11, for both native and `wasm32` (clang). AC-023: In a clean environment, following only the published documentation, build a Rust plugin and a C11 plugin and load both in a release build without modifying the core. Trace: clean-environment SDK E2E.
- R-024a [Initial]: Manual plugin installation: copy the binary (and, under the `signed` policy, its detached `<binary>.minisig`) into `plugins/`, add configuration, restart. No network access. AC-024a: Install a plugin offline by copy and configuration; it passes R-025 checks and activates. Trace: offline E2E.
- R-024b [Vision]: Optional decentralized discovery of plugins published as GitHub releases, only after the user approves each network request. AC-024b: With discovery off, no network request occurs; with it on, the manifest is fetched only after approval and checked for compatibility before download. Trace: discovery E2E and network audit.
- R-025 [Initial]: Plugin integrity and trust. Trust policy, configurable: `digest` (default) requires the binary's SHA-256 to match the digest recorded in configuration when the user installed it; `signed` requires a valid detached Ed25519 signature (`<binary>.minisig`, minisign format, next to the binary) from a publisher key the user configured. Official bundled plugins are listed with their digests in the signed release manifest (R-038a) and trusted by default; a bundled native plugin ships with `native_trusted = true` bound to its manifest digest in the curated `pleat.toml`. Native plugins additionally require `native_trusted = true` for that plugin and digest. A digest proves integrity, not publisher identity, and the UI says so. AC-025: A modified binary fails verification and does not load; an unknown signature is rejected under `signed`; a native plugin without explicit trust does not load; UI wording for digest-only trust is checked. Trace: security fixtures.

### Configuration, workspace and commands

- R-026 [Initial]: `pleat.toml` holds activation, permissions, trust and lifecycle; `config/plugins/<id>.toml` holds plugin settings. Precedence: built-in defaults < `pleat.toml` / plugin files < command-line flags. Unknown keys produce a warning, not a failure. An invalid file on reload keeps the previous valid state and shows the file, line and reason. A configuration reference document lists every key, type and default. AC-026: Edit each layer and observe the change; introduce a syntax error and an invalid value and verify the previous state stays with a diagnostic. Trace: configuration tests.
- R-027 [Initial]: Theme, shortcut and settings declared reloadable apply within 1 s of saving the file, without losing text. A revoked WASM grant applies before that plugin's next host call. Enabling a plugin, changing eager/lazy mode, replacing a binary and changing native trust need a restart; disabling a loaded plugin removes its commands and UI at once (a native library unloads only at restart). AC-027: Change theme and shortcut while typing and verify they apply within 1 s; revoke a grant and verify the next call is denied; replace a loaded native binary on disk (on Windows by rename-and-place) and verify a restart prompt and no unload. Trace: reload E2E.
- R-028 [Initial]: The core shell provides windows, tabs and split panes. The `file-explorer` plugin shows directory trees; the `workspace` plugin manages persistent multi-directory workspaces. AC-028: Open files from two directories in one workspace, split the view, restart and see the workspace restored; disable `workspace` and `file-explorer` and verify files still open, edit and save from the command line and file dialog. Trace: workspace E2E.
- R-029 [Initial]: Session restoration is on in the curated defaults: windows, tabs, layout, caret and scroll position. Documents load lazily: only documents visible in a pane load at startup. A restored tab whose file is missing shows a placeholder. AC-029: Restore a 100-tab session of 1 MB fixtures; file-read instrumentation shows reads only for visible documents; activating a tab loads it; a deleted file shows a placeholder. Trace: session E2E and I/O instrumentation.
- R-030 [Initial]: Core and plugin commands share one registry, invoked through a command palette and shortcuts. Shortcuts are contextual. Precedence: more specific context > less specific context > global; within the same context, user binding > core default > plugin binding; plugin-versus-plugin ties disable both bindings and report the conflict in the keymap settings. AC-030: A plugin command runs from palette and shortcut; fixtures for each precedence rule give the stated winner; a tie is reported and neither binding fires. Trace: command tests.
- R-031 [Initial]: Shared design tokens; themes in TOML; plugins style their UI through tokens and may add namespaced tokens; live switching. AC-031: Change a token in a theme file and see core and plugin surfaces update without restart. Trace: visual and configuration tests.
- R-032a [Initial]: The `search` plugin provides on-demand plain and regex search in documents and workspaces, using a linear-time regex engine. Results list file, line and column, ordered by workspace root order, then relative path with `/` separators in UTF-8 byte order, then line and column. Invalid regex and unreadable files produce messages, not failures. Cancellation stops all work within 250 ms. No indexer runs. AC-032a: A fixture workspace of 10,000 files / 100 MB gives exactly the expected ordered match list; invalid regex and unreadable files report; cancel mid-search and measure stop time; no background index process or file exists. Trace: search integration and resource tests.
- R-032b [Vision]: Optional background indexing, off by default. AC-032b: Enable indexing, modify files and verify results reflect the changes; disable it and verify the index stops and its storage is removable. Trace: indexing tests.

### Document rendering and processing

- R-033 [Initial]: Plain text is authoritative across source and rendered views. The `markdown` plugin renders CommonMark plus GFM tables, task lists, strikethrough and autolinks in source, preview and split modes. Raw HTML displays as inert text. Preview never runs scripts and never fetches remote resources; local images relative to the document display. AC-033: The pinned CommonMark spec test corpus passes against the base parser with extensions off and raw HTML passed through; the plugin's raw HTML output is checked separately as escaped, inert text, and GFM extensions against pinned fixtures; edit source and see preview update; switch modes and save without byte changes beyond the edits; fixtures with scripts, raw HTML and remote images produce no execution and no network request. Trace: Markdown E2E and network audit.
- R-034 [Vision]: Plugin-dependent inline rendering with source mapping and synchronized scrolling and caret; Mermaid, JSON/YAML and CSV renderers. AC-034: Each renderer passes its own pinned fixtures and error states; inline edits map to valid source transactions; unsupported inline edits are refused with a message. Trace: renderer contract and E2E tests.
- R-035 [Foundation]: Rendering is incremental with viewport virtualization and cached results; full rendering is used where incremental is impossible. AC-035: A single-line edit in a 100,000-line fixture recomputes at most the viewport plus the changed block; the number of laid-out lines stays ≤ 3 viewports regardless of document length; incremental output equals full rendering output (differential test). Trace: differential and resource tests.
- R-036 [Initial]: Editing runs synchronously on the UI thread when it fits the latency budget; parsing, highlighting, search and rendering run on a bounded worker pool (default min(4, logical cores − 1), at least 1), are cancellable, and carry the document revision; a result for an older revision is discarded. Input handling has priority. AC-036: Start a synthetic 500 ms render job and type 100 characters, each cancelling the job; no stale result appears and keystroke-to-display p95 stays within the R-041 ceiling. Trace: concurrency and performance tests.

### Updates, accessibility and diagnostics

- R-037 [Vision]: Optional update checker, off by default, and explicit user-approved updates of core and plugins from GitHub Releases, versioned independently. AC-037: With checks off, a network audit shows no request; accept a compatible update and verify data is kept; an incompatible update is refused. Trace: update E2E.
- R-038a [Foundation]: Each official release has a manifest listing the SHA-256 of every artifact, signed with an Ed25519 key (minisign format). The release public key fingerprint is published in the repository at `docs/trust/release-key.pub` and on the release page, and pinned in the verifier. A key rotation is signed by the old key. Each portable archive contains `release-manifest.toml` and `release-manifest.toml.minisig`, covering the core binary and every bundled plugin, for offline verification (R-025). AC-038a: `minisign -V` and Pleat's verifier accept the authentic manifest and reject a modified manifest and one signed by an unknown key; Pleat hashes every artifact and rejects any whose SHA-256 differs from the verified manifest. Trace: signing tests.
- R-038b [Vision]: Staged updates with integrity and compatibility checks, atomic replacement where the OS allows, and rollback; no background service. AC-038b: Interrupt at download, verification, staging, replacement and first launch; after restart either the verified old or the verified new release runs and user data is unchanged; a tampered binary is refused. Trace: fault tests.
- R-039a [Initial]: All common workflows are keyboard-only: open, select, edit, undo, search, save, close, switch tab and pane, palette. IME and bidi as in R-008. UI strings live in one externalized table. AC-039a: Script each workflow keyboard-only on Windows and Linux; a check fails the build if a UI string is hard-coded outside the table. Trace: accessibility E2E and lint.
- R-039b [Vision]: Localization and progressive screen reader support. AC-039b: Ship one additional locale; document tested screen reader support per platform. Trace: accessibility review.
- R-040 [Initial]: Structured local logs in `logs/`, rotated, kept 7 days or 25 MB in total, whichever comes first (configurable). Crash diagnostics are written locally. Logs and crash reports never contain document text, clipboard content or credentials. On-demand profiling and per-plugin metrics (activation time, call count, fuel, memory) are available from a command. Zero remote telemetry. AC-040: Trigger a failure and find a structured entry and crash report; fill logs past the limits and verify rotation; grep logs and reports for a fixture secret and find none; network audit during all diagnostics tests shows no outbound connection. Trace: diagnostics and privacy E2E.

### Performance and engineering quality

- R-041 [Foundation]: Measure the metrics in the budget table with the protocol below and gate releases on the maximum/minimum column. Targets are goals; ceilings are mandatory. AC-041: A reproducible benchmark run on both reference installations (Bazzite and Windows, §5) produces a report with environment manifest, commits and fixture hashes; every [Initial] ceiling in the table passes on both. Other R-003 environments get the functional checks of AC-003, not numeric gates. No claim of passing is made before such a report exists. Trace: reference benchmark suite.
- R-042 [Foundation]: Regression gate. In CI on every pull request: binary and distribution size, and instruction counts of headless benchmarks (iai-callgrind, Linux), fail at > 5% worse than the `main` baseline. On the reference machine, for every release candidate and every pull request labelled `perf`: wall-clock metrics of the table flag a regression > 5% worse than the last accepted baseline confirmed in two consecutive runs. Idle CPU flags only when it is both > 5% relative and > 0.1 percentage points absolute above baseline. A flagged regression merges only with a written rationale in `docs/perf-exceptions.md` and the owner's approval on the pull request. Ceilings stay mandatory regardless. AC-042: Inject a > 5% regression into a deterministic metric and into a wall-clock metric; both are flagged; an exception without the recorded rationale and approval is blocked. Trace: CI regression gate.
- R-043 [Foundation]: Each dependency is chosen for demonstrated value, license, maturity and footprint, without duplicate function. AC-043: `cargo deny check` (licenses, advisories, bans, sources) passes in CI with an allowlist of Apache-2.0-compatible licenses; `Cargo.lock` is committed and builds use `--locked`; `docs/dependencies.md` records the rationale for each direct dependency; a generated third-party notices file ships in every release archive. Trace: dependency audit.
- R-044 [Foundation]: Risk-based testing: unit, integration, cross-platform E2E, property, fuzz, mutation, plugin conformance and security, and performance tests. AC-044: `docs/evidence.md` maps each [Initial] and [Foundation] AC to its executable check or manual procedure and latest result. The editing kernel, ABI and Markdown/TOML parsing entry points have property or fuzz tests; `cargo mutants` runs on the kernel and plugin host with surviving mutants either killed or recorded as accepted with a reason. Trace: evidence matrix.
- R-045 [Initial]: One Cargo workspace contains core, SDK and official plugins. Workspace crates set `publish = false` (AR-001). Third-party plugins in other repositories depend only on the SDK and ABI crates. AC-045: Build release artifacts from a clean checkout with one documented command; build the external SDK example outside the workspace against the SDK only. Trace: build and SDK E2E.
- R-046 [Initial]: The `syntax-highlight` plugin highlights Rust, Markdown, TOML and JSON incrementally; disabling it leaves unstyled editing. AC-046: Token spans equal pinned fixtures before and after incremental edits; with the plugin disabled, editing works and saved bytes are identical. Trace: token differential tests and plugin E2E.
- R-048 [Foundation]: Feasibility gate. Before shell features beyond a prototype are built, a minimal prototype (pinned GPUI revision with a text view, the kernel, and Wasmi running one sample plugin) is checked functionally: the automated smoke suite (launch, typing, clipboard, resize, bidi caret, the sample plugin, save, clean shutdown) on every R-003 environment, and the full manual checklist (window, text rendering, real OS keyboard input, IME, bidi layout and caret, clipboard, resize, native file dialog, clean shutdown, the sample plugin) on the reference machine (Bazzite and its Windows installation) and the owner's Windows 11 notebook; it is also measured on both reference installations with the R-041 protocol using the prototype profile (prototype instead of curated distribution): startup, idle memory, binary size, idle CPU, keystroke latency and scrolling. AC-048: `docs/feasibility-report.md` records the results and environment manifests. If any ceiling or platform requirement fails, shell feature work stops until the owner records a disposition (optimize, change the budget, or change scope) in the specification. No silent weakening. Trace: feasibility report.

### Performance budget table

| Metric | Target | Maximum / minimum |
|---|---:|---:|
| Cold startup | 100 ms | 300 ms maximum |
| Idle memory | 30 MB | 60 MB maximum |
| Core binary | 10 MB | 20 MB maximum |
| Complete distribution (extracted) | 25 MB | 50 MB maximum |
| Idle CPU | 0% | 0.5% maximum |
| Keystroke-to-display p95 | 8 ms | 16 ms maximum |
| Scrolling | 144 FPS | 60 FPS minimum |
| Open 100 MB file | 200 ms | 1 s maximum |
| Large-file support ([Vision], R-007; not gated before its release) | 10 GB+ | ≤ 256 MB above idle (Linux PSS, Windows private working set) |

### Benchmark protocol

- Reference machine: AMD Ryzen 5 3600 (6 cores / 12 threads), 16 GB RAM, AMD Radeon RX 7600 (Navi 33), NVMe SSD, display 1920×1080 at 144 Hz. Linux: Bazzite 45 (Kinoite), Wayland. Windows: Windows 11 24H2 (build 26100) or later on the same machine (dual boot), build recorded. Each report records the environment manifest: OS build, kernel, GPU driver, compositor, power profile, display mode, commit, Rust toolchain, fixture hashes. Reports record the candidate commit and the baseline commit separately. A change to hardware, OS build, driver, toolchain, protocol or fixture hashes requires re-measuring the accepted baseline under the new conditions; a new candidate commit alone never resets the baseline.
- Profile: the curated distribution with default activation state, one window, an empty restored session. Diagnostic profiles (bare core; Markdown split view open) are reported but not gated.
- Cold startup: the installation's files are evicted from the OS file cache (Linux `vmtouch -e`; Windows RAMMap "Empty Standby List" as administrator, which clears the whole standby list; the method is recorded in the manifest), then time from process creation to the first presented frame that accepts input. 20 runs; gate on p95. Warm startup reported separately.
- Idle memory: 10 s after the ready state, sampled for 30 s. Linux: PSS of the process tree (`/proc/<pid>/smaps_rollup`); Windows: private working set. RSS also reported. Gate on the maximum sample.
- Core binary: stripped release `pleat` / `pleat.exe`. Distribution: total bytes of the extracted curated distribution; compressed archive size reported.
- Idle CPU: after 30 s settling, mean CPU over 60 s as a percentage of one logical core, caret blink at default.
- Keystroke-to-display: from a high-resolution monotonic input-event timestamp (QPC on Windows) to presentation of the frame showing the character (Wayland presentation-time feedback on Bazzite; DXGI frame statistics on Windows), 1,000 keystrokes into a 10,000-line fixture; gate on p95.
- Scrolling: 30 s of continuous programmatic scrolling through a 100,000-line fixture. Minimum: frame-time p95 ≤ 16.7 ms. Target: frame-time p95 ≤ 6.94 ms on the 144 Hz display.
- Open 100 MB file: a deterministic 100,000,000-byte UTF-8 LF fixture with 100-byte lines; from the open command to the first presented, editable viewport; 20 runs with cold file cache; gate on p95. Full-load time reported.
- Fixtures are generated by a versioned, seeded generator in the repository (`fixtures-v1`); large fixtures are not committed.

### Constraints

- C-001: Rust and GPUI locked; no WebView-based primary UI. Source: D-002.
- C-002: WASM sandbox and native trust are distinct security models; native capability declarations are advisory, not process isolation. Source: D-005, D-012.
- C-003: No Rust ABI or GPUI types across plugin boundaries. Source: D-005, D-006.
- C-004: All optional functionality is configuration-driven; disabling a plugin never requires recompilation. Source: D-004, D-007.
- C-005: No mandatory network, centralized marketplace, automatic dependency download or remote telemetry. Source: D-011, D-012, D-014.
- C-006: Apache 2.0 project license; third-party licenses audited and notices shipped (R-043). Source: D-001.
- C-007: The kernel is independent of renderers and usable without the desktop UI. Source: D-004, D-008.
- C-008: Windows and Linux compatibility and performance claims require measured evidence (R-003, R-041); macOS, ARM64 and Windows 10 are not guaranteed. Source: D-003, D-013, D-016.
- C-009: No comparative GUI framework evaluation; feasibility (R-048) and regression measurement (R-042) still required. Source: D-002, D-013.
- C-010: Portability covers every file Pleat itself manages. OS-managed shader and font caches, graphics drivers, system libraries, the OS temporary directory for file dialogs, and files written by trusted native plugins are outside this guarantee and excluded from the write audit. Source: D-004.

## 6. High-level architecture and codebase context

Repository state is in A-001. Boundaries reflect owner decisions, not detailed design:

- Headless editing kernel: authoritative text, document revisions, editing operations, selection, history, encoding and storage abstraction.
- Desktop shell: GPUI windows, input, layout, tabs, split panes and host rendering; consumes kernel contracts and does not own document truth.
- Plugin host: discovery, metadata, trust, capability checks, lifecycle, version and dependency resolution, service and event mediation, diagnostics.
- Runtime adapters: Wasmi sandbox (core modules); trusted native C ABI. The public logical SDK is independent of both and of GPUI.
- Processing boundary: revisioned document snapshots, cancellation and result revision checks; expensive work never blocks input.
- Portable layout: `pleat[.exe]`, `pleat.toml`, `release-manifest.toml`, `release-manifest.toml.minisig`, `plugins/`, `config/plugins/`, `themes/`, `data/` (sessions, recovery, quarantine), `cache/`, `logs/`. Plugin metadata is embedded in each plugin binary (R-015).
- Distribution: core and curated plugins released on GitHub Releases with a signed manifest (R-038a).

Critical invariants: text source is authoritative; edits are revision-aware; plugin results cannot overwrite newer revisions; disabled plugins do not execute; native trust is explicit; incompatible dependencies and API versions fail before activation; recovery never overwrites originals; saves are atomic.

Library candidates (provisional, A-003): Ropey (MIT), memmap2, unicode-segmentation, encoding_rs (note: it does not encode UTF-16, so UTF-16 output needs a small own encoder; notice for its BSD-3-Clause part), chardetng, regex (linear time), pulldown-cmark, Tree-sitter, serde/toml, notify, tracing, object (metadata sections), minisign-verify, Criterion and iai-callgrind. Verified licenses: GPUI 0.2.2 Apache-2.0; Wasmi 1.1.0 MIT OR Apache-2.0; Ropey 1.6.1 MIT. Others are checked by AC-043. A memory map alone is not an editable large-file engine; native trust is not sandboxing; virtualized rendering alone does not bound parsing cost.

## 7. High-level implementation sequence

Outcome-level sequence only; detailed planning belongs to dk-plan after approval.

1. Feasibility prototype and report (R-048); reproducible portable build; benchmark harness and fixtures (R-041, R-042); ABI v1 document and review (R-021).
2. Headless kernel, storage, encodings, Unicode, recovery and atomic save (R-005–R-011, R-047).
3. Plugin host, runtimes, trust, lifecycle, SDK and samples (R-012–R-025).
4. Shell features and curated plugins; configuration, themes, commands, search, Markdown, highlighting (R-026–R-033, R-035, R-036, R-046).
5. Release readiness: platform matrix, signing, accessibility, diagnostics, performance gates (R-001–R-004, R-038a, R-039a, R-040–R-045).
6. [Vision] capabilities incrementally without weakening contracts or budgets.

## 8. Evidence-based definition of done

The first release is ready when every [Initial] and [Foundation] AC passes with documented fixture versions, environment, exact commit and reproducible commands, recorded in `docs/evidence.md`. [Vision] ACs are out of scope and must not be represented as shipped.

- Portable artifacts and platform matrix: AC-001–004, AC-045.
- Editing, encoding, persistence, recovery, instances: AC-005, AC-006, AC-008, AC-009, AC-010a, AC-011, AC-047.
- Plugins: AC-012–023, AC-024a, AC-025.
- Configuration, workspace, commands, themes, search: AC-026–031, AC-032a.
- Rendering and processing: AC-033, AC-035, AC-036, AC-046.
- Signing, accessibility, diagnostics: AC-038a, AC-039a, AC-040.
- Performance, quality and feasibility: AC-041–044, AC-048.

No known release-blocking correctness, data-loss, security or required-platform defect remains; any exception requires an explicit owner disposition. All implementation checks: NOT RUN.

## Terminology

Proposed glossary for a future `CONTEXT.md`: **kernel** (headless authoritative editing engine); **shell** (GPUI desktop UI); **host** (plugin mediation and lifecycle); **plugin** (independent binary exposing capabilities); **distribution** (core plus curated plugins and defaults); **renderer** (presentation of authoritative text); **capability** (declared and granted host operation); **trusted native plugin** (in-process code without sandbox guarantees); **safe mode** (startup without optional plugins); **quarantine** (automatic disabling after repeated failures); **reference machine** (the benchmark host in §5).

## Research evidence and references

- Owner discussion through 2026-12-15: source of D-001–D-015.
- dk-spec skill and review checklist: https://github.com/daniel-kindl/dkstack/blob/main/skills/dk-spec/SKILL.md.
- GPUI platforms: https://github.com/zed-industries/zed/blob/main/crates/gpui_platform/src/gpui_platform.rs (Windows and Linux backends); Zed requirements https://zed.dev/docs/installation (Windows 10 1903+, DirectX 11; Linux Vulkan 1.3) and https://zed.dev/docs/linux (X11, Wayland). Leads, not proof of Pleat compatibility; R-048 provides the proof.
- Wasmi limits: https://docs.rs/wasmi/latest/wasmi/struct.Config.html#method.consume_fuel and https://docs.rs/wasmi/latest/wasmi/struct.StoreLimitsBuilder.html. Fuel does not bound host-side work; the host bounds its own work per call.
- Licenses: https://docs.rs/crate/gpui/0.2.2/source/Cargo.toml, https://docs.rs/crate/wasmi/1.1.0/source/Cargo.toml, https://docs.rs/crate/ropey/1.6.1.
- PE image section names are limited to 8 bytes, hence `.pleatmd` (R-015).
- Reference machine hardware read from the owner host on 2026-12-15 (`lscpu`, `lspci`, `xrandr`, `efibootmgr`).

## Revision history

| Version | Status | Author/date | Changed IDs/reason | Snapshot | Independent review | Owner approval |
|---|---|---|---|---|---|---|
| 0.1.0 | DRAFT | ChatGPT / 2026-12-15 | D-001–015, R/AC-001–045, C-001–009; initial consolidation | `docs/spec.md` @ eb4d880 | GPT-6.3 Astra: REQUEST CHANGES; Gemini 4 Neon: REQUEST CHANGES | none |
| 0.2.0 | DRAFT | Claude Opus 5.5 (editor) / 2026-12-15 | Resolved Q-001–005, B-001–004, A-001–005; split R-010, R-024, R-032, R-038, R-039; added R-046–048, C-010, AR-001–002, benchmark protocol; testable ACs throughout | `docs/spec.md` @ 9faa599 | Astra: REQUEST CHANGES; Neon: REQUEST CHANGES | none |
| 0.3.0 | DRAFT | Claude Opus 5.5 (editor) / 2026-12-15 | R-001, 003, 008–010a, 015, 020, 024a, 025, 027, 030, 032a, 033, 038a, 041, 042, 047, 048 and benchmark protocol: second-round findings | `docs/spec.md` @ 378d06d | Astra: REQUEST CHANGES; Neon: READY | none |
| 0.3.1 | SUPERSEDED | Claude Opus 5.5 (editor) / 2026-12-15 | R-047 peer verification and AC, R-024a restart, R-032a separators, header | `docs/spec.md` @ 8fee449 (requirement text; later commits change only status metadata) | Astra: READY; Neon: READY; Claude: READY | Owner, 2026-12-15 |
| 0.3.2 | APPROVED (current) | Claude Opus 5.5 (editor) / 2026-12-15 | AC-003: Windows 11 smoke on the owner's notebook instead of CI | `docs/spec.md` @ 77bc432 (requirement text) | Astra: READY; Neon: READY; Claude: READY | Owner, 2026-12-15 |
| 0.3.3 | REVIEWED - AWAITING OWNER APPROVAL | Claude Opus 5.5 (editor) / 2026-12-15 | D-016; R-003, AC-003, R-048, C-008, AC-008, AC-039a, out of scope, benchmark protocol: Windows 10 best-effort, no VMs | `docs/spec.md` @ f8fa092 (requirement text) | Astra: READY; Neon: READY; Claude: READY | none |

Next authorized action: owner approval of 0.3.3 (requirement text @ f8fa092). Implementation needs the owner's instruction per increment. Approval does not authorize implementation.

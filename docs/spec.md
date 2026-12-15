# Pleat — product and system specification

- Related area/domain: Portable desktop text editing and extensibility
- Complexity: Very High (native desktop UI, large-file editing, third-party binary execution and cross-platform distribution)
- Specification version: 0.1.0
- Status: DRAFT
- Author: ChatGPT, on behalf of Daniel Kindl
- Revision date: 2026-12-15
- Approval reference: none
- Independent review: NOT RUN
- Approved snapshot: none
- Supersedes: none
- Revision reason: Consolidate product and architecture decisions from owner discussion.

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

### Initial release

Foundation-first: polished editing kernel; GPUI desktop shell; portable distribution; WASM and trusted native plugin support; SDK; essential tabs, split views, file explorer, workspace management, search, syntax highlighting and Markdown rendering; configuration, themes and shortcuts; performance and reliability checks. Exact release acceptance is governed by requirements tagged [Initial]. Requirements tagged [Vision] define the wider product, not mandatory first-release functionality. [Foundation] denotes a contract or constraint that must be established initially even when related features are deferred.

### Longer-term scope

Additional renderers (Mermaid, JSON/YAML, CSV), richer inline editing, exceptionally large-file storage, persistent undo history, optional indexing, decentralized plugin discovery, updater enhancements, progressive screen reader integration and optional Git, terminal and LSP integration. Other formats can be added independently. These are capabilities, not a commitment to a release date.

### Out of scope

A full IDE, mandatory cloud services or accounts, centralized marketplace, automatic dependency downloads, mandatory background updater, remote telemetry, browser-engine-based primary UI, mandatory machine-wide installation, or guaranteed macOS support. No implementation or repository mutation is authorized by this draft.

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

### Assumptions

- A-001: The project is greenfield; no Pleat repository, code or glossary was inspected. Verify before implementation planning.
- A-002: Initial-versus-vision tags below are a proposed interpretation of D-015, not separately approved release commitments. Review with owner.
- A-003: Proposed technical library choices are candidates except explicitly locked Rust, GPUI and initial Wasmi. Validate compatibility and licensing before adoption.
- A-004: Proposed acceptance fixtures and measurement definitions below are draft operationalizations, not owner-approved benchmark protocols.
- A-005: Portable means application-managed state beside the executable; operating-system-managed caches, graphics drivers and system libraries are outside Pleat's control.

### Open questions

- Q-001: Exact reference machine, OS builds, measurement protocol, units and plugin fixture versions for performance gates.
- Q-002: Exact supported Linux distributions, minimum OS/GPU/driver versions and GPUI compatibility, including Windows 10.
- Q-003: Exact WASM import/export schema, native ABI layout, signing trust anchors, capability vocabulary and compatibility/deprecation window.
- Q-004: Initial release boundary for advanced renderer modes, updater, large-file editing, plugin discovery and accessibility; confirm proposed tags.
- Q-005: Multi-instance behavior, file conflict policy and recovery durability interval defaults.

### Blockers

- B-001: No independent specification reviewer available in this session; review NOT RUN.
- B-002: Performance and GPUI feasibility unvalidated; no benchmark or platform compatibility evidence.
- B-003: Pleat name has previously identified software branding/trademark conflicts and a taken crate name; formal clearance remains outstanding. Owner elected to use the name despite preliminary conflicts. No legal clearance is claimed.
- B-004: Open questions prevent final approval readiness. No implementation is authorized.

## 5. Requirements and constraints

Each AC is the acceptance criterion for the same-numbered R. Trace convention: R-NNN -> AC-NNN -> named evidence method. All listed tests are future evidence, not completed checks.

### Product, portability and platform

- R-001 [Initial]: Distribute one core executable and separate single-binary plugins in a portable directory. Application-managed configuration, data, caches, recovery and logs stay beside the executable. AC-001: Extract on clean supported systems, launch offline, edit/save, move directory while stopped and relaunch with settings intact; inspect filesystem writes and dependencies. Trace: portability E2E and write audit.
- R-002 [Initial]: Ship curated defaults while allowing optional plugins to be removed or disabled without recompilation. AC-002: Disable/remove Markdown and restart; plain editing remains functional and Markdown commands disappear; restore plugin and verify function returns. Trace: distribution E2E.
- R-003 [Initial]: Windows and Linux are first-class; macOS best-effort. AC-003: Release artifacts and automated smoke/E2E results exist for approved Windows and Linux x64 matrix, including X11 and Wayland. ARM64 and macOS results reported separately, not implied supported. Trace: CI matrix; Q-002 prerequisite.
- R-004 [Initial]: Dark-first, minimal, adaptive desktop UI exposes only relevant controls, with light/custom themes. AC-004: Verify default theme, switch theme live, disable a plugin and verify its controls disappear; keyboard-only editing remains possible. Trace: UI E2E and visual review.

### Editing and persistence

- R-005 [Initial]: Headless editing engine supports insert/delete/replace, selections, navigation, clipboard, undo/redo and file open/save independent of GPUI. AC-005: Headless tests reproduce edits, cursor positions, undo/redo and file round trips with no desktop context. Trace: unit/property tests.
- R-006 [Foundation]: Text storage uses rope-based editing by default behind a unified buffer interface; large-file backing may use mapped or chunked storage. AC-006: Randomized edits agree with a simple reference model; storage backend can be substituted without changing public edit semantics. Trace: property and contract tests.
- R-007 [Vision]: Exceptionally large files support bounded-memory navigation and applicable editing without full-file allocation. AC-007: Open a generated 10 GB+ fixture, navigate to distant offsets and perform supported edits; measure resident memory and verify saved bytes. Explicitly document any unsupported operations rather than silently truncating. Trace: large-file E2E and benchmark; Q-001 prerequisite.
- R-008 [Initial]: UTF-8 internally, Unicode grapheme-aware operations, IME and bidirectional text; preserve original supported encodings and line endings unless conversion requested. AC-008: Round-trip UTF-8, BOM and supported legacy fixtures; verify combining characters, emoji, RTL text and IME. Unrepresentable saves must not silently corrupt text. Trace: encoding/Unicode tests and platform E2E.
- R-009 [Initial]: Explicit save by default, optional autosave, crash recovery snapshots and bounded recovery storage. AC-009: Kill process with unsaved edits after a recovery checkpoint; relaunch and recover text while original remains unchanged when autosave disabled. Failed writes preserve recoverable content and report errors. Trace: fault-injection E2E.
- R-010 [Initial/Vision]: Session undo/redo by default; optional persistent history with configured memory/storage limits [Vision]. AC-010: Verify history reversibility and limit handling; session-only history does not survive close, while persistent mode restores history when implemented. Trace: property and persistence tests.
- R-011 [Foundation]: File changes, write failures and malformed content cannot silently destroy unsaved work. AC-011: Simulate external modification, read-only path, disk-full and invalid encoding; surface actionable errors and retain edits. Exact conflict UX subject to Q-005. Trace: failure E2E.

### Plugin execution and contracts

- R-012 [Initial]: Load one WASM module or native dynamic library per plugin; shared logical API with backend-specific binary interfaces. AC-012: Equivalent sample plugins in both formats register and execute a command through the same host contract; incompatible binaries fail with diagnostics. Trace: SDK conformance tests.
- R-013 [Initial]: Wasmi is the initial WASM runtime behind a replaceable internal boundary, initialized lazily. AC-013: Plain-core launch does not instantiate WASM execution until needed; runtime-specific types do not appear in public logical API. Trace: instrumentation and API boundary review.
- R-014 [Initial]: Plugins declare capabilities; configuration grants or denies them. WASM host calls enforce grants and resource limits. Native code requires explicit trust and is not sandboxed. AC-014: Deny undeclared file/network/host operations in a malicious test WASM module; exhaust memory/fuel and observe contained failure. Untrusted native plugin is not loaded. Trace: security and fault tests.
- R-015 [Initial]: Enabled/disabled and eager/lazy lifecycle is configuration-driven; metadata discovery does not execute plugin code. AC-015: Instrument a sample plugin: disabled never initializes, eager initializes at startup, lazy initializes on declared trigger; inspect metadata without invoking plugin entry point. Trace: lifecycle tests.
- R-016 [Foundation]: Public extension points cover renderers, commands, shortcuts, syntax highlighting, text transforms, UI surfaces, themes, file handling, events, services and background jobs. AC-016: SDK conformance fixtures register and exercise each supported extension point; unsupported initial capabilities are explicitly identified in API documentation. Trace: contract tests.
- R-017 [Initial]: Shared host UI components and optional custom rendering surfaces inherit theme without exposing GPUI internals as public binary ABI. AC-017: Sample plugin renders a host panel and custom surface; theme changes propagate and API contains no GPUI types. Trace: UI and API conformance.
- R-018 [Initial]: Core mediates inter-plugin events and discoverable versioned services. AC-018: Two plugins communicate via registered service/event; unavailable or unauthorized services produce controlled errors; no direct plugin binary dependency required. Trace: integration/security tests.
- R-019 [Initial]: Resolve required and optional dependencies with version constraints, cycle detection and no automatic downloads. AC-019: Missing required dependency blocks affected plugin; missing optional dependency allows reduced operation; cycle/incompatible versions yield diagnostics; unrelated plugins remain usable. Trace: dependency graph fixtures.
- R-020 [Initial]: Plugin API has independent semantic versioning, pre-activation compatibility checks and documented deprecation policy. AC-020: Compatible sample versions load; incompatible API versions fail before execution; compatibility matrix is published. Trace: ABI/API compatibility suite; Q-003 prerequisite.
- R-021 [Foundation]: Versioned binary contracts serve frequent operations; structured messages serve infrequent operations. Ownership, lengths, encoding and error conventions are explicit; batch operations where justified. AC-021: Cross-language fixtures exchange valid/malformed payloads, exercise allocation/release and reject incompatible layouts without unsafe host reads. Trace: ABI conformance and fuzzing.
- R-022 [Initial]: Plugin failures are isolated where possible, recorded locally, and recoverable through safe mode and quarantine. Native crashes may terminate the process. AC-022: Trap a WASM plugin while editing; editor remains usable. Simulate repeated plugin failures and verify quarantine and manual safe-mode startup. Trace: fault injection.
- R-023 [Initial]: Rust SDK, language-independent ABI documentation, templates and sample plugins are distributed/documented. AC-023: Build a Rust plugin and one non-Rust example from published documentation and load both without modifying core. Trace: clean-environment SDK E2E.
- R-024 [Initial/Vision]: Manual installation from local binary [Initial]; optional decentralized GitHub-based discovery [Vision], without mandatory network access. AC-024: Install offline via copy/config; when discovery is available, retrieve manifest only on user-approved network activity and validate compatibility. Trace: offline and discovery E2E.
- R-025 [Initial]: Verify plugin integrity against trusted metadata, support optional signatures and configurable trust policies. AC-025: Modified binary fails expected-digest verification, unknown signature follows policy, native plugin requires explicit trust; checksum alone is not represented as publisher authentication. Trace: security fixtures.

### Configuration, workspace and commands

- R-026 [Initial]: Central TOML manages activation, permissions and lifecycle; separate plugin TOML manages plugin-specific settings. AC-026: Edit each configuration layer, validate settings and observe intended changes; invalid reload retains previous valid state with diagnostics. Trace: configuration tests.
- R-027 [Initial]: Safe configuration/theme/shortcut changes hot reload; unsafe binary changes require restart. AC-027: Modify theme and shortcut during editing; apply without losing text. Attempt native replacement while loaded; provide restart path without unsafe unloading. Trace: reload E2E.
- R-028 [Initial]: Tabs, split views, file explorer and workspace management provided as optional plugins where appropriate; support files, directories and persistent multi-directory workspaces. AC-028: Open files from two directories, split views and restore workspace; disable workspace plugin and retain standalone editing. Trace: workspace E2E.
- R-029 [Initial]: Configurable session restoration enabled in curated defaults; restore tabs/windows/layout/cursor/scroll with lazy document loading. AC-029: Restart with saved session and verify state; unopened restored tabs do not eagerly load all documents. Trace: session E2E and memory instrumentation.
- R-030 [Initial]: Unified core/plugin commands, configurable contextual shortcuts, command palette and conflict detection. AC-030: Register plugin command, invoke by palette and shortcut, detect ambiguous bindings and apply documented precedence or report conflict. Trace: command tests.
- R-031 [Initial]: Shared design tokens and TOML themes, plugin-specific styling, live switching. AC-031: Change theme tokens and verify core and plugin surfaces update without restart. Trace: visual and configuration tests.
- R-032 [Initial/Vision]: Plugin-based on-demand plain/regex search [Initial], optional background indexing [Vision]. AC-032: Search fixture workspace with correct matches, cancel large search, verify no indexer starts by default; optional index handles changes when enabled. Trace: search integration and resource tests.

### Document rendering and processing

- R-033 [Initial]: Plain text remains authoritative across source and rendered views. Markdown supports source, preview and split views. AC-033: Edit source, observe updated preview, save and compare source bytes; switch modes without losing edits. Trace: Markdown E2E.
- R-034 [Vision]: Plugin-dependent inline rendering, source mapping and synchronized scrolling/cursor mapping; additional Mermaid, JSON/YAML and CSV renderers. AC-034: Verify supported renderer fixtures and error states; inline edits map to valid source transactions, unsupported edits are rejected clearly. Trace: renderer contract and E2E tests.
- R-035 [Foundation]: Incremental rendering by default, viewport virtualization, cached results and full rendering when needed. AC-035: Edit a small region of a large fixture; instrument recomputation and compare displayed result against full rendering. Offscreen presentation does not scale unboundedly with document length. Trace: differential and resource tests.
- R-036 [Initial]: Editing/lightweight operations synchronous where appropriate; expensive parsing/indexing/rendering asynchronously with cancellation, bounded workers and user interaction priority. AC-036: Start slow rendering, type additional edits and cancel; stale results never overwrite newer state and input latency is measured. Trace: concurrency and performance tests.

### Updates, accessibility and diagnostics

- R-037 [Vision]: Optional update checker, explicit user-approved core/plugin updates from GitHub Releases; independent versioning. AC-037: Disable checks and observe no updater requests; accept a compatible update explicitly and preserve data; reject incompatible update. Trace: update E2E.
- R-038 [Foundation/Vision]: Official releases signed [Foundation]; staged updates with integrity/compatibility verification, atomic replacement where supported and rollback [Vision]; no mandatory background service. AC-038: Verify release signatures from documented trust anchor; inject interrupted download, tampered binary and failed activation, preserving previous usable release and user data. Trace: signing and fault tests; Q-003 prerequisite.
- R-039 [Initial/Vision]: Keyboard navigation, IME and bidi correctness [Initial]; localization-ready interfaces and progressive screen reader support [Vision]. AC-039: Complete common edit workflow keyboard-only; test multilingual IME and RTL; verify externalizable UI strings and document actual screen reader support per platform. Trace: accessibility E2E and review.
- R-040 [Initial]: Structured local logs, crash diagnostics, configurable retention and on-demand profiling/per-plugin metrics; zero remote telemetry. AC-040: Trigger failure and inspect diagnostics, retention and profiling controls; network audit detects no telemetry and disabled optional network services remain inactive. Trace: diagnostics/privacy E2E.

### Performance and engineering quality

- R-041 [Foundation]: Measure cold startup, memory, binary/distribution size, idle CPU, input latency, scrolling and file-open time against approved reference budgets. AC-041: Publish reproducible measurements and gate against validated ceilings in table below; no claim of passing before protocol and measurements exist. Trace: reference benchmark suite; Q-001 prerequisite.
- R-042 [Foundation]: CI detects relative performance regressions; regressions exceeding 5% require explicit justification. AC-042: Controlled baseline comparison flags an injected >5% regression; exception requires recorded rationale and owner authorization (proposed approval mechanism). Trace: CI regression gate.
- R-043 [Foundation]: Select dependencies for demonstrated value, licensing, maturity and resource footprint; avoid duplicate functionality. AC-043: Dependency inventory and rationale reviewed; lockfile reproducible and license compatibility checked. Trace: dependency audit.
- R-044 [Foundation]: Risk-based testing includes unit, integration, cross-platform E2E, property, fuzz, selective mutation, plugin conformance/security and performance tests. AC-044: Evidence links each applicable AC to executable checks or explicit manual verification; high-risk editing/ABI/parser paths have property/fuzz coverage and mutation results where justified. Trace: coverage/evidence matrix.
- R-045 [Initial]: Cargo workspace contains core, SDK and official plugins; independently versioned third-party repositories remain possible. AC-045: Build release artifacts from clean checkout and build an external SDK example outside workspace; no source dependency on private core internals. Trace: build and SDK E2E.

### Performance budget table (owner-discussed, feasibility unvalidated)

| Metric | Target | Maximum / minimum |
|---|---:|---:|
| Cold startup | 100 ms | 300 ms maximum |
| Idle RAM | 30 MB | 60 MB maximum |
| Core binary | 10 MB | 20 MB maximum |
| Complete distribution | 25 MB | 50 MB maximum |
| Idle CPU | 0% | 0.5% maximum |
| Keystroke-to-display p95 | 8 ms | 16 ms maximum |
| Scrolling | 144 FPS | 60 FPS minimum |
| Open 100 MB file | 200 ms | 1 s maximum |
| Large-file support | 10 GB+ | No separate maximum agreed |

Measure curated default distribution with enabled plugins and documented activation state. Propose separate bare-core and loaded-renderer scenarios for diagnosis; define cold/warm caches, RSS/working set, compressed versus extracted distribution, CPU normalization, display refresh, repetitions and noise controls before enforcing gates. No comparative GUI framework evaluation required. Validate feasibility and seek owner approval for any changed targets rather than silently weakening them.

### Constraints

- C-001: Rust and GPUI locked; no WebView-based primary UI. Source: D-002.
- C-002: WASM sandbox and native trust are distinct security models; native ABI capability declarations are advisory, not process isolation. Source: D-005, D-012.
- C-003: No direct Rust ABI or GPUI internal types across native plugin boundaries. Source: D-005, D-006.
- C-004: All optional functionality configuration-driven; no required recompilation to disable plugins. Source: D-004, D-007.
- C-005: No mandatory network, centralized marketplace, automatic dependency downloading or remote telemetry. Source: D-011, D-012, D-014.
- C-006: Apache 2.0 project license; audit third-party licenses and notices before redistribution. Source: D-001.
- C-007: Core remains independent of particular renderers and reusable without desktop UI. Source: D-004, D-008.
- C-008: Official Windows/Linux compatibility and performance claims require measured evidence; macOS/ARM64 not guaranteed. Source: D-003, D-013.
- C-009: No comparative GPUI evaluation; feasibility checks and regression measurements still required. Source: D-002, D-013.

## 6. High-level architecture and codebase context

Greenfield assumption A-001. Boundaries reflect owner decisions rather than detailed implementation design:

- Headless editing kernel: authoritative text, document revisions, editing operations, selection, history and storage abstraction.
- Desktop shell: GPUI window/input/layout and host rendering; consumes editing contracts rather than owning document truth.
- Plugin host: discovery, metadata, capability checks, lifecycle, version/dependency resolution, service/event mediation and diagnostics.
- Runtime adapters: initial Wasmi sandbox; explicitly trusted native C ABI. Public logical SDK remains independent of both runtime internals and GPUI.
- Processing boundary: immutable or versioned document observations, cancellation and result revision checks; expensive work must not block interaction.
- Portable application state: configuration, sessions, recovery, logs and plugin binaries under installation directory. Proposed layout: `pleat[.exe]`, `pleat.toml`, `plugins/`, `config/plugins/`, `themes/`, `data/`, `cache/`, `logs/`. Metadata representation remains open; single plugin binary does not require executing metadata discovery.
- Distribution boundary: curated plugins and defaults delivered separately from core, GitHub Releases; optional updates and discovery.

Critical invariants: text source is authoritative; edits are revision-aware; plugin results cannot overwrite newer revisions; disabled plugins do not execute; native trust is explicit; incompatible dependencies/API versions fail before activation; recovery does not overwrite originals unless configured save policy permits it.

Preferred library candidates (not exact version commitments): Ropey, memmap2, unicode-segmentation, GPUI text system, Tree-sitter, encoding_rs, chardetng, regex, pulldown-cmark, Serde/TOML, notify, tracing and Criterion. Justified replacements allowed except owner-locked technologies; select compatible stable versions during planning. A memory map alone is not an editable large-file engine; native trust is not sandboxing; virtualized rendering alone does not guarantee bounded parsing cost. These risks require evidence, not architectural promises.

## 7. High-level implementation sequence

Outcome-level sequence only; detailed planning belongs to dk-plan after approval.

1. Establish supported platform and performance feasibility, public boundaries and reproducible portable build.
2. Establish reliable headless editing, GPUI interaction, storage, Unicode and recovery behavior.
3. Establish plugin runtime contracts, security, lifecycle, SDK and independent extension examples.
4. Deliver curated initial editing/workspace/search/Markdown functionality and configuration/theme experience.
5. Demonstrate release reliability, platform acceptance, accessibility baseline and performance gates.
6. Expand vision-tagged capabilities incrementally without weakening established contracts or budgets.

## 8. Evidence-based definition of done

Initial release readiness requires passing applicable Initial and Foundation ACs with documented fixture versions, environment, exact revision and reproducible commands. Mixed Initial/Vision requirements are evaluated only for their initial portions. Deferred vision features must not be represented as shipped. Required evidence includes:

- Portable artifacts and platform matrix: AC-001–004, AC-045.
- Correct editing, encoding, persistence and recovery: AC-005–011 as applicable.
- SDK conformance, capability enforcement, dependency resolution, isolation and failure recovery: AC-012–025 as applicable.
- Configuration, workspace, commands, themes and search: AC-026–032.
- Rendering correctness and interactive performance: AC-033–036 as applicable.
- Signed artifacts, accessibility baseline and local diagnostics: AC-038–040 as applicable.
- Benchmark reports, CI gates, dependency and risk-based test evidence: AC-041–044.

No known release-blocking correctness, data-loss, security or required-platform defects; any exception requires explicit owner disposition. Each requirement maps to its same-numbered acceptance criterion and named evidence method. All implementation checks: NOT RUN. Specification independent review: NOT RUN. Owner approval: NOT RUN. Readiness is not asserted.

## Terminology changes

Proposed glossary for future CONTEXT.md: **kernel** (headless authoritative editing engine); **host** (plugin mediation and lifecycle); **plugin** (independent binary exposing capabilities); **distribution** (core plus curated binaries/defaults); **renderer** (presentation of authoritative text); **capability** (declared and granted host operation); **trusted native plugin** (in-process executable code without sandbox guarantees); **safe mode** (startup without optional plugins). No glossary file was modified.

## Research evidence and references

- Owner discussion through 2026-12-15: primary source for D-001–D-015 and scope; no external evidence of approval of this exact revision.
- dk-spec skill, retrieved 2026-12-15: https://github.com/daniel-kindl/dkstack/blob/main/skills/dk-spec/SKILL.md (blob 6b5241e03f31274ca4452a901ee323dc81ea261b). Template and review checklist retrieved from `skills/dk-spec/references/spec-template.md` and `review-spec.md` on the default branch. These establish draft structure, traceability and approval rules.
- Technical reference leads (not independently revalidated during drafting): https://www.gpui.rs/ ; https://github.com/zed-industries/zed ; https://github.com/wasmi-labs/wasmi ; https://docs.rs/ropey/ ; https://doc.rust-lang.org/nomicon/ffi.html ; https://www.apache.org/licenses/LICENSE-2.0 . Verify versions, platform support, license and interface constraints before approval/planning. These links do not establish benchmark feasibility.
- Prior name screening in owner discussion identified an occupied `pleat` crate and possible trademarks; current legal/registry status not independently rechecked in this drafting pass.

## Revision history

| Version | Status | Author/date | Changed IDs/reason | Snapshot | Independent review | Owner approval |
|---|---|---|---|---|---|---|
| 0.1.0 | DRAFT | ChatGPT / 2026-12-15 | D-001–015, R/AC-001–045, C-001–009; initial consolidation | pleat-spec.md, unapproved | NOT RUN | none |

Next authorized action: resolve open questions and validate supporting evidence, then obtain independent review of the exact draft; revise as needed and request explicit owner approval of a preserved revision. Approval does not authorize implementation.

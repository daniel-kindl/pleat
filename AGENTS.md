# AGENTS.md

Pleat: portable desktop text editor. Rust, GPUI, WASM and native plugins.

## Specification

- [docs/spec.md](docs/spec.md) is APPROVED at version 0.3.6 (requirement text
  @ 85206a5). Implementation follows that exact text. A change to it needs a new
  review and owner approval.
- Approval does not authorize implementation. Feature work starts only on the
  owner's instruction, planned first with dk-plan. The first increment is the
  feasibility prototype (R-048); shell features wait for its report.
- Terms: [CONTEXT.md](CONTEXT.md). Evidence per acceptance criterion:
  [docs/evidence.md](docs/evidence.md). Dependency rationale:
  [docs/dependencies.md](docs/dependencies.md).
- The implementation plan is [docs/plan.md](docs/plan.md).

## Commands

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it.

- Format: `cargo fmt --all --check`
- Lint: `cargo clippy --workspace --all-targets --locked -- -D warnings`
- Lint the Windows-only code from Linux (needs
  `rustup target add x86_64-pc-windows-msvc`): the same command with
  `--target x86_64-pc-windows-msvc`
- Test: `cargo test --workspace --locked`. The tests of `pleat-plugins`
  compile plugins, so they need a C compiler (gcc, clang or MSVC), clang for
  the WASM modules in C, and the Rust target `wasm32-unknown-unknown`, which
  `rust-toolchain.toml` names. The linker for WASM comes with the toolchain.
- Release build (R-045): `cargo build --workspace --release --locked`
- Linkage check, also of the needed libraries: `scripts/check-linkage.sh target/release/pleat`
- Portable archive (R-001, AC-045): `scripts/package.sh <folder>`, then
  `scripts/smoke-archive.sh <archive>` on a display, as for the smoke suite.
- Size gate: `scripts/size-gate.sh target/release/pleat [baseline-binary]`, and
  the same with the archive of `scripts/package.sh` on Linux
- Instruction gate (R-042, Linux, needs Valgrind and `iai-callgrind-runner`
  of the `Cargo.lock` version): `scripts/instruction-gate.sh <head-dir>
  [base-dir]`. Benchmarks alone:
  `cargo bench -p pleat-kernel-bench --bench kernel`
- Dependencies: `cargo deny --locked check`
- Plugin API and SDK crates (AC-013, AC-017: no other dependencies, so no
  Wasmi and no GPUI): `scripts/check-api-deps.sh`
- Plugin guide (AC-023, needs podman): `scripts/check-guide.sh <folder>`
  follows [docs/plugin-guide.md](docs/plugin-guide.md) in a clean container by
  running its `sh` blocks, so a changed command there is a changed test. It uses
  the last commit. Keep the compiler options there the same as in
  `crates/pleat-plugins/samples/compile.rs`.
- Plugin crates outside the workspace (`examples/rust-plugin`,
  `templates/rust-plugin` and the test plugins of the SDK): `scripts/check-sdk.sh` checks their format and lints,
  which the workspace commands leave out.
- Scripts: `shellcheck scripts/*.sh` and `scripts/test-gates.sh`
- Plugin ABI (header as strict C11 for native and wasm32, golden payloads):
  `scripts/check-abi.sh`. Needs gcc or clang, and clang for wasm32. The ABI
  contract is [docs/abi/v1.md](docs/abi/v1.md); a change to a layout there
  needs the header, the golden payloads and the checker changed with it.
- Fuzzing of the plugin ABI under AddressSanitizer (AC-021): `scripts/fuzz.sh
  <target> <seconds>`, for example `host_native:request 60`. Needs Linux,
  clang, `cargo-fuzz` and `RUSTUP_TOOLCHAIN` set to the nightly toolchain that
  `.github/workflows/fuzz.yml` names. That workflow runs each target for one
  hour; start it by hand after a change to the ABI or to how the host reads it.
  `scripts/fuzz.sh balance` needs only clang: it checks that what the host
  allocates for a plugin is released.
  `fuzz/` is not in the workspace; `scripts/check-sdk.sh` has its format and
  lints.
- Linux build dependencies: GPUI needs the headers of the R-003 system
  libraries (Vulkan, Wayland, xkbcommon, xcb, fontconfig, freetype). CI
  installs them on ubuntu-22.04; on an image-based host, build in an Ubuntu
  22.04 container with those `-dev` packages.
- Headless display check: `scripts/display-check.sh xvfb|weston [command...]`
  checks that Xvfb or Weston and Mesa lavapipe present Vulkan frames; it loads
  only the lavapipe driver. Weston runs with its x11 backend on Xvfb, because
  headless Weston offers no `wl_seat` and GPUI does not start without one.
  Ubuntu 22.04 has no Wayland cube, so its Weston run sets
  `PLEAT_DISPLAY_SURFACE_ONLY=1` and checks only for a presentable Wayland
  surface. With a command, it runs the command on that display.
- Smoke suite (AC-003, R-048): `scripts/smoke.sh <pleat binary>` on the
  current display; headless: `scripts/display-check.sh xvfb|weston
  scripts/smoke.sh target/release/pleat`. It drives the scripts in
  `tests/smoke/` through the binary's in-process driver
  (`PLEAT_SMOKE_SCRIPT`, steps in `crates/pleat/src/smoke/script.rs`) and
  checks the saved bytes. It needs the compiled sample plugins next to the
  binary: `cargo run --locked -p pleat-plugins --example sample-wasm --
  target/release/uppercase.wasm`, the same for `lines.wasm`, whose panel F4
  opens, the same with `--example sample-c`
  for `c.wasm`, `uppercase.so` and `fault.so` (`.dll` on Windows), and
  `scripts/build-example.sh target/release/sdk.wasm`, and the same for
  `pictures.wasm`. The suite installs them
  itself, in new folders. To run one yourself, follow "Run it" in
  [docs/plugin-guide.md](docs/plugin-guide.md); for F4, install `lines.wasm` as
  `example.lines` with the mode `eager` and the grants `document.read` and `ui.render`. After three failures in ten
  minutes, Pleat disables the plugin: press Enable in the banner. The
  suite replaces the system clipboard; on a desktop
  session, do not use the keyboard or mouse while it runs. The clipboard
  cases need real input on Wayland: on headless Weston, `xdotool` clicks
  Weston's window on Xvfb once (`wait-for-click`). Pasting from another
  application runs on X11 (with `xclip`), Windows, and desktop Wayland
  sessions where `wl-copy` can set the clipboard (KWin); on headless Weston
  the suite prints `not checked`. CI runs it in `.github/workflows/ci.yml` on Ubuntu
  22.04 and 24.04 (Xvfb and Weston), Fedora 45 and Bazzite 45 containers
  (Weston), all with the binary built on ubuntu-22.04, and on the Windows
  runner. Locally, in a container:
  `podman run --rm --security-opt label=disable -v "$PWD:/repo:ro"
  registry.fedoraproject.org/fedora:45 bash -c 'dnf -y -q install weston
  xorg-x11-server-Xvfb xdotool mesa-vulkan-drivers vulkan-tools libxkbcommon-x11 &&
  cd /repo && scripts/display-check.sh weston scripts/smoke.sh
  target/release/pleat'`.
  Before a pull request leaves draft, run the suite locally on both Xvfb
  and Weston: X11 and Wayland differ in focus and window activation, and a
  case can pass on one and fail on the other.
- Faults (AC-040, plan 14h): `scripts/smoke-faults.sh <pleat binary> [<runs>]`,
  which the smoke suite runs once. With more runs it counts the missing reports
  and the hangs of each fault.
- One process per installation (R-047): a second launch of the same binary
  hands its file to the running one. A launch with `PLEAT_SMOKE_SCRIPT` or
  `PLEAT_BENCH_EVENTS` never does: it fails while another pleat of the same
  folder runs, so give each parallel run its own copy of the binary.
  `scripts/other-user-check.sh <pleat binary> <hold example> <other user>`
  checks on Linux that another user gets nothing through the endpoint. It
  needs a second local user and root or passwordless sudo; CI creates the
  user. Build the example with `cargo build --release --locked -p
  pleat-instance --example hold`.
- Benchmark fixtures: `cargo run --release --locked -p pleat-fixtures`, from
  the repository root. Writes the `fixtures-v1` files and their SHA-256
  manifest `fixtures-v1.sha256` to `target/fixtures/`; check them with
  `(cd target/fixtures && sha256sum -c fixtures-v1.sha256)`. Never commit them. A change to the output needs a new
  fixture version.
- Benchmarks: `target/release/pleat-bench --app <program>`; see
  [docs/benchmark.md](docs/benchmark.md). Harness check against the test
  target: `target/release/pleat-bench --app target/release/pleat-bench-target
  --quick --evict none`. The editor's hooks, after the fixtures, on Weston:
  `scripts/display-check.sh weston scripts/bench-hooks.sh target/release/pleat
  target/release/pleat-bench` (functional only; on X11 it checks that pleat
  refuses the benchmark).
- OS-level keystrokes (plan 4d): `target/release/pleat-bench --app
  target/release/pleat --input os --only keystrokes`. It types real keys
  into the focused window of the live session; run it only with the owner's
  OK, on an untouched machine. `cargo test -p pleat-os -- --ignored` creates
  and removes the uinput keyboard without typing.
- GPUI comes from the fork `daniel-kindl/gpui` (branch `pleat-0.3.0`), pinned
  by commit in the root `Cargo.toml`. Change GPUI there and repin; never
  force-push the branch. Pleat's gates do not build the fork's own tests, and
  its Windows crates do not build from Linux. Before you repin a fork change
  to a Windows crate, run `cargo test -p <crate> --lib` and
  `cargo clippy -p <crate> --all-targets -- -D warnings` in the fork on
  Windows (the notebook). Fork test modules must not `use super::*`: it
  imports `gpui::test`, which shadows `#[test]`.

CI (`.github/workflows/ci.yml`) runs all of these on Linux (ubuntu-22.04, the
glibc 2.35 base) and Windows, plus actionlint and a gitleaks secret scan.

## Rules

- Every crate lives in `crates/`, sets `publish.workspace = true` and
  `[lints] workspace = true`, and inherits the workspace package fields.
- Do not set `RUSTFLAGS` in CI: it overrides `.cargo/config.toml`, which links
  the Windows C runtime statically (R-001).
- A new dependency needs a row in `docs/dependencies.md` and must pass
  `cargo deny`.
- After a change to the dependencies, read `git diff Cargo.lock`: Cargo
  re-resolves unrelated crates (twice so far, `swash` from `skrifa` 0.40.0 to
  0.44.0). Put such an entry back by hand and check with
  `cargo metadata --locked`. `scripts/check-lock.sh origin/main` finds them;
  the validate job runs it on each pull request.
- Each text that the user reads stands in the crate `pleat-strings` (R-039a).
  `cargo test -p pleat-strings` fails on one that stands elsewhere and on one
  that nothing uses. A text for the smoke driver goes through `smoke::note`.
  `pleat-plugin-api` may have no dependency and `pleat-plugin-sdk` only that
  one, so they build the file of their part in with `#[path]`. The test fails on
  a crate or bundled plugin that `lint.rs` does not list. The names in the
  `plugin.json` files are data of a plugin, outside the table.
- A size or instruction-count regression above 5% needs an entry in
  `docs/perf-exceptions.md` for that metric and the owner's approval (R-042).

## Project exceptions

- `unsafe` code in `crates/pleat-os` (owner, 2026-12-20). The workspace
  forbids `unsafe`; `pleat-os` sets its own lints, the workspace set with
  `unsafe_code = "deny"`, and allows it one item at a time for its FFI calls:
  the monotonic clock shared by the benchmark harness and the editor, uinput
  on Linux and `SendInput` on Windows, and the file calls of the atomic save
  (`ReplaceFileW`, `MoveFileExW`, a private `CreateFileW` and the file id
  through `GetFileInformationByHandle` on Windows, the POSIX access list
  through `fgetxattr`, `fsetxattr` and `fremovexattr` on Linux; extended by
  the owner 2026-12-21, plan increment 8b), and, under the same OK, the
  peer of a local connection (plan increment 8f: `SO_PEERCRED` on Linux; on
  Windows named pipes with a security descriptor for the current user, and
  the comparison of the pipe's owner with that user), and the report of a fault
  (owner, 2026-12-29, plan increment 14h: the handler of `crash-handler`, what
  an exception on Windows points to, and where a library is in memory there).
  Each unsafe block does
  one call and has a `SAFETY` comment (Clippy `undocumented_unsafe_blocks`).
  Reason: OS-level key injection, a clock both processes read, a file
  replacement that keeps the file's attributes and access list, the user
  at the other end of a connection and a fault have no safe API in std.
  Keep its lint list in step with `[workspace.lints]`.
- `unsafe` code in `crates/pleat-native` (owner, 2026-12-22, plan increment
  9d), with the same lints as `pleat-os`: it loads the libraries of native
  plugins, calls the functions of their table, and reads and writes the
  pointers that they pass to the host functions. Reason: a C ABI between two
  binaries has no safe form. Everything else of the native adapter is in
  `pleat-plugins`, without `unsafe`. The native sample and the test fixture
  (`examples/c-plugin/uppercase.c`, `crates/pleat-plugins/src/native/fixture.c`)
  are plugins in C: the tests and the `sample-c` example compile them.
- `unsafe` code in `crates/pleat-plugin-sdk` (owner, 2026-12-23, plan
  increment 11d), with the same lints as `pleat-os`: the imports of a WASM
  plugin, the host functions behind the function table of a native one, the
  entry function that takes that table, and, in the macro `plugin!`, the
  exports and the manifest section. Reason: a C ABI between two binaries has
  no safe form. A plugin that uses the SDK can forbid `unsafe` itself, and the
  example does.

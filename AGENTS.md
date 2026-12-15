# AGENTS.md

Pleat: portable desktop text editor. Rust, GPUI, WASM and native plugins.

## Specification

- [docs/spec.md](docs/spec.md) is APPROVED at version 0.3.3 (requirement text
  @ f8fa092). Implementation follows that exact text. A change to it needs a new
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
- Test: `cargo test --workspace --locked`
- Release build (R-045): `cargo build --workspace --release --locked`
- Linkage check: `scripts/check-linkage.sh target/release/pleat`
- Size gate: `scripts/size-gate.sh target/release/pleat [baseline-binary]`
- Dependencies: `cargo deny --locked check`
- Scripts: `shellcheck scripts/*.sh` and `scripts/test-gates.sh`
- Plugin ABI (header as strict C11 for native and wasm32, golden payloads):
  `scripts/check-abi.sh`. Needs gcc or clang, and clang for wasm32. The ABI
  contract is [docs/abi/v1.md](docs/abi/v1.md); a change to a layout there
  needs the header, the golden payloads and the checker changed with it.
- Headless display check: `scripts/display-check.sh xvfb|weston` checks that
  Xvfb or headless Weston and Mesa lavapipe present Vulkan frames; it loads
  only the lavapipe driver. Ubuntu 22.04 has no Wayland cube, so its Weston
  job sets `PLEAT_DISPLAY_SURFACE_ONLY=1` and checks only for a presentable
  Wayland surface. CI runs it
  in `.github/workflows/display.yml` (Ubuntu 22.04 and 24.04, Fedora 45 and
  Bazzite 45 containers). Locally, run it in a container:
  `podman run --rm --security-opt label=disable -v "$PWD/scripts:/scripts:ro"
  registry.fedoraproject.org/fedora:45 bash -c 'dnf -y -q install weston
  mesa-vulkan-drivers vulkan-tools && /scripts/display-check.sh weston'`.
- Benchmark fixtures: `cargo run --release --locked -p pleat-fixtures`, from
  the repository root. Writes the `fixtures-v1` files and their SHA-256
  manifest `fixtures-v1.sha256` to `target/fixtures/`; check them with
  `(cd target/fixtures && sha256sum -c fixtures-v1.sha256)`. Never commit them. A change to the output needs a new
  fixture version.
- Benchmarks: `target/release/pleat-bench --app <program>`; see
  [docs/benchmark.md](docs/benchmark.md). Harness check against the test
  target: `target/release/pleat-bench --app target/release/pleat-bench-target
  --quick --evict none`.

CI (`.github/workflows/ci.yml`) runs all of these on Linux (ubuntu-22.04, the
glibc 2.35 base) and Windows, plus actionlint and a gitleaks secret scan.

## Rules

- Every crate lives in `crates/`, sets `publish.workspace = true` and
  `[lints] workspace = true`, and inherits the workspace package fields.
- Do not set `RUSTFLAGS` in CI: it overrides `.cargo/config.toml`, which links
  the Windows C runtime statically (R-001).
- A new dependency needs a row in `docs/dependencies.md` and must pass
  `cargo deny`.
- A size regression above 5% needs an entry in `docs/perf-exceptions.md` and
  the owner's approval (R-042).

## Project exceptions

None.

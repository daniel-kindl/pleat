# Pleat

Portable Lightweight Extensible Advanced Text editor. A fast, portable desktop
text editor in Rust with GPUI and a WASM/native plugin system.

Status: in development, no release yet. It edits files in tabs, saves
them safely and runs a sample plugin. What is done and what is next is in
[docs/plan.md](docs/plan.md), the specification in [docs/spec.md](docs/spec.md).

## Build

Needs rustup; the toolchain version is pinned in `rust-toolchain.toml`.

```sh
cargo build --workspace --release --locked
```

The binary is `target/release/pleat` (`pleat.exe` on Windows).

`scripts/package.sh <folder>` builds the portable archive for this system: the
program, the bundled plugins, a `pleat.toml` under which they run and the licenses
of everything in it, with a release manifest. `pleat --verify` checks the files
against it; [docs/trust](docs/trust/README.md) says how releases are signed.

## Configuration

[docs/configuration.md](docs/configuration.md) lists the settings of `pleat.toml`
and the flag `--set`.

## Plugins

[docs/plugin-guide.md](docs/plugin-guide.md) shows how to write a plugin in Rust
or C11, from the templates in [templates](templates/).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues:
[SECURITY.md](SECURITY.md).

## License

[Apache 2.0](LICENSE).

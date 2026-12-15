# Pleat

Portable Lightweight Extensible Advanced Text editor. A fast, portable desktop
text editor in Rust with GPUI and a WASM/native plugin system.

Status: specification approved, no features yet. See
[docs/spec.md](docs/spec.md).

## Build

Needs rustup; the toolchain version is pinned in `rust-toolchain.toml`.

```sh
cargo build --workspace --release --locked
```

The binary is `target/release/pleat` (`pleat.exe` on Windows).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues:
[SECURITY.md](SECURITY.md).

## License

[Apache 2.0](LICENSE).

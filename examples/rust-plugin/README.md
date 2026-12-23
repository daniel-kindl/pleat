# A Pleat plugin in Rust

The command `example.upper.run` turns the ASCII letters of the selection into
upper case. The crate uses only `pleat-plugin-sdk` and is not a member of
Pleat's workspace.

```sh
# A sandboxed plugin: target/wasm32-unknown-unknown/release/uppercase.wasm
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown

# A native library: target/release/libuppercase.so, or uppercase.dll on Windows
cargo build --release
```

The manifest is `wasm.json` or `native.json`. They differ only in `kind`.

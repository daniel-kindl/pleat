#!/usr/bin/env bash
# Checks the format and the lints of the SDK for WASM and of the plugin crates
# outside the workspace, which the workspace's own checks leave out. Needs the
# target wasm32-unknown-unknown, which rust-toolchain.toml names.
#
# Usage: scripts/check-sdk.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
wasm=wasm32-unknown-unknown
target=$PWD/target/check-sdk

cargo clippy --package pleat-plugin-sdk --target "$wasm" --locked -- -D warnings
for plugin in examples/rust-plugin crates/pleat-plugin-sdk/tests/fixture; do
  (
    cd "$plugin"
    cargo fmt --check
    cargo clippy --locked --target-dir "$target" -- -D warnings
    cargo clippy --locked --target-dir "$target" --target "$wasm" -- -D warnings
  )
done
echo "the plugin crates are clean"

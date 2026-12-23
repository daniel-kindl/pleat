#!/usr/bin/env bash
# Compiles the example plugin of the SDK, examples/rust-plugin, for WASM. Needs
# the target wasm32-unknown-unknown, which rust-toolchain.toml names.
#
# Usage: scripts/build-example.sh <file to write>, for example
# target/release/sdk.wasm
set -euo pipefail
out=${1:?usage: build-example.sh <file to write>}
folder=$(cd "$(dirname "$out")" && pwd)
wasm=wasm32-unknown-unknown
cd "$(dirname "${BASH_SOURCE[0]}")/../examples/rust-plugin"

cargo build --release --locked --target "$wasm" --target-dir "$folder/sdk-example"
cp "$folder/sdk-example/$wasm/release/uppercase.wasm" "$folder/$(basename "$out")"

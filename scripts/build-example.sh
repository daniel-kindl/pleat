#!/usr/bin/env bash
# Compiles a plugin of the SDK for WASM. The name of the file to write says
# which: sdk.wasm is examples/rust-plugin, pictures.wasm the test plugin whose
# panel shows images, and spaces.wasm the one that keeps workspaces. Needs the target wasm32-unknown-unknown, which
# rust-toolchain.toml names.
#
# Usage: scripts/build-example.sh <file to write>, for example
# target/release/sdk.wasm
set -euo pipefail
out=${1:?usage: build-example.sh <file to write>}
folder=$(cd "$(dirname "$out")" && pwd)
name=$(basename "$out")
wasm=wasm32-unknown-unknown
case "$name" in
  sdk.wasm) plugin=examples/rust-plugin built=uppercase.wasm ;;
  pictures.wasm) plugin=crates/pleat-plugin-sdk/tests/pictures built=pictures.wasm ;;
  spaces.wasm) plugin=crates/pleat-plugin-sdk/tests/spaces built=spaces.wasm ;;
  *)
    echo "build-example: $name names no plugin: sdk.wasm, pictures.wasm or spaces.wasm" >&2
    exit 2
    ;;
esac
cd "$(dirname "${BASH_SOURCE[0]}")/../$plugin"

cargo build --release --locked --target "$wasm" --target-dir "$folder/sdk-example"
cp "$folder/sdk-example/$wasm/release/$built" "$folder/$name"

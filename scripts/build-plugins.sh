#!/usr/bin/env bash
# Compiles the bundled plugins (plugins/) for WASM into a folder. Needs the
# target wasm32-unknown-unknown, which rust-toolchain.toml names.
#
# Usage: scripts/build-plugins.sh <folder>, for example target/release
set -euo pipefail
out=${1:?usage: build-plugins.sh <folder>}
out=$(cd "$out" && pwd)
cd "$(dirname "${BASH_SOURCE[0]}")/.."
wasm=wasm32-unknown-unknown
target=${CARGO_TARGET_DIR:-target}
# shellcheck disable=SC2043 # More of them follow.
for plugin in syntax-highlight; do
  cargo build --release --locked --target "$wasm" -p "pleat-$plugin"
  cp "$target/$wasm/release/pleat_${plugin//-/_}.wasm" "$out/$plugin.wasm"
done

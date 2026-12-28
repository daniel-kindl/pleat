#!/usr/bin/env bash
# Checks the format and the lints of the SDK for WASM and of the plugin crates
# outside the workspace, with the template, and on Linux those of the fuzz
# targets. The workspace's own checks leave them out. Needs the target
# wasm32-unknown-unknown, which rust-toolchain.toml names.
#
# Usage: scripts/check-sdk.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
wasm=wasm32-unknown-unknown
target=$PWD/target/check-sdk

cargo clippy --package pleat-plugin-sdk --target "$wasm" --locked -- -D warnings
for plugin in examples/rust-plugin crates/pleat-plugin-sdk/tests/*/; do
  (
    cd "$plugin"
    cargo fmt --check
    cargo clippy --locked --target-dir "$target" -- -D warnings
    cargo clippy --locked --target-dir "$target" --target "$wasm" -- -D warnings
  )
done

# AddressSanitizer with cargo-fuzz (scripts/fuzz.sh) is for Linux.
if [[ $(uname -s) == Linux ]]; then
  (
    cd fuzz
    cargo fmt --check
    cargo clippy --locked --target-dir "$target" --all-targets -- -D warnings
  )
fi

# The template takes the SDK from the Git repository; here it gets the one of
# this checkout.
template=$target/template
rm -rf "$template"
mkdir -p "$template"
cp -R templates/rust-plugin/. "$template"
(
  sdk=$PWD/crates/pleat-plugin-sdk
  # Cargo on Windows does not know the paths of Git Bash.
  if command -v cygpath >/dev/null; then sdk=$(cygpath -m "$sdk"); fi
  cd "$template"
  sed -i "s|git = \"https://github.com/daniel-kindl/pleat\"|path = \"$sdk\"|" Cargo.toml
  grep -q -F "path = \"$sdk\"" Cargo.toml
  # This folder is inside Pleat's workspace.
  printf '\n[workspace]\n' >>Cargo.toml
  cargo fmt --check
  cargo clippy --offline --target-dir "$target" -- -D warnings
  cargo clippy --offline --target-dir "$target" --target "$wasm" -- -D warnings
)
echo "the plugin crates are clean"

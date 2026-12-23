#!/usr/bin/env bash
# Checks that the public plugin API crate depends on no other crate, so the
# WASM runtime cannot come with it (AC-013), and that the SDK depends on that
# crate alone, so neither can the editor or GPUI (AC-017).
#
# Usage: scripts/check-api-deps.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Usage: check <manifest> <expected package>...
check() {
  local manifest=$1 tree names
  shift
  tree="$(cargo tree --locked --manifest-path "$manifest" --edges normal,build --target all --prefix none)"
  names="$(cut -d ' ' -f 1 <<<"$tree")"
  if [[ "$names" != "$(printf '%s\n' "$@")" ]]; then
    echo "expected only these packages: $*. The tree:" >&2
    echo "$tree" >&2
    exit 1
  fi
  echo "only the expected packages: $*"
}

check crates/pleat-plugin-api/Cargo.toml pleat-plugin-api
check crates/pleat-plugin-sdk/Cargo.toml pleat-plugin-sdk pleat-plugin-api
# The example outside the workspace needs only the SDK (R-045).
check examples/rust-plugin/Cargo.toml uppercase pleat-plugin-sdk pleat-plugin-api

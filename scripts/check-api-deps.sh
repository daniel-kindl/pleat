#!/usr/bin/env bash
# Checks that the public plugin API crate depends on no other crate, so the
# WASM runtime cannot come with it (AC-013).
#
# Usage: scripts/check-api-deps.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

tree="$(cargo tree --locked --package pleat-plugin-api --edges normal,build --target all --prefix none)"
if [[ "$(wc -l <<<"$tree")" != 1 || "$tree" != pleat-plugin-api\ * ]]; then
  echo "pleat-plugin-api must have no dependencies, but has:" >&2
  echo "$tree" >&2
  exit 1
fi
echo "pleat-plugin-api has no dependencies"

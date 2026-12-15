#!/usr/bin/env bash
# Binary size gate (spec R-041, R-042).
# Fails when the binary is above the 20 MB ceiling (exit 1), or more than 5%
# larger than the baseline binary (exit 2). Without a baseline, only the
# ceiling applies.
# Usage: scripts/size-gate.sh <binary> [baseline-binary]
set -euo pipefail

binary="${1:?usage: size-gate.sh <binary> [baseline-binary]}"
baseline="${2:-}"
ceiling=20000000

size_of() { wc -c < "$1" | tr -d ' '; }

size="$(size_of "$binary")"
echo "binary size: $size bytes (ceiling $ceiling)"
if (( size > ceiling )); then
  echo "error: binary is above the 20 MB ceiling" >&2
  exit 1
fi

if [[ -z "$baseline" ]]; then
  echo "no baseline: regression check skipped"
  exit 0
fi

base_size="$(size_of "$baseline")"
echo "baseline size: $base_size bytes"
# Integer math: size > base * 1.05  <=>  size * 100 > base * 105
if (( size * 100 > base_size * 105 )); then
  echo "error: binary is more than 5% larger than the baseline" >&2
  exit 2
fi
echo "size ok"

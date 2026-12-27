#!/usr/bin/env bash
# Size gate (spec R-041, R-042) for the program or for the portable archive of
# scripts/package.sh, which counts as large as the files in it.
# Fails when it is above its ceiling (exit 1), 20 MB for the program and 50 MB
# for the archive, or more than 5% larger than the baseline (exit 2). Without a
# baseline, only the ceiling applies.
# Usage: scripts/size-gate.sh <binary> [baseline-binary]
#        scripts/size-gate.sh <archive.tar.gz> [baseline-archive.tar.gz]
set -euo pipefail

measured="${1:?usage: size-gate.sh <binary or archive> [baseline]}"
baseline="${2:-}"
name=binary
ceiling=20000000
if [[ "$measured" == *.tar.gz ]]; then
  name=distribution
  ceiling=50000000
fi

size_of() {
  if [[ $name == distribution ]]; then
    # tar fails with 2, which here means a regression.
    tar -x -z -O -f "$1" | wc -c | tr -d ' ' || exit 1
  else
    wc -c < "$1" | tr -d ' '
  fi
}

size="$(size_of "$measured")"
echo "$name size: $size bytes (ceiling $ceiling)"
if [[ $name == distribution ]]; then
  echo "archive size: $(wc -c < "$measured" | tr -d ' ') bytes"
fi
if (( size > ceiling )); then
  echo "error: the $name is above the $((ceiling / 1000000)) MB ceiling" >&2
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
  echo "error: the $name is more than 5% larger than the baseline" >&2
  exit 2
fi
echo "size ok"

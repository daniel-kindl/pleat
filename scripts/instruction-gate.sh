#!/usr/bin/env bash
# Instruction-count gate (spec R-042, plan increment 7d).
# Runs the kernel benchmarks under Callgrind (iai-callgrind) in the base tree,
# saves the counts as baseline "base", then runs them in the head tree against
# that baseline. Exit codes:
#   0  no benchmark is more than 5 % worse in instructions, or no baseline
#   2  a benchmark is more than 5 % worse (the CI step then checks for an
#      approved exception, as for the size gate)
#   1  anything else: a build or run error, or a count of 0, which means
#      Callgrind measured nothing
# Without a base tree, or when the base tree has no kernel benchmarks, the head
# runs alone and only the zero-count check applies.
# Usage: scripts/instruction-gate.sh <head-dir> [base-dir]
# Needs valgrind and iai-callgrind-runner on PATH. Tests set CARGO to a stub.
set -euo pipefail

head_dir="${1:?usage: instruction-gate.sh <head-dir> [base-dir]}"
base_dir="${2:-}"
cargo="${CARGO:-cargo}"
bench_file=crates/pleat-kernel-bench/benches/kernel.rs
home="$(cd "$head_dir" && pwd)/target/iai-gate"
rm -rf "$home"

bench() {
  local dir="$1"
  shift
  (cd "$dir" && "$cargo" bench -p pleat-kernel-bench --bench kernel --locked -- --home="$home" "$@")
}

# Fails when a count reads 0: the toggle did not match, nothing was measured.
check_counts() {
  local log="$1"
  if ! grep -Eq '^ +Instructions: ' "$log"; then
    echo "error: no instruction counts in the benchmark output" >&2
    return 1
  fi
  if grep -Eq '^ +Instructions: +0\|' "$log"; then
    echo "error: an instruction count is 0, so Callgrind measured nothing" >&2
    return 1
  fi
}

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

if [[ -n "$base_dir" && -f "$base_dir/$bench_file" ]]; then
  echo "base run: $base_dir"
  status=0
  bench "$base_dir" --save-baseline=base > "$log" 2>&1 || status=$?
  cat "$log"
  if (( status != 0 )); then
    echo "error: the base benchmarks failed (exit $status)" >&2
    exit 1
  fi
  check_counts "$log"
  baseline=(--baseline=base --callgrind-limits=ir=5%)
else
  echo "no baseline: regression check skipped"
  baseline=()
fi

echo "head run: $head_dir"
status=0
bench "$head_dir" "${baseline[@]}" > "$log" 2>&1 || status=$?
cat "$log"
check_counts "$log"
# iai-callgrind-runner exits 3 when a limit is exceeded; cargo passes it on.
case "$status" in
  0) echo "instructions ok" ;;
  3)
    echo "error: a kernel benchmark is more than 5% worse in instructions" >&2
    exit 2
    ;;
  *)
    echo "error: the head benchmarks failed (exit $status)" >&2
    exit 1
    ;;
esac

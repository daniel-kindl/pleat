#!/usr/bin/env bash
# Functional check of the editor's benchmark hooks (plan increment 4d): runs
# pleat-bench with the quick protocol against the pleat binary and fails if a
# run fails, that is, if the event file of a mode is incomplete. A metric above
# its limit does not fail this check: the quick protocol on a headless display
# is never gate evidence. On X11, which has no presentation feedback, it checks
# instead that pleat refuses the benchmark.
# Usage: scripts/bench-hooks.sh <pleat binary> <pleat-bench binary> [distribution]
# With the folder of the distribution, which holds the binary, Pleat runs with
# its bundled plugins.
# Needs the fixtures in target/fixtures (cargo run --release --locked -p
# pleat-fixtures, or the pleat-fixtures binary) and python3. Run it on the
# display under test, for example: scripts/display-check.sh weston
# scripts/bench-hooks.sh target/release/pleat target/release/pleat-bench
set -euo pipefail

pleat=${1:?usage: bench-hooks.sh <pleat binary> <pleat-bench binary>}
bench=${2:?usage: bench-hooks.sh <pleat binary> <pleat-bench binary>}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [[ -z ${WAYLAND_DISPLAY:-} && -n ${DISPLAY:-} ]]; then
  status=0
  PLEAT_BENCH_EVENTS=$work/events PLEAT_BENCH_MODE=idle timeout 30 "$pleat" \
    >"$work/log" 2>&1 || status=$?
  cat "$work/log"
  if ((status != 2)) || ! grep -q 'needs presentation feedback' "$work/log"; then
    echo "bench-hooks: FAIL (X11): pleat did not refuse the benchmark (status $status)" >&2
    exit 1
  fi
  echo "bench-hooks: ok (X11): pleat refuses the benchmark without presentation feedback"
  exit 0
fi

# Pleat reads the plugins of the distribution: one that is not the file of
# pleat.toml is a problem in its log, which fails the run.
if [[ -n ${3:-} ]]; then
  cp -r "$3" "$work/broken"
  printf x >>"$work/broken/plugins/markdown.wasm"
  status=0
  "$bench" --app "$work/broken/$(basename "$pleat")" --distribution "$work/broken" --quick --evict none \
    --only idle --out "$work/broken.json" >"$work/broken.log" || status=$?
  if ((status != 1)) || ! grep -q 'logged a problem.*markdown' "$work/broken.log"; then
    cat "$work/broken.log" >&2
    echo "bench-hooks: FAIL: a changed plugin did not fail the run (status $status)" >&2
    exit 1
  fi
fi

status=0
"$bench" --app "$pleat" ${3:+--distribution "$3"} --quick --evict none --only startup,idle,keystrokes,render,scroll,open \
  --out "$work/report.json" || status=$?
# 0: every metric within its limit; 1: a metric failed or is above its limit.
if ((status > 1)); then
  echo "bench-hooks: FAIL: pleat-bench exited with status $status" >&2
  exit 1
fi
python3 -I - "$work/report.json" <<'EOF'
import json, sys

# Every metric of the requested groups must have a value.
expected = [
    "cold_startup_p95", "warm_startup_p95", "idle_memory_max", "idle_cpu",
    "keystroke_to_display_p95", "keystroke_during_render_p95", "scroll_frame_time_p95", "open_100mb_p95",
    "open_100mb_full_load_p95",
]
report = json.load(open(sys.argv[1]))
measured = {
    m["name"] for m in report["metrics"]
    if m["status"] in ("pass", "fail", "reported") and m["value"] is not None
}
missing = [name for name in expected if name not in measured]
if missing:
    print(f"bench-hooks: FAIL: no value for {', '.join(missing)}", file=sys.stderr)
    sys.exit(1)
print(f"bench-hooks: ok: {len(expected)} metrics measured (quick protocol, not gate evidence)")
EOF

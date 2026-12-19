#!/usr/bin/env bash
# Automated smoke suite of the prototype (plan increment 4a, R-003, AC-003,
# R-048). Opens a generated file in the pleat binary, drives
# the scripts in tests/smoke through the binary's in-process driver
# (PLEAT_SMOKE_SCRIPT) on the real platform window, and checks the saved
# bytes and a clean exit.
# Usage: scripts/smoke.sh <pleat binary>
# Runs on the display of the environment: wrap it in display-check.sh for a
# headless one, for example scripts/display-check.sh weston scripts/smoke.sh
# target/release/pleat. The driver checks that GPUI uses the expected backend:
# Windows on Windows, Wayland when WAYLAND_DISPLAY is set, X11 otherwise.
set -euo pipefail

binary=${1:?usage: smoke.sh <pleat binary>}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) compositor=Windows ;;
  *)
    if [[ -n ${WAYLAND_DISPLAY:-} ]]; then
      compositor=Wayland
    elif [[ -n ${DISPLAY:-} ]]; then
      compositor=X11
    else
      echo "smoke: no display: set WAYLAND_DISPLAY or DISPLAY" >&2
      exit 1
    fi
    ;;
esac

# Runs one script on a file and checks the exit status, the driver's report
# and the saved bytes. Usage: run_case <name> <input> <expected> <script>
run_case() {
  local name=$1 input=$2 expected=$3 script=$4 status=0
  {
    printf 'compositor %s\n' "$compositor"
    cat "$script"
  } >"$work/$name.script"
  PLEAT_SMOKE_SCRIPT=$work/$name.script timeout 180 "$binary" "$input" \
    >"$work/$name.log" 2>&1 || status=$?
  cat "$work/$name.log"
  if ((status != 0)); then
    echo "smoke: FAIL ($name): pleat exited with status $status" >&2
    exit 1
  fi
  if ! grep -q -x "smoke: passed ($compositor)" "$work/$name.log"; then
    echo "smoke: FAIL ($name): the driver did not report success" >&2
    exit 1
  fi
  if ! cmp -s "$expected" "$input"; then
    echo "smoke: FAIL ($name): the saved file differs from the expected bytes:" >&2
    diff "$expected" "$input" | head -20 >&2 || true
    exit 1
  fi
  echo "smoke: ok ($compositor, $name): saved bytes match"
}

# 200 lines, so the view can scroll 50 lines down.
for i in $(seq -w 1 200); do
  printf 'line %s of the smoke file\n' "$i"
done >"$work/smoke.txt"
{
  printf 'Hello, pleat!?\n'
  cat "$work/smoke.txt"
} >"$work/expected.txt"
run_case basic "$work/smoke.txt" "$work/expected.txt" "$here/../tests/smoke/basic.script"

# One line far wider than the window.
long=$(printf '%0600d' 0 | tr 0 x)
printf '%s\n' "$long" >"$work/long.txt"
printf '%s!\n' "$long" >"$work/long-expected.txt"
run_case long-line "$work/long.txt" "$work/long-expected.txt" "$here/../tests/smoke/long-line.script"

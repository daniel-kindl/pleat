#!/usr/bin/env bash
# Automated smoke suite of the prototype (plan increment 4a, R-003, AC-003,
# R-048). Opens a generated file in the pleat binary, drives
# tests/smoke/basic.script through the binary's in-process driver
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

# 200 lines, so the view can scroll 50 lines down.
for i in $(seq -w 1 200); do
  printf 'line %s of the smoke file\n' "$i"
done >"$work/smoke.txt"
{
  printf 'Hello, pleat!?\n'
  cat "$work/smoke.txt"
} >"$work/expected.txt"
{
  printf 'compositor %s\n' "$compositor"
  cat "$here/../tests/smoke/basic.script"
} >"$work/smoke.script"

status=0
PLEAT_SMOKE_SCRIPT=$work/smoke.script timeout 180 "$binary" "$work/smoke.txt" \
  >"$work/out.log" 2>&1 || status=$?
cat "$work/out.log"
if ((status != 0)); then
  echo "smoke: FAIL: pleat exited with status $status" >&2
  exit 1
fi
if ! grep -q -x "smoke: passed ($compositor)" "$work/out.log"; then
  echo "smoke: FAIL: the driver did not report success" >&2
  exit 1
fi
if ! cmp -s "$work/expected.txt" "$work/smoke.txt"; then
  echo "smoke: FAIL: the saved file differs from the expected bytes:" >&2
  diff "$work/expected.txt" "$work/smoke.txt" | head -20 >&2 || true
  exit 1
fi
echo "smoke: ok ($compositor): saved bytes match"

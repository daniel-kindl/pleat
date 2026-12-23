#!/usr/bin/env bash
# Checks that a headless display server and the Mesa lavapipe Vulkan driver
# can present frames, the environment the GPUI smoke suite needs (R-003,
# AC-003). Usage: display-check.sh xvfb|weston [command [argument...]]
# With a command, runs it on that display after the checks pass and exits with
# its status, for example the smoke suite: display-check.sh weston
# scripts/smoke.sh target/release/pleat.
# Needs: Xvfb, weston for the weston mode, vulkaninfo and vkcube (vulkan-tools), lavapipe.
# PLEAT_DISPLAY_SURFACE_ONLY=1 accepts a presentable Wayland surface instead
# of presented frames where no Wayland cube exists (Ubuntu 22.04 only).
set -euo pipefail

mode=${1:?usage: display-check.sh xvfb|weston [command [argument...]]}
shift

# Load only lavapipe, so no check can pass on a hardware driver (AC-003).
# Loaders before 1.3.207 (Ubuntu 22.04) read VK_ICD_FILENAMES. Newer Mesa
# drops the architecture from the manifest name.
lvp_icd=
for candidate in /usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  /usr/share/vulkan/icd.d/lvp_icd.json; do
  if [[ -f $candidate ]]; then
    lvp_icd=$candidate
    break
  fi
done
if [[ -z $lvp_icd ]]; then
  echo "no lavapipe driver manifest in /usr/share/vulkan/icd.d" >&2
  exit 1
fi
export VK_DRIVER_FILES=$lvp_icd VK_ICD_FILENAMES=$lvp_icd
runtime=$(mktemp -d)
chmod 700 "$runtime"
server_pid=
xvfb_pid=

stop_server() {
  local pid
  for pid in $server_pid $xvfb_pid; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  rm -rf "$runtime"
}
trap stop_server EXIT
trap 'exit 130' INT TERM

# Waits up to 10 s until the test "$@" passes. Fails at once, with the
# server's log, if the server exits.
wait_ready() {
  for _ in $(seq 100); do
    if ! kill -0 "$server_pid" 2>/dev/null; then
      echo "the $mode server exited at startup:" >&2
      cat "$runtime/server.log" >&2
      return 1
    fi
    "$@" && return 0
    sleep 0.1
  done
  echo "timed out waiting for the $mode server:" >&2
  cat "$runtime/server.log" >&2
  return 1
}

# Starts Xvfb on a free display and sets DISPLAY. Usage: start_xvfb [size]
start_xvfb() {
  # -displayfd picks a free display and writes its number when ready.
  # Without -noreset the server restarts each time its last client leaves,
  # as between two smoke cases, and refuses a client that connects then.
  Xvfb -noreset -displayfd 3 -screen 0 "${1:-1280x800}x24" -nolisten tcp \
    3>"$runtime/display" >"$runtime/server.log" 2>&1 &
  server_pid=$!
  wait_ready test -s "$runtime/display"
  DISPLAY=:$(<"$runtime/display")
  export DISPLAY
}

case $mode in
  xvfb)
    start_xvfb
    unset WAYLAND_DISPLAY
    wsi=xcb
    ;;
  weston)
    # Weston's headless backend offers no wl_seat, and GPUI does not start
    # without one. So Weston runs with its x11 backend on Xvfb: a real Weston
    # compositor with a seat, on a machine without a display (owner decision,
    # 2026-12-19; plan, increment 4a). The X screen is larger than Weston's
    # window, so input that xdotool sends (scripts/smoke.sh) can enter the
    # window from outside, as Weston needs for pointer focus.
    start_xvfb 1400x900
    xvfb_pid=$server_pid
    # A private runtime directory, so the socket cannot collide.
    export XDG_RUNTIME_DIR=$runtime
    # Weston 9 (Ubuntu 22.04) names the backend by its module and takes
    # --use-pixman; Weston 12 and later take short names and --renderer.
    weston_major=$(weston --version | awk '{split($2, v, "."); print v[1]}')
    if ((weston_major >= 12)); then
      backend=(--backend=x11 --renderer=pixman)
    else
      backend=(--backend=x11-backend.so --use-pixman)
    fi
    # Without --idle-time=0, Weston blanks its output after 300 s without
    # input and sends no window a frame any more, so a smoke case that starts
    # later hangs. The suite takes longer than that on a slow runner.
    weston --no-config "${backend[@]}" --idle-time=0 --socket=wayland-99 \
      --width=1280 --height=800 >"$runtime/server.log" 2>&1 &
    server_pid=$!
    wait_ready test -S "$runtime/wayland-99"
    export WAYLAND_DISPLAY=wayland-99
    # Weston's own window on Xvfb, where xdotool can send it real input
    # (scripts/smoke.sh, the clipboard cases).
    export PLEAT_WESTON_X_DISPLAY=$DISPLAY
    unset DISPLAY
    wsi=wayland
    ;;
  *)
    echo "unknown mode $mode" >&2
    exit 2
    ;;
esac

# lavapipe is the only device CI has; the GPUI renderer needs Vulkan 1.3.
summary=$(vulkaninfo --summary 2>&1) || true
devices=$(grep -c 'deviceName *=' <<<"$summary" || true)
if ((devices != 1)) || ! grep -q 'deviceName *= *llvmpipe' <<<"$summary"; then
  echo "expected lavapipe as the only device, found $devices" >&2
  echo "$summary" >&2
  exit 1
fi
# vulkaninfo lists apiVersion before deviceName within each GPU block.
# Older versions print it as "4206847 (1.3.255)".
api=$(awk '/^GPU[0-9]+:/{api=""} /apiVersion/{api=$NF; gsub(/[()]/, "", api)} /deviceName *= *llvmpipe/{print api; exit}' <<<"$summary")
echo "lavapipe Vulkan $api"
IFS=. read -r api_major api_minor _ <<<"$api"
if [[ ! $api_major =~ ^[0-9]+$ || ! $api_minor =~ ^[0-9]+$ ]] ||
  ((api_major < 1 || (api_major == 1 && api_minor < 3))); then
  echo "lavapipe Vulkan $api is below 1.3" >&2
  exit 1
fi

# Present 120 frames through the window system. Older vulkan-tools (Ubuntu)
# have no --wsi option and ship vkcube-wayland for Wayland instead.
if grep -q -- --wsi <<<"$(vkcube --help 2>&1 || true)"; then
  cube=(vkcube --wsi "$wsi")
elif [[ $wsi == xcb ]]; then
  cube=(vkcube)
elif command -v vkcube-wayland >/dev/null; then
  cube=(vkcube-wayland)
elif [[ ${PLEAT_DISPLAY_SURFACE_ONLY:-} != 1 ]]; then
  echo "no Wayland cube to present frames under $mode" >&2
  exit 1
else
  # Ubuntu 22.04 has no Wayland cube. Check that lavapipe offers a
  # presentable Wayland surface; the GPUI smoke suite presents frames.
  if ! info=$(vulkaninfo 2>&1); then
    echo "vulkaninfo failed under $mode:" >&2
    cat - "$runtime/server.log" <<<"$info" >&2
    exit 1
  fi
  surfaces=$(sed -n '/Presentable Surfaces/,/^Device Properties/p' <<<"$info")
  if ! grep -q 'Surface type = VK_KHR_wayland_surface' <<<"$surfaces" ||
    ! grep -q 'PRESENT_MODE_FIFO_KHR' <<<"$surfaces"; then
    echo "lavapipe offers no presentable Wayland surface under $mode" >&2
    cat "$runtime/server.log" >&2
    exit 1
  fi
  echo "$mode: lavapipe offers a presentable Wayland surface (no Wayland cube to present frames)"
  cube=()
fi
if ((${#cube[@]} > 0)); then
  if ! timeout 120 "${cube[@]}" --c 120 >"$runtime/vkcube.log" 2>&1; then
    echo "vkcube failed under $mode" >&2
    cat "$runtime/vkcube.log" "$runtime/server.log" >&2
    exit 1
  fi
  if ! grep -q 'Selected GPU .*llvmpipe' "$runtime/vkcube.log"; then
    echo "vkcube did not render on lavapipe:" >&2
    cat "$runtime/vkcube.log" >&2
    exit 1
  fi
  echo "$mode: presented 120 frames with lavapipe"
fi

if (($# > 0)); then
  status=0
  "$@" || status=$?
  if ((status != 0)); then
    echo "$mode server log:" >&2
    cat "$runtime/server.log" >&2
  fi
  exit "$status"
fi

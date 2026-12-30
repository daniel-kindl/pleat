#!/usr/bin/env bash
# Automated smoke suite of the prototype (plan increments 4a to 4c, R-003,
# AC-003, R-048). Opens a generated file in the pleat binary, drives
# the scripts in tests/smoke through the binary's in-process driver
# (PLEAT_SMOKE_SCRIPT) on the real platform window, and checks the saved
# bytes and a clean exit. It replaces the contents of the system clipboard.
# Usage: scripts/smoke.sh <pleat binary>
# The compiled sample plugins uppercase.wasm and lines.wasm must be next to the
# binary, each compiled with its own file name:
# cargo run -p pleat-plugins --example sample-wasm -- target/release/uppercase.wasm
# and so must the one in C11, as the module c.wasm and as the native library
# uppercase.so or uppercase.dll:
# cargo run -p pleat-plugins --example sample-c -- target/release/c.wasm
# cargo run -p pleat-plugins --example sample-c -- target/release/uppercase.so
# and the one that ends Pleat with a fault, fault.so or fault.dll:
# cargo run -p pleat-plugins --example sample-c -- target/release/fault.so
# and the example of the SDK, examples/rust-plugin, compiled to sdk.wasm:
# scripts/build-example.sh target/release/sdk.wasm
# And the plugin whose panel shows images, with the same script:
# scripts/build-example.sh target/release/pictures.wasm
# scripts/build-example.sh target/release/spaces.wasm
# And the bundled plugins: scripts/build-plugins.sh target/release
# Runs on the display of the environment: wrap it in display-check.sh for a
# headless one, for example scripts/display-check.sh weston scripts/smoke.sh
# target/release/pleat. The driver checks that GPUI uses the expected backend:
# Windows on Windows, Wayland when WAYLAND_DISPLAY is set, X11 otherwise.
set -euo pipefail

binary=${1:?usage: smoke.sh <pleat binary>}
here=$(cd "$(dirname "$0")" && pwd)
for sample in uppercase.wasm lines.wasm sdk.wasm pictures.wasm spaces.wasm c.wasm syntax-highlight.wasm markdown.wasm workspace.wasm file-explorer.wasm search.wasm; do
  if [[ ! -f $(dirname "$binary")/$sample ]]; then
    echo "smoke: FAIL: no $sample next to $binary (see the usage above)" >&2
    exit 1
  fi
done
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) native=uppercase.dll ;;
  *) native=uppercase.so ;;
esac
if [[ ! -f $(dirname "$binary")/$native ]]; then
  echo "smoke: FAIL: no $native next to $binary (see the usage above)" >&2
  exit 1
fi
work=$(mktemp -d)
trap 'clean_up' EXIT
# The folder that read_only changed, until writable changes it back.
kept_read_only=''
clean_up() {
  [[ -z $kept_read_only ]] || writable "$kept_read_only"
  rm -rf "$work"
}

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

# Clicks the middle of Weston's output once the driver waits for a click
# (the wait-for-click step). The 900x650 window covers that point wherever
# Weston places it on the 1280x800 output of display-check.sh. The pointer
# first moves outside Weston's window on the larger X screen, so that it
# enters the window: Weston gives pointer focus only then. Usage:
# click_when_waiting <log>
click_when_waiting() {
  local i
  for i in $(seq 1 300); do
    if grep -q -x 'smoke: waiting for a click' "$1" 2>/dev/null; then
      DISPLAY=$PLEAT_WESTON_X_DISPLAY xdotool mousemove 1350 880 sleep 0.3 \
        mousemove 640 400 sleep 0.3 click 1
      return
    fi
    sleep 0.2
  done
}

# The path as the program reads it. Git Bash passes environment variables
# unconverted, so pleat.exe would read /tmp/x as C:\tmp\x: convert it.
# Usage: native_path <path>
native_path() {
  if [[ $compositor == Windows ]]; then
    # cygpath fails on a path under a regular file (the recovery-off case):
    # convert the parent, then add the last name.
    cygpath -w "$1" 2>/dev/null ||
      printf '%s\\%s\n' "$(native_path "$(dirname "$1")")" "$(basename "$1")"
  else
    printf '%s\n' "$1"
  fi
}

# No launch reads the settings or the plugins of the installation, or writes its
# logs. None of the paths exists.
PLEAT_CONFIG_FILE=$(native_path "$work/no-settings.toml")
PLEAT_PLUGIN_FOLDER=$(native_path "$work/no-plugins")
PLEAT_LOG_DIR=$(native_path "$work/logs")
export PLEAT_CONFIG_FILE PLEAT_PLUGIN_FOLDER PLEAT_LOG_DIR
# A credential that every run has at hand; the end of this script looks for it.
export API_TOKEN=s3cr3t-token

# Fails unless every recovery session in a store ended cleanly: after a
# window closes, the next launch offers nothing, and no lock file is left.
# Usage: check_closed <store> <case name>
check_closed() {
  local session
  for session in "$1"/*/; do
    if [[ -d $session && ! -f ${session}closed ]]; then
      echo "smoke: FAIL ($2): the recovery session $session did not end cleanly" >&2
      exit 1
    fi
  done
  # A session removed on close takes its lock file with it.
  local lock
  for lock in "$1"/*-*.lock; do
    if [[ -f $lock && ! -d ${lock%.lock} ]]; then
      echo "smoke: FAIL ($2): the lock file $lock outlived its session" >&2
      exit 1
    fi
  done
}

# The SHA-256 of a sample plugin in a folder, by default the WASM one.
plugin_digest() {
  sha256sum <"$1/${2:-uppercase.wasm}" | cut -d ' ' -f 1
}

# The start of a plugin's table in pleat.toml. Usage: plugin_table <file name>
# <sha256> <grants, with commas between them>
plugin_table() {
  local id=example.upper
  case $1 in
    lines.wasm) id=example.lines ;;
    pictures.wasm) id=example.pictures ;;
    spaces.wasm) id=example.spaces ;;
    syntax-highlight.wasm) id=pleat.syntax-highlight ;;
    markdown.wasm) id=pleat.markdown ;;
    workspace.wasm) id=pleat.workspace ;;
    file-explorer.wasm) id=pleat.file-explorer ;;
    search.wasm) id=pleat.search ;;
  esac
  printf '[plugins."%s"]\ndigest = "%s"\ngrants = ["%s"]\n' "$id" "$2" "${3//,/\", \"}"
}

# Runs one script on a file and checks the exit status, the driver's report,
# the saved bytes and that the recovery session ended cleanly. Each case has
# its own recovery store, unless store= names one, and its own quarantine
# file, unless quarantine= names one; disabled= is what that file must hold
# after the run. The file that counts failed starts is its own too, unless
# startup= names one, and must be gone after the run. With safe=yes, pleat
# starts with --safe-mode. With click=yes, the
# script waits for one real click first. config= is the text of pleat.toml,
# to which the table of the plugin is added. The file must be the same after the
# run; with beside=yes, it and the plugins are where pleat looks for them, next
# to the program. flags= are more arguments. plugins= names the folder of the
# plugins, by default a new one, into which the plugin is copied. table=no leaves
# out the plugin's table, and mode= is its mode, by default lazy. digest=
# is the recorded SHA-256 of the sample plugin, by default the right one. plugin= names its file, by default the WASM
# one, and trusted=true trusts it as native code. grants= names the capabilities
# it gets, by default the ones it needs. logged= is a line that the
# program must write once to its output. session= names the file of the session,
# by default none, folders= the one of the folders that the user knows,
# data= the folder with what plugins keep, by default none, and
# alone=yes starts pleat without the input. launches= names a function that runs next to
# it with the log as its argument, for more launches. Usage: [click=yes] [store=<folder>] [quarantine=<file>] [disabled=<file>] [startup=<file>] [safe=yes]
# [config=<text>] [beside=yes] [flags=<arguments>] [plugins=<folder>] [table=no] [mode=<mode>] [digest=<sha256>] [plugin=<file>] [trusted=true] [grants=<names>]
# [logged=<line>] [trace=<file>] [calls=<calls>] [session=<file>] [folders=<file>] [data=<folder>] [alone=yes] [launches=<function>] run_case <name> <input> <expected> <script>
run_case() {
  local name=$1 input=$2 expected=$3 script=$4 status=0 clicker='' launcher=''
  local recovery=${store:-$work/recovery-$name} starts=${startup:-$work/startup-$name}
  local settings=$work/$name.toml launch=(timeout 180)
  local folder=${plugins:-$work/plugins-$name} file=${plugin:-uppercase.wasm}
  if [[ ${beside:-} == yes ]]; then
    settings=$(dirname "$binary")/pleat.toml
    folder=$(dirname "$binary")/plugins
    launch=(env -u PLEAT_CONFIG_FILE -u PLEAT_PLUGIN_FOLDER "${launch[@]}")
  fi
  mkdir -p "$folder"
  cp "$(dirname "$binary")/$file" "$folder/"
  {
    printf '%s\n' "${config:-}"
    if [[ ${table:-} != no ]]; then
      plugin_table "$file" "${digest:-$(plugin_digest "$folder" "$file")}" \
        "${grants-document.read,document.edit,commands.register}"
      printf 'mode = "%s"\nnative_trusted = %s\n' "${mode:-lazy}" "${trusted:-false}"
    fi
  } >"$settings"
  cp "$settings" "$settings.before"
  {
    printf 'compositor %s\n' "$compositor"
    if [[ ${click:-} == yes ]]; then
      printf 'wait-for-click\n'
    fi
    cat "$script"
  } >"$work/$name.script"
  : >"$work/$name.log"
  if [[ ${click:-} == yes ]]; then
    click_when_waiting "$work/$name.log" &
    clicker=$!
  fi
  if [[ -n ${launches:-} ]]; then
    "$launches" "$work/$name.log" &
    launcher=$!
  fi
  if [[ -n ${session:-} ]]; then
    launch=(env PLEAT_SESSION_FILE="$(native_path "$session")" "${launch[@]}")
  fi
  if [[ -n ${folders:-} ]]; then
    launch=(env PLEAT_FOLDERS_FILE="$(native_path "$folders")" "${launch[@]}")
  fi
  if [[ -n ${data:-} ]]; then
    launch=(env PLEAT_PLUGIN_DATA="$(native_path "$data")" "${launch[@]}")
  fi
  if [[ -n ${trace:-} ]]; then
    launch=("${launch[@]}" strace -f -qq -s 4096 -e "trace=${calls:-%file}" -o "$trace")
  fi
  local open=("$input")
  [[ -z ${alone:-} ]] || open=()
  [[ -z ${opens:-} ]] || open=("$opens")
  # shellcheck disable=SC2086 # The flags are words.
  PLEAT_PLUGIN_FOLDER=$(native_path "$folder") \
    PLEAT_QUARANTINE_FILE=$(native_path "${quarantine:-$work/quarantine-$name.toml}") \
    PLEAT_STARTUP_FILE=$(native_path "$starts") PLEAT_CONFIG_FILE=$(native_path "$settings") \
    PLEAT_RECOVERY_DIR=$(native_path "$recovery") PLEAT_SMOKE_SCRIPT=$work/$name.script \
    "${launch[@]}" "$binary" ${safe:+--safe-mode} ${flags:-} "${open[@]}" >"$work/$name.log" 2>&1 || status=$?
  if [[ -n $clicker ]]; then
    wait "$clicker" || true
  fi
  cat "$work/$name.log"
  if [[ -n $launcher ]] && ! wait "$launcher"; then
    echo "smoke: FAIL ($name): see above" >&2
    exit 1
  fi
  if ((status != 0)); then
    echo "smoke: FAIL ($name): pleat exited with status $status" >&2
    exit 1
  fi
  if ! grep -q -x "smoke: passed ($compositor)" "$work/$name.log"; then
    echo "smoke: FAIL ($name): the driver did not report success" >&2
    exit 1
  fi
  if [[ -n ${logged:-} && $(tr -d '\r' <"$work/$name.log" | grep -c -x -F "$logged") != 1 ]]; then
    echo "smoke: FAIL ($name): the log does not say once: $logged" >&2
    exit 1
  fi
  if [[ -e $starts ]]; then
    echo "smoke: FAIL ($name): the start still counts as a failed one" >&2
    exit 1
  fi
  if ! cmp "$settings.before" "$settings"; then
    echo "smoke: FAIL ($name): pleat wrote its configuration file" >&2
    exit 1
  fi
  if [[ -n ${disabled:-} ]] && ! diff "$disabled" "${quarantine:-$work/quarantine-$name.toml}"; then
    echo "smoke: FAIL ($name): the quarantine file is not as expected" >&2
    exit 1
  fi
  if ! cmp -s "$expected" "$input"; then
    echo "smoke: FAIL ($name): the saved file differs from the expected bytes:" >&2
    diff "$expected" "$input" | head -20 >&2 || true
    exit 1
  fi
  check_closed "$recovery" "$name"
  echo "smoke: ok ($compositor, $name): saved bytes match"
}

# run_case, and Pleat and its processes open no socket but those of this
# computer, such as the one of the display (AC-033, AC-040). Only where strace
# is. Usage: without_network <the arguments of run_case>
without_network() {
  watch_network run_case "$@"
}

# The same for crash_run. Usage: watch_network <run_case or crash_run> <its
# arguments>
watch_network() {
  local run=$1
  shift
  # Git for Windows has another program of this name.
  if [[ $compositor == Windows ]] || ! command -v strace >/dev/null; then
    echo "smoke: skipped (network of $1): no strace for this system"
    "$run" "$@"
    return
  fi
  trace=$work/$1.network calls=%network "$run" "$@"
  if ! grep -q 'AF_UNIX' "$work/$1.network"; then
    echo "smoke: FAIL ($1): the trace has no socket, so it proves nothing" >&2
    exit 1
  fi
  if grep -E 'AF_(INET|INET6|PACKET)\b' "$work/$1.network"; then
    echo "smoke: FAIL ($1): pleat used the network" >&2
    exit 1
  fi
}

# Makes a folder and what is in it read-only, or lets the user write again.
# Windows has no mode for that, so a rule of the folder denies it, also to an
# administrator. Usage: read_only <folder>, writable <folder>
read_only() {
  kept_read_only=$1
  if [[ $compositor != Windows ]]; then
    chmod -R a-w "$1"
    return
  fi
  # Git Bash may write anywhere for an administrator, so another program tries:
  # once before the rule, to show that it can, and once after.
  local try
  try="New-Item -ItemType File -Path '$(cygpath -w "$1")\\probe'"
  powershell.exe -NoProfile -Command "$try" >/dev/null
  rm "$1/probe"
  MSYS_NO_PATHCONV=1 icacls "$(cygpath -w "$1")" /deny "*S-1-1-0:(OI)(CI)(WD,AD,WEA,WA,DC,DE)" >/dev/null
  powershell.exe -NoProfile -Command "$try" >/dev/null 2>&1 || true
  if [[ -e $1/probe ]]; then
    echo "smoke: FAIL: the folder $1 is not read-only" >&2
    exit 1
  fi
}
writable() {
  if [[ $compositor != Windows ]]; then
    chmod -R u+w "$1"
  else
    MSYS_NO_PATHCONV=1 icacls "$(cygpath -w "$1")" /remove:d "*S-1-1-0" >/dev/null
  fi
  kept_read_only=''
}

# Copies the program to the new folder <folder>, as another installation.
# Usage: install_copy <folder>
install_copy() {
  mkdir "$1"
  cp "$binary" "$(dirname "$binary")/uppercase.wasm" "$1"
}

# Waits until the driver prints a signal step's text. Usage:
# wait_for_signal <log> <text>
wait_for_signal() {
  # Longer than an autosave takes.
  local tries=600
  while ((tries-- > 0)); do
    if grep -q -x "smoke: $2" "$1" 2>/dev/null; then return; fi
    sleep 0.1
  done
  echo "smoke: FAIL: no signal '$2'" >&2
  exit 1
}

# A launch next to a running pleat of the same installation: it must end
# with <status>, and write nothing of its own, such as a recovery session.
# Usage: launch_again <status> [file]
launch_again() {
  local expected=$1 status=0
  shift
  PLEAT_STARTUP_FILE=$(native_path "$work/startup-again") \
    PLEAT_RECOVERY_DIR=$(native_path "$work/recovery-again") \
    timeout 60 "$binary" "$@" >"$work/again.log" 2>&1 || status=$?
  cat "$work/again.log"
  if ((status != expected)); then
    echo "smoke: FAIL: another launch with '$*' ended with status $status, not $expected" >&2
    exit 1
  fi
  if [[ -e $work/recovery-again ]]; then
    echo "smoke: FAIL: another launch with '$*' started a session of its own" >&2
    exit 1
  fi
}

# 200 lines, so the view can scroll 50 lines down.
for i in $(seq -w 1 200); do
  printf 'line %s of the smoke file\n' "$i"
done >"$work/smoke.txt"
{
  printf 'Hello, pleat!?\n'
  cat "$work/smoke.txt"
} >"$work/expected.txt"
cp "$work/smoke.txt" "$work/resize.txt"
run_case basic "$work/smoke.txt" "$work/expected.txt" "$here/../tests/smoke/basic.script"

# One line far wider than the window.
long=$(printf '%0600d' 0 | tr 0 x)
printf '%s\n' "$long" >"$work/long.txt"
printf '%s!\n' "$long" >"$work/long-expected.txt"
run_case long-line "$work/long.txt" "$work/long-expected.txt" "$here/../tests/smoke/long-line.script"

# Bidi caret, click and selection (checklist item 5). The Hebrew and Arabic
# words are written as UTF-8 bytes: printf's \u needs a UTF-8 locale.
printf 'abc \xd7\xa9\xd7\x9c\xd7\x95\xd7\x9d def\n' >"$work/hebrew.txt"
printf 'abc X\xd7\xa9\xd7\x9c\xd7\x95\xd7\x9d def\n' >"$work/hebrew-expected.txt"
run_case bidi-hebrew "$work/hebrew.txt" "$work/hebrew-expected.txt" "$here/../tests/smoke/bidi-hebrew.script"
printf '\xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 abc\n' >"$work/arabic.txt"
printf '\xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 Xabc\n' >"$work/arabic-expected.txt"
run_case bidi-arabic "$work/arabic.txt" "$work/arabic-expected.txt" "$here/../tests/smoke/bidi-arabic.script"

# Input method composition in mixed-direction text (checklist item 4).
printf 'abc \xd7\xa9\xd7\x9c\xd7\x95\xd7\x9d def\n' >"$work/ime.txt"
printf 'abc X\xd7\xa7\xd7\xa9\xd7\x9c\xd7\x95\xd7\x9d def\n' >"$work/ime-expected.txt"
run_case ime "$work/ime.txt" "$work/ime-expected.txt" "$here/../tests/smoke/ime.script"
printf 'abc def\n' >"$work/ime-japanese.txt"
printf 'abc\xe6\x97\xa5\xe6\x9c\xac def\n' >"$work/ime-japanese-expected.txt"
run_case ime-japanese "$work/ime-japanese.txt" "$work/ime-japanese-expected.txt" "$here/../tests/smoke/ime-japanese.script"

# Caret movement over combining accents, a joined emoji and vowel marks
# (AC-008).
printf 'ae\xcc\x81o\xcc\x88x\na\xf0\x9f\x91\xa9\xe2\x80\x8d\xf0\x9f\x91\xa9\xe2\x80\x8d\xf0\x9f\x91\xa7b\nabc \xd7\xa9\xd7\x81\xd6\xb8\xd7\x9c\xd7\x95\xd6\xb9\xd7\x9d def\nabc \xd9\x83\xd9\x8e\xd8\xaa\xd9\x8e\xd8\xa8\xd9\x8e def\n' >"$work/caret-unicode.txt"
printf 'ae\xcc\x81o\xcc\x88x\nab\nXabc \xd7\xa9\xd7\x81\xd6\xb8\xd7\x9c\xd7\x95\xd6\xb9\xd7\x9d def\nabc \xd9\x83\xd9\x8e\xd8\xaa\xd9\x8e\xd8\xa8\xd9\x8e def\n' >"$work/caret-unicode-expected.txt"
run_case caret-unicode "$work/caret-unicode.txt" "$work/caret-unicode-expected.txt" "$here/../tests/smoke/caret-unicode.script"

# Copy, cut and paste inside pleat (checklist item 6). A Wayland client
# takes the clipboard only with the serial of a real key or pointer press,
# which injected keys do not have, and gets it only with keyboard focus. On
# headless Weston (display-check.sh), xdotool clicks Weston's window on Xvfb
# once, which Weston passes on as a real pointer press. On another Wayland
# session the case is not checked; checklist item 6 covers it by hand.
printf 'hello world\n' >"$work/clipboard.txt"
printf 'worldhellohello \n' >"$work/clipboard-expected.txt"
if [[ $compositor != Wayland ]]; then
  run_case clipboard "$work/clipboard.txt" "$work/clipboard-expected.txt" "$here/../tests/smoke/clipboard.script"
elif [[ -n ${PLEAT_WESTON_X_DISPLAY:-} ]]; then
  # On headless Weston the case is required: fail without xdotool.
  if ! command -v xdotool >/dev/null; then
    echo "smoke: FAIL (Wayland, clipboard): xdotool is not installed" >&2
    exit 1
  fi
  click=yes run_case clipboard "$work/clipboard.txt" "$work/clipboard-expected.txt" "$here/../tests/smoke/clipboard.script"
else
  echo "smoke: not checked (Wayland, clipboard): copying needs real input on Wayland"
fi

# Paste from another application: the platform's clipboard tool puts the
# text there first. xclip stays in the background to serve the clipboard;
# its output goes to /dev/null, so it does not hold the caller's pipes open.
# On Wayland another client may take the clipboard only with real input of
# its own, or through a data-control protocol, which desktop compositors such
# as KWin offer and wl-copy uses; headless Weston offers neither. Where
# wl-copy cannot set the clipboard, checklist item 6 covers pasting from
# another application on Wayland by hand.
external=yes
case $compositor in
  Windows) powershell.exe -NoProfile -Command "Set-Clipboard -Value 'from outside'" ;;
  X11) printf 'from outside' | xclip -selection clipboard -i >/dev/null 2>&1 ;;
  Wayland)
    external=no
    if [[ -z ${PLEAT_WESTON_X_DISPLAY:-} ]] && command -v wl-copy >/dev/null &&
      printf 'from outside' | timeout 5 wl-copy >/dev/null 2>&1 &&
      pasted=$(timeout 5 wl-paste --no-newline 2>/dev/null) &&
      [[ $pasted == 'from outside' ]]; then
      external=yes
    fi
    ;;
esac
if [[ $external == no ]]; then
  echo "smoke: not checked (Wayland, clipboard-external): no other client can take the clipboard here"
else
  printf 'hello world\n' >"$work/external.txt"
  printf 'hello worldfrom outside\n' >"$work/external-expected.txt"
  run_case clipboard-external "$work/external.txt" "$work/external-expected.txt" "$here/../tests/smoke/clipboard-external.script"
fi

# The sample plugin uppercases the selected line, Arabic kept (checklist
# item 10).
printf 'abc \xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 def\nxyz\n' >"$work/plugin.txt"
printf 'ABC \xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 DEF\nxyz\n' >"$work/plugin-expected.txt"
run_case plugin "$work/plugin.txt" "$work/plugin-expected.txt" "$here/../tests/smoke/plugin.script"

# The same plugin as a native library does the same (plan increment 9d,
# R-012), and does not load when it is not trusted as native code (R-025).
printf 'abc \xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 def\nxyz\n' >"$work/plugin-native.txt"
plugin=$native trusted=true run_case plugin-native "$work/plugin-native.txt" "$work/plugin-expected.txt" "$here/../tests/smoke/plugin.script"
# And the same source in C11 as a WASM module (plan increment 11e, AC-023).
printf 'abc \xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 def\nxyz\n' >"$work/plugin-c.txt"
plugin=c.wasm run_case plugin-c "$work/plugin-c.txt" "$work/plugin-expected.txt" "$here/../tests/smoke/plugin.script"
printf 'abc\n' >"$work/plugin-native-untrusted.txt"
cp "$work/plugin-native-untrusted.txt" "$work/plugin-native-untrusted-expected.txt"
plugin=$native run_case plugin-native-untrusted "$work/plugin-native-untrusted.txt" "$work/plugin-native-untrusted-expected.txt" "$here/../tests/smoke/plugin-native-untrusted.script"

# Plugins come from their folder as pleat.toml says (plan increment 12b, R-015,
# R-024a, R-025): two of them run, a disabled one does not, an eager one starts
# with the window, and one without a table or a good signature does not run.
printf 'abc\n' >"$work/plugin-two.txt"
printf 'ABC\n' >"$work/plugin-two-expected.txt"
mkdir "$work/plugins-plugin-two"
cp "$(dirname "$binary")/lines.wasm" "$work/plugins-plugin-two/"
config=$(plugin_table lines.wasm "$(plugin_digest "$(dirname "$binary")" lines.wasm)" document.read,ui.render && printf 'mode = "eager"') \
  run_case plugin-two "$work/plugin-two.txt" "$work/plugin-two-expected.txt" "$here/../tests/smoke/plugin-two.script"
for name in plugin-disabled plugin-eager plugin-unlisted plugin-unsigned plugin-signature; do
  printf 'abc\n' >"$work/$name.txt"
  cp "$work/$name.txt" "$work/$name-expected.txt"
done
# Installed by copy next to the program (AC-024a).
install_copy "$work/installed-plugin"
printf 'abc \xd9\x85\xd8\xb1\xd8\xad\xd8\xa8\xd8\xa7 def\nxyz\n' >"$work/plugin-installed.txt"
binary=$work/installed-plugin/$(basename "$binary") beside=yes run_case plugin-installed "$work/plugin-installed.txt" "$work/plugin-expected.txt" "$here/../tests/smoke/plugin.script"
mode=disabled run_case plugin-disabled "$work/plugin-disabled.txt" "$work/plugin-disabled-expected.txt" "$here/../tests/smoke/plugin-disabled.script"
mode=eager plugin=lines.wasm grants=document.read run_case plugin-eager "$work/plugin-eager.txt" "$work/plugin-eager-expected.txt" "$here/../tests/smoke/plugin-eager.script"
table=no run_case plugin-unlisted "$work/plugin-unlisted.txt" "$work/plugin-unlisted-expected.txt" "$here/../tests/smoke/plugin-unlisted.script"
config='trust.policy = "signed"' run_case plugin-unsigned "$work/plugin-unsigned.txt" "$work/plugin-unsigned-expected.txt" "$here/../tests/smoke/plugin-unsigned.script"
mkdir "$work/plugins-plugin-signature"
printf 'none\n' >"$work/plugins-plugin-signature/uppercase.wasm.minisig"
config='trust.policy = "signed"' run_case plugin-signature "$work/plugin-signature.txt" "$work/plugin-signature-expected.txt" "$here/../tests/smoke/plugin-signature.script"

# Word, line and page movement (plan increment 7c).
printf 'one two\nab\nthree four\n' >"$work/navigation.txt"
printf '0W two\nab2\nthr3ee four\n4' >"$work/navigation-expected.txt"
run_case navigation "$work/navigation.txt" "$work/navigation-expected.txt" "$here/../tests/smoke/navigation.script"

# Opening a missing file keeps the document and its path.
printf 'keep\n' >"$work/open-missing.txt"
printf 'Xkeep\n' >"$work/open-missing-expected.txt"
run_case open-missing "$work/open-missing.txt" "$work/open-missing-expected.txt" "$here/../tests/smoke/open-missing.script"

# Encodings (plan increment 8a, R-008). The fixtures come from the
# pleat-files tests.
fixtures=$here/../crates/pleat-files/tests/fixtures
cp "$fixtures/invalid-utf-16le.txt" "$work/read-only.txt"
run_case read-only "$work/read-only.txt" "$fixtures/invalid-utf-16le.txt" "$here/../tests/smoke/read-only.script"
cp "$fixtures/shift_jis-lf.txt" "$work/unrepresentable-cancel.txt"
run_case unrepresentable-cancel "$work/unrepresentable-cancel.txt" "$fixtures/shift_jis-lf.txt" "$here/../tests/smoke/unrepresentable-cancel.script"
cp "$fixtures/shift_jis-lf.txt" "$work/unrepresentable-utf8.txt"
iconv -f SHIFT_JIS -t UTF-8 "$fixtures/shift_jis-lf.txt" |
  sed '2s/^/\xc3\xa9/' >"$work/unrepresentable-utf8-expected.txt"
run_case unrepresentable-utf8 "$work/unrepresentable-utf8.txt" "$work/unrepresentable-utf8-expected.txt" "$here/../tests/smoke/unrepresentable-utf8.script"
cp "$fixtures/shift_jis-lf.txt" "$work/external-overwrite-utf8.txt"
run_case external-overwrite-utf8 "$work/external-overwrite-utf8.txt" "$work/unrepresentable-utf8-expected.txt" "$here/../tests/smoke/external-overwrite-utf8.script"
printf 'abc\n' >"$work/reopen-encoding.txt"
printf 'X\x00abc\n' >"$work/reopen-encoding-expected.txt"
run_case reopen-encoding "$work/reopen-encoding.txt" "$work/reopen-encoding-expected.txt" "$here/../tests/smoke/reopen-encoding.script"

# A save that fails keeps the edits, names the path and the reason, and
# offers Save As (plan increment 8b, R-009, R-011). The file is read-only.
printf 'keep\n' >"$work/write-failure.txt"
cp "$work/write-failure.txt" "$work/write-failure-expected.txt"
case $compositor in
  Windows) attrib +r "$(cygpath -w "$work/write-failure.txt")" ;;
  *) chmod a-w "$work/write-failure.txt" ;;
esac
run_case write-failure "$work/write-failure.txt" "$work/write-failure-expected.txt" "$here/../tests/smoke/write-failure.script"
case $compositor in
  Windows) attrib -r "$(cygpath -w "$work/write-failure.txt")" ;;
  *) chmod u+w "$work/write-failure.txt" ;;
esac

# Runs pleat with the store <store> on <file> and the script steps <steps>
# (printf format), which must end with crash: the launch must end there.
# session= is as for run_case.
# [session=<file>] crash_run <name> <store> <file> <steps>
crash_run() {
  local name=$1 store=$2 file=$3 steps=$4 status=0 launch=(timeout 180)
  if [[ -n ${session:-} ]]; then
    launch=(env PLEAT_SESSION_FILE="$(native_path "$session")" "${launch[@]}")
  fi
  if [[ -n ${trace:-} ]]; then
    launch=("${launch[@]}" strace -f -qq -s 4096 -e "trace=$calls" -o "$trace")
  fi
  # shellcheck disable=SC2059 # The steps are a format: they hold \n.
  printf "compositor %s\n$steps" "$compositor" >"$work/$name.script"
  PLEAT_STARTUP_FILE=$(native_path "$work/startup-$name") \
    PLEAT_RECOVERY_DIR=$(native_path "$store") PLEAT_SMOKE_SCRIPT=$work/$name.script \
    "${launch[@]}" "$binary" "$file" >"$work/$name.log" 2>&1 || status=$?
  cat "$work/$name.log"
  if ((status == 0)) || ! grep -q -x 'smoke: crashing on purpose' "$work/$name.log"; then
    echo "smoke: FAIL ($name): pleat did not end at the crash step (status $status)" >&2
    exit 1
  fi
  if [[ -e $work/startup-$name ]]; then
    echo "smoke: FAIL ($name): a crash after the start counts as a failed start" >&2
    exit 1
  fi
}

# Runs a script during which the app quits. Usage: quit_run <script> <store>
# [file]
quit_run() {
  local status=0
  PLEAT_STARTUP_FILE=$(native_path "$work/startup-quit") \
    PLEAT_RECOVERY_DIR=$(native_path "$2") PLEAT_SMOKE_SCRIPT=$1 \
    timeout 180 "$binary" ${3:+"$3"} >"$1.log" 2>&1 || status=$?
  cat "$1.log"
  if [[ $status != 0 ]]; then
    echo "smoke: FAIL ($(basename "$1" .script)): pleat exited with status $status" >&2
    exit 1
  fi
}

# Ends pleat as a crash does, before its window opens. The start is counted in
# the file <startup>. Usage: crash_start <startup>
crash_start() {
  local status=0
  printf 'crash\n' >"$work/crash-start.script"
  PLEAT_STARTUP_FILE=$(native_path "$1") PLEAT_RECOVERY_DIR=$(native_path "$work/recovery-crash-start") \
    PLEAT_SMOKE_SCRIPT=$work/crash-start.script \
    timeout 60 "$binary" >"$work/crash-start.log" 2>&1 || status=$?
  if ((status == 0)) || ! grep -q '^smoke: crashing on purpose' "$work/crash-start.log"; then
    cat "$work/crash-start.log"
    echo "smoke: FAIL (crash-start): pleat did not crash as it started (status $status)" >&2
    exit 1
  fi
}

# Recovery after a kill (plan increment 8d, R-009, AC-009): the first launch
# types, waits 6 s after the last edit and ends at once, as a kill does; the
# next launch offers the edits and recovers them, and the file is unchanged.
printf 'original text\n' >"$work/recover.txt"
cp "$work/recover.txt" "$work/recover-expected.txt"
crash_run crash "$work/recovery-kill" "$work/recover.txt" 'type edited \nwait 6000\ncrash\n'
store=$work/recovery-kill run_case recover "$work/recover.txt" "$work/recover-expected.txt" "$here/../tests/smoke/recover.script"

# Pleat may have to quit while a window has unsaved edits, as when the user
# signs out of Windows: the next launch offers them, also the ones typed just
# before (R-009). A window without edits leaves nothing.
printf 'original text\n' >"$work/quit.txt"
cp "$work/quit.txt" "$work/quit-expected.txt"
printf 'compositor %s\ntype edited \nquit\n' "$compositor" >"$work/quit.script"
quit_run "$work/quit.script" "$work/recovery-quit" "$work/quit.txt"
store=$work/recovery-quit run_case quit-recover "$work/quit.txt" "$work/quit-expected.txt" "$here/../tests/smoke/quit-recover.script"
printf 'compositor %s\nquit\n' "$compositor" >"$work/quit-clean.script"
quit_run "$work/quit-clean.script" "$work/recovery-quit-clean" "$work/quit.txt"
check_closed "$work/recovery-quit-clean" quit-clean
# Neither does an untitled document whose text is gone again.
printf 'compositor %s\ntype a\nkey backspace\nquit\n' "$compositor" >"$work/quit-empty.script"
quit_run "$work/quit-empty.script" "$work/recovery-quit-empty"
check_closed "$work/recovery-quit-empty" quit-empty

# The same through the messages that Windows sends when the user signs out.
# Pleat has to quit by itself and leave its session open. The checkpoint may be
# one from before the messages: `quit-recover` checks the last one.
if [[ $compositor == Windows ]]; then
  cp "$work/quit.txt" "$work/sign-out.txt"
  printf 'compositor Windows\ntype edited \nsignal ready\nwait 60000\nclose\n' >"$work/sign-out.script"
  : >"$work/sign-out.script.log"
  {
    wait_for_signal "$work/sign-out.script.log" ready
    powershell.exe -NoProfile -ExecutionPolicy Bypass \
      -File "$(cygpath -w "$here/end-session.ps1")" "$(cygpath -w "$binary")"
  } &
  sender=$!
  quit_run "$work/sign-out.script" "$work/recovery-sign-out" "$work/sign-out.txt"
  if ! wait "$sender"; then
    echo "smoke: FAIL (sign-out): the messages were not sent" >&2
    exit 1
  fi
  store=$work/recovery-sign-out run_case sign-out-recover "$work/sign-out.txt" "$work/quit-expected.txt" "$here/../tests/smoke/quit-recover.script"
fi

# Losing the focus checkpoints the edits at once; they stay unsaved.
printf 'focus\n' >"$work/focus-loss.txt"
cp "$work/focus-loss.txt" "$work/focus-loss-expected.txt"
run_case focus-loss "$work/focus-loss.txt" "$work/focus-loss-expected.txt" "$here/../tests/smoke/focus-loss.script"

# A slow disk does not leave the recovery session of a clean exit open, which
# would offer the discarded edits at the next launch (R-009).
printf 'slow\n' >"$work/slow-close.txt"
cp "$work/slow-close.txt" "$work/slow-close-expected.txt"
run_case slow-close "$work/slow-close.txt" "$work/slow-close-expected.txt" "$here/../tests/smoke/slow-close.script"

# A store that cannot be created, as in a read-only installation: recovery
# is off with a warning that stays, and saving works (R-001, R-009).
printf 'off\n' >"$work/recovery-off.txt"
printf 'Xoff\n' >"$work/recovery-off-expected.txt"
store=$work/recovery-off.txt/recovery run_case recovery-off "$work/recovery-off.txt" "$work/recovery-off-expected.txt" "$here/../tests/smoke/recovery-off.script"

# A full store: the crashed session's checkpoint grows to the whole cap. Its
# text comes first in the file and its header last, so a hole in front of it
# makes a long text. On Linux the hole takes no space on the disk.
# Once with the default cap, and once with the one of the configuration.
for cap in 256 2; do
  name=storage-full-$cap
  printf 'base\n' >"$work/$name-crashed.txt"
  crash_run "$name-crash" "$work/recovery-$name" "$work/$name-crashed.txt" 'type lost \nwait-for-checkpoint\ncrash\n'
  checkpoints=("$work/recovery-$name"/*/*.checkpoint)
  if [[ ${#checkpoints[@]} != 1 || ! -f ${checkpoints[0]} ]]; then
    echo "smoke: FAIL ($name): not one checkpoint: ${checkpoints[*]}" >&2
    exit 1
  fi
  size=$(wc -c <"${checkpoints[0]}")
  cp "${checkpoints[0]}" "$work/checkpoint"
  truncate -s 0 "${checkpoints[0]}"
  truncate -s $((cap * 1000 * 1000 - size)) "${checkpoints[0]}"
  cat "$work/checkpoint" >>"${checkpoints[0]}"
  printf 'base\n' >"$work/$name.txt"
  printf 'mine more base\n' >"$work/$name-expected.txt"
  sed "s/@CAP@/$cap/; s/@NAME@/$name/" "$here/../tests/smoke/storage-full.script" >"$work/storage-full.steps"
  config=''
  if ((cap != 256)); then
    config="recovery.cap = $cap"
  fi
  store=$work/recovery-$name config=$config run_case "$name" "$work/$name.txt" "$work/$name-expected.txt" "$work/storage-full.steps"
done
unset config

# External changes (plan increment 8e, R-011, AC-011): a clean document
# reloads, or offers the reload; edits and a change conflict until the user
# picks a choice; a deleted file is saved again.
printf 'original text\n' >"$work/external-reload.txt"
printf 'Xreloaded text\n' >"$work/external-reload-expected.txt"
run_case external-reload "$work/external-reload.txt" "$work/external-reload-expected.txt" "$here/../tests/smoke/external-reload.script"
printf 'original text\n' >"$work/external-prompt.txt"
printf 'theirs\n' >"$work/external-prompt-expected.txt"
config=$'[files]\nreload = "prompt"\n' run_case external-prompt "$work/external-prompt.txt" "$work/external-prompt-expected.txt" "$here/../tests/smoke/external-prompt.script"
printf 'original text\n' >"$work/external-prompt-edit.txt"
printf 'theirs\n' >"$work/external-prompt-edit-expected.txt"
config=$'[files]\nreload = "prompt"\n' run_case external-prompt-edit "$work/external-prompt-edit.txt" "$work/external-prompt-edit-expected.txt" "$here/../tests/smoke/external-prompt-edit.script"
printf 'base\n' >"$work/external-conflict.txt"
printf 'mine Ybase\n' >"$work/external-conflict-expected.txt"
run_case external-conflict "$work/external-conflict.txt" "$work/external-conflict-expected.txt" "$here/../tests/smoke/external-conflict.script"
# A reload whose bytes are not valid text keeps the read-only warning.
printf 'base\n' >"$work/external-reload-invalid.txt"
printf 'bad \377 byte\n' >"$work/external-reload-invalid-expected.txt"
run_case external-reload-invalid "$work/external-reload-invalid.txt" "$work/external-reload-invalid-expected.txt" "$here/../tests/smoke/external-reload-invalid.script"
printf 'base\n' >"$work/external-conflict-reload.txt"
printf 'theirs\n' >"$work/external-conflict-reload-expected.txt"
run_case external-conflict-reload "$work/external-conflict-reload.txt" "$work/external-conflict-reload-expected.txt" "$here/../tests/smoke/external-conflict-reload.script"
# Save As in a conflict: the edits go to the other file, and the changed
# file keeps what the other program wrote.
printf 'base\n' >"$work/external-conflict-save-as.txt"
printf 'theirs\n' >"$work/external-conflict-save-as-expected.txt"
printf 'mine more base\n' >"$work/external-conflict-copy-expected.txt"
check_copy() {
  wait_for_signal "$1" saved
  cmp "$work/external-conflict-copy-expected.txt" "$work/external-conflict-copy.txt"
}
launches=check_copy run_case external-conflict-save-as "$work/external-conflict-save-as.txt" "$work/external-conflict-save-as-expected.txt" "$here/../tests/smoke/external-conflict-save-as.script"
printf 'kept\n' >"$work/external-deleted.txt"
cp "$work/external-deleted.txt" "$work/external-deleted-expected.txt"
run_case external-deleted "$work/external-deleted.txt" "$work/external-deleted-expected.txt" "$here/../tests/smoke/external-deleted.script"
# A deleted file's text is protected at once, though it was saved by
# Pleat: a crash after the delete offers the saved text, and Ctrl+S writes
# the file again.
printf 'kept\n' >"$work/external-deleted-recover.txt"
printf 'saved kept\n' >"$work/external-deleted-recover-expected.txt"
crash_run delete-crash "$work/recovery-deleted" "$work/external-deleted-recover.txt" \
  'type saved \nkey ctrl-s\nexpect-status Saved\ndelete-file\nwait-for-banner was deleted on disk\nwait 1500\nexpect-checkpoints 1\ncrash\n'
# A copy of the store offers the same edits to the next case.
cp -R "$work/recovery-deleted" "$work/recovery-discard"
store=$work/recovery-deleted run_case external-deleted-recover "$work/external-deleted-recover.txt" "$work/external-deleted-recover-expected.txt" "$here/../tests/smoke/external-deleted-recover.script"
# Edits checkpointed before the file goes stay one document: the edits
# after the delete replace their checkpoint, and a crash offers the latest.
printf 'kept\n' >"$work/external-dirty-deleted.txt"
printf 'dirty more kept\n' >"$work/external-dirty-deleted-expected.txt"
crash_run dirty-delete-crash "$work/recovery-dirty-deleted" "$work/external-dirty-deleted.txt" \
  'type dirty \nwait 3000\nexpect-checkpoints 1\ndelete-file\nwait-for-banner was deleted on disk\ntype more \nwait 3000\nexpect-checkpoints 2\ncrash\n'
store=$work/recovery-dirty-deleted run_case external-dirty-deleted "$work/external-dirty-deleted.txt" "$work/external-dirty-deleted-expected.txt" "$here/../tests/smoke/external-dirty-deleted.script"
# Two banners: the conflict stays after the recovery is answered.
printf 'base\n' >"$work/external-discard.txt"
printf 'mine base\n' >"$work/external-discard-expected.txt"
store=$work/recovery-discard run_case external-discard "$work/external-discard.txt" "$work/external-discard-expected.txt" "$here/../tests/smoke/external-discard.script"
# Autosave (plan increment 8e, R-009, AC-009): 30 s after the last edit when
# on, never over a conflict or a deleted file, and off by default.
printf 'base\n' >"$work/autosave.txt"
printf 'one two base\n' >"$work/autosave-expected.txt"
config=$'[files]\nautosave = true\n' run_case autosave "$work/autosave.txt" "$work/autosave-expected.txt" "$here/../tests/smoke/autosave.script"
printf 'base\n' >"$work/autosave-off.txt"
cp "$work/autosave-off.txt" "$work/autosave-off-expected.txt"
run_case autosave-off "$work/autosave-off.txt" "$work/autosave-off-expected.txt" "$here/../tests/smoke/autosave-off.script"
printf 'base\n' >"$work/autosave-conflict.txt"
printf 'theirs\n' >"$work/autosave-conflict-expected.txt"
config=$'[files]\nautosave = true\n' run_case autosave-conflict "$work/autosave-conflict.txt" "$work/autosave-conflict-expected.txt" "$here/../tests/smoke/autosave-conflict.script"
printf 'base\n' >"$work/autosave-deleted.txt"
printf 'mine base\n' >"$work/autosave-deleted-expected.txt"
config=$'[files]\nautosave = true\n' run_case autosave-deleted "$work/autosave-deleted.txt" "$work/autosave-deleted-expected.txt" "$here/../tests/smoke/autosave-deleted.script"
cp "$fixtures/shift_jis-lf.txt" "$work/autosave-unrepresentable.txt"
config=$'[files]\nautosave = true\n' run_case autosave-unrepresentable "$work/autosave-unrepresentable.txt" "$fixtures/shift_jis-lf.txt" "$here/../tests/smoke/autosave-unrepresentable.script"
# One process per installation (plan increment 8f, R-047, AC-047): later
# launches open their files in the window used last of the running one and end.
# A file has one tab, whatever its spelling, and keeps its edits.
printf 'base\n' >"$work/second-launch.txt"
printf 'mine base\n' >"$work/second-launch-expected.txt"
printf 'other\n' >"$work/second-launch-other.txt"
printf 'third\n' >"$work/second-launch-third.txt"
second_launches() {
  local spelling
  case $compositor in
    Windows)
      spelling=$(cygpath -m "$work/second-launch.txt")
      spelling=${spelling^^}
      ;;
    *)
      ln -s "$work" "$work/link"
      spelling=$work/link/second-launch.txt
      ;;
  esac
  wait_for_signal "$1" ready
  launch_again 0 "$spelling"
  launch_again 1 "$work"
  if ! grep -q 'cannot open' "$work/again.log"; then
    echo "smoke: FAIL: a launch with a folder does not say why it failed" >&2
    exit 1
  fi
  launch_again 0 "$work/second-launch-other.txt"
  wait_for_signal "$1" opened
  launch_again 0 "$work/second-launch-new.txt"
  wait_for_signal "$1" new
  launch_again 0 "$work/second-launch-other.txt"
  launch_again 0
  launch_again 0 "$work/second-launch-third.txt"
}
launches=second_launches run_case second-launch "$work/second-launch.txt" "$work/second-launch-expected.txt" "$here/../tests/smoke/second-launch.script"
if [[ $(cat "$work/second-launch-other.txt") != other || -e $work/second-launch-new.txt ]]; then
  echo "smoke: FAIL (second-launch): a file changed that was not saved" >&2
  exit 1
fi

# The window that the user turns to is the one used last. X11 only: there the
# suite can give a window the focus, as a window manager does.
if [[ $compositor == X11 ]]; then
  printf 'first\n' >"$work/launch-focus.txt"
  cp "$work/launch-focus.txt" "$work/launch-focus-expected.txt"
  focus_first() {
    wait_for_signal "$1" ready
    xdotool search --name '^launch-focus\.txt - pleat$' windowfocus --sync
    launch_again 0 "$work/second-launch-other.txt"
  }
  launches=focus_first run_case launch-focus "$work/launch-focus.txt" "$work/launch-focus-expected.txt" "$here/../tests/smoke/launch-focus.script"
fi

# Nor is a Compare window the one used last after a document in it closed.
printf 'base\n' >"$work/launch-compare.txt"
printf 'mine base\n' >"$work/launch-compare-expected.txt"
launch_beside() {
  wait_for_signal "$1" ready
  launch_again 0 "$work/second-launch-other.txt"
}
launches=launch_beside run_case launch-compare "$work/launch-compare.txt" "$work/launch-compare-expected.txt" "$here/../tests/smoke/launch-compare.script"

# Edits of a crash are not recovered into a second buffer of a file that
# another window has open.
printf 'first\n' >"$work/recover-open.txt"
cp "$work/recover-open.txt" "$work/recover-open-expected.txt"
printf 'crashed\n' >"$work/recover-crashed.txt"
crash_run recover-open-crash "$work/recovery-open" "$work/recover-crashed.txt" 'type edited \nwait-for-checkpoint\ncrash\n'
open_crashed() {
  wait_for_signal "$1" ready
  launch_again 0 "$work/recover-crashed.txt"
}
launches=open_crashed store=$work/recovery-open run_case recover-open "$work/recover-open.txt" "$work/recover-open-expected.txt" "$here/../tests/smoke/recover-open.script"

# Nor does autosave write a file that another window has open. Two new files
# become one when a link replaces the empty folder of the second. Linux only:
# a link needs a privilege on Windows, and the check is the same there.
if [[ $compositor != Windows ]]; then
  mkdir "$work/elsewhere-one" "$work/elsewhere-two"
  printf 'theirs\n' >"$work/autosave-open-elsewhere-expected.txt"
  link_folders() {
    wait_for_signal "$1" ready
    launch_again 0 "$work/elsewhere-two/new.txt"
    rmdir "$work/elsewhere-two"
    ln -s elsewhere-one "$work/elsewhere-two"
    wait_for_signal "$1" refused
    if [[ -e $work/elsewhere-one/new.txt ]]; then
      echo "smoke: FAIL: autosave wrote a file that two windows have open" >&2
      exit 1
    fi
    cp "$work/autosave-open-elsewhere-expected.txt" "$work/elsewhere-one/new.txt"
  }
  config=$'[files]\nautosave = true\n' launches=link_folders run_case autosave-open-elsewhere "$work/elsewhere-one/new.txt" "$work/autosave-open-elsewhere-expected.txt" "$here/../tests/smoke/autosave-open-elsewhere.script"
fi

program=$(basename "$binary")

# The configuration (plan increment 12a, R-026, AC-026): cases above set the
# reload prompt, autosave and the recovery cap in the file. The undo budget holds
# for the first document and for one that takes its place.
awk 'BEGIN { for (i = 0; i < 300000; i++) printf "words\n" }' >"$work/config-undo.txt"
printf 'Y' >"$work/config-undo-expected.txt"
awk '$2 == "@LONG@" { printf "write-file "; for (i = 0; i < 300000; i++) printf "words\\x0a"; print ""; next } 1' \
  "$here/../tests/smoke/config-undo.script" >"$work/config-undo.steps"
config='editor.undo_budget = 1' run_case config-undo "$work/config-undo.txt" "$work/config-undo-expected.txt" "$work/config-undo.steps"
# A flag wins over the file, which is next to the program here.
install_copy "$work/installed-config"
printf 'original text\n' >"$work/config-flag.txt"
printf 'theirs\n' >"$work/config-flag-expected.txt"
binary=$work/installed-config/$program beside=yes config=$'[files]\nreload = "auto"\nautosave = true\n' \
  flags='--set files.autosave=false --set files.reload=prompt' \
  run_case config-flag "$work/config-flag.txt" "$work/config-flag-expected.txt" "$here/../tests/smoke/external-prompt.script"
printf 'original text\n' >"$work/config-beside.txt"
printf 'theirs\n' >"$work/config-beside-expected.txt"
binary=$work/installed-config/$program beside=yes config=$'[files]\nreload = "prompt"\n' \
  run_case config-beside "$work/config-beside.txt" "$work/config-beside-expected.txt" "$here/../tests/smoke/external-prompt.script"
# A key that Pleat does not know gives a warning, and the others hold.
printf 'original text\n' >"$work/config-unknown.txt"
printf 'theirs\n' >"$work/config-unknown-expected.txt"
config=$'[files]\nreload = "prompt"\nautosav = true\n' run_case config-unknown "$work/config-unknown.txt" "$work/config-unknown-expected.txt" "$here/../tests/smoke/config-unknown.script"
# With a wrong value no setting of the file holds, and Pleat works.
printf 'original text\n' >"$work/config-broken.txt"
printf 'Xtheirs\n' >"$work/config-broken-expected.txt"
config=$'[files]\nreload = "prompt"\nautosave = 1\n' run_case config-broken "$work/config-broken.txt" "$work/config-broken-expected.txt" "$here/../tests/smoke/config-broken.script"
# A saved file applies while Pleat runs. Usage, with $settings of run_case:
# save_settings <text>. The file is replaced, as most editors do.
save_settings() {
  printf '%s\n' "$1" >"$settings.before"
  cp "$settings.before" "$settings.new"
  mv "$settings.new" "$settings"
}
printf 'original\n' >"$work/config-reload.txt"
printf 'last\n' >"$work/config-reload-expected.txt"
change_settings() {
  wait_for_signal "$1" 'prompt and autosave'
  save_settings $'[files]\nautosave = true\nautosave_delay = 1\nreload = "prompt"'
  wait_for_signal "$1" broken
  save_settings $'[files]\nautosave = 1'
  wait_for_signal "$1" gone
  rm "$settings"
  wait_for_signal "$1" good
  save_settings ''
  wait_for_signal "$1" cap
  save_settings 'recovery.cap = 1'
}
config=$'[files]\nautosave = true\nautosave_delay = 3600' table=no launches=change_settings run_case config-reload "$work/config-reload.txt" "$work/config-reload-expected.txt" "$here/../tests/smoke/config-reload.script"
awk 'BEGIN { for (i = 0; i < 300000; i++) printf "words\n" }' >"$work/config-undo-reload.txt"
printf 'Y' >"$work/config-undo-reload-expected.txt"
shrink_undo() {
  wait_for_signal "$1" smaller
  save_settings 'editor.undo_budget = 1'
}
table=no launches=shrink_undo run_case config-undo-reload "$work/config-undo-reload.txt" "$work/config-undo-reload-expected.txt" "$here/../tests/smoke/config-undo-reload.script"
printf 'one\ntwo\n' >"$work/plugin-panel-disabled.txt"
cp "$work/plugin-panel-disabled.txt" "$work/plugin-panel-disabled-expected.txt"
disable_plugin() {
  local good
  good=$(<"$settings")
  wait_for_signal "$1" disabled
  save_settings "${good/eager/disabled}"
}
launches=disable_plugin mode=eager plugin=lines.wasm grants=document.read,ui.render run_case plugin-panel-disabled "$work/plugin-panel-disabled.txt" "$work/plugin-panel-disabled-expected.txt" "$here/../tests/smoke/plugin-panel-disabled.script"
printf 'abc\n' >"$work/plugin-revoked.txt"
cp "$work/plugin-revoked.txt" "$work/plugin-revoked-expected.txt"
change_plugin() {
  local good revoked
  good=$(<"$settings")
  revoked=${good/\"document.edit\", /}
  wait_for_signal "$1" revoked
  save_settings "$revoked"
  wait_for_signal "$1" granted
  save_settings "$good"
  wait_for_signal "$1" disabled
  save_settings "${good/lazy/disabled}"
  wait_for_signal "$1" enabled
  save_settings "$good"
}
launches=change_plugin run_case plugin-revoked "$work/plugin-revoked.txt" "$work/plugin-revoked-expected.txt" "$here/../tests/smoke/plugin-revoked.script"
# The palette (plan increment 12d1, R-030) lists the commands of a plugin that
# has not started and the transform of one that has.
printf 'abc\n' >"$work/palette.txt"
printf 'Xabc\n' >"$work/palette-expected.txt"
mkdir "$work/plugins-palette"
cp "$(dirname "$binary")/pictures.wasm" "$work/plugins-palette/"
stop_plugins() {
  local good
  good=$(<"$settings")
  wait_for_signal "$1" revoked
  # Of the last table only.
  save_settings "${good%\"document.edit\"*}${good##*\"document.edit\", }"
  wait_for_signal "$1" disabled
  save_settings "${good/lazy/disabled}"
}
launches=stop_plugins config=$(
  plugin_table pictures.wasm "$(plugin_digest "$(dirname "$binary")" pictures.wasm)" document.read,document.edit,commands.register,ui.render
  printf 'mode = "eager"\n'
) run_case palette "$work/palette.txt" "$work/palette-expected.txt" "$here/../tests/smoke/palette.script"
# Shortcuts of the user and of two plugins that want the same one (plan
# increment 12d2, R-030), while pleat.toml changes.
printf 'abc\n' >"$work/shortcuts.txt"
cp "$work/shortcuts.txt" "$work/shortcuts-expected.txt"
mkdir "$work/plugins-shortcuts"
cp "$(dirname "$binary")/pictures.wasm" "$work/plugins-shortcuts/"
change_shortcuts() {
  local good keys
  good=$(<"$settings")
  keys=$'[keys]\n"ctrl+shift+u" = "example.upper.run"\n"ctrl+shift+r" = "example.pictures.reverse"\n"f2" = "pleat.palette"\n"ctrl+s" = ""'
  wait_for_signal "$1" chosen
  save_settings "$good"$'\n'"$keys"
  wait_for_signal "$1" broken
  save_settings $'[keys]\n"ctrl+" = "pleat.save"'
  wait_for_signal "$1" disabled
  # Of the first table only.
  save_settings "${good/eager/disabled}"
}
launches=change_shortcuts mode=eager config=$(
  plugin_table pictures.wasm "$(plugin_digest "$(dirname "$binary")" pictures.wasm)" document.read,document.edit,commands.register,ui.render
  printf 'mode = "eager"\n'
) run_case shortcuts "$work/shortcuts.txt" "$work/shortcuts-expected.txt" "$here/../tests/smoke/shortcuts.script"
# Several documents in one window (plan increment 12f2, R-028).
printf 'text\n' >"$work/tabs.txt"
printf '1text\n' >"$work/tabs-expected.txt"
printf 'other\n' >"$work/tabs-other.txt"
seq 200 >"$work/tabs-long.txt"
run_case tabs "$work/tabs.txt" "$work/tabs-expected.txt" "$here/../tests/smoke/tabs.script"
if [[ $(<"$work/tabs-other.txt") != other ]]; then
  echo "smoke: FAIL (tabs): the edits of the other tab were saved" >&2
  exit 1
fi
# A file takes the place of an untitled document that nobody has typed in.
printf 'compositor %s\nexpect-tabs [untitled]\nopen %s\nexpect-tabs [tabs-other.txt]\nexpect-start other\nquit\n' \
  "$compositor" "$(native_path "$work/tabs-other.txt")" >"$work/tabs-untitled.script"
quit_run "$work/tabs-untitled.script" "$work/recovery-tabs-untitled"
check_closed "$work/recovery-tabs-untitled" tabs-untitled
# The dialog for unsaved edits (12h1, R-011).
printf 'text\n' >"$work/dialog.txt"
printf '14text\n' >"$work/dialog-expected.txt"
printf 'two\n' >"$work/dialog-two.txt"
printf 'three\n' >"$work/dialog-three.txt"
run_case dialog "$work/dialog.txt" "$work/dialog-expected.txt" "$here/../tests/smoke/dialog.script"
if [[ $(<"$work/dialog-two.txt") != 23two || $(<"$work/dialog-three.txt") != three ]]; then
  echo "smoke: FAIL (dialog): an answer did not do what it says" >&2
  exit 1
fi
check_closed "$work/recovery-dialog" dialog
# A document without a name asks for one: a cancel closes nothing, and a file
# that is chosen after another document showed closes nothing either.
printf 'other\n' >"$work/dialog-other.txt"
asks="expect-dialog Save the edits of untitled? | [Save] | Don't save | Cancel"
cat >"$work/dialog-untitled.script" <<EOF
compositor $compositor
type x
key ctrl-w
$asks
key enter
cancel-file
wait-for-status Not closed: untitled is not saved
expect-tabs [untitled *]
open $(native_path "$work/dialog-other.txt")
type y
close-window
$asks
key enter
key ctrl-tab
choose-file $(native_path "$work/dialog-late.txt")
wait 500
expect-no-dialog
expect-tabs dialog-late.txt | [dialog-other.txt *]
key ctrl-w
click-answer 1
expect-tabs [dialog-late.txt]
close-window
expect-closed
EOF
quit_run "$work/dialog-untitled.script" "$work/recovery-dialog-untitled"
cat >"$work/dialog-save-as.script" <<EOF
compositor $compositor
type x
close-window
$asks
key enter
choose-file $(native_path "$work/dialog-named.txt")
expect-closed
EOF
quit_run "$work/dialog-save-as.script" "$work/recovery-dialog-save-as"
# A second close while the first one waits for the file asks for itself.
cat >"$work/dialog-again.script" <<EOF
compositor $compositor
type x
close-window
key enter
close-window
$asks
choose-file $(native_path "$work/dialog-again.txt")
wait 500
$asks
key enter
expect-closed
EOF
quit_run "$work/dialog-again.script" "$work/recovery-dialog-again"
if [[ $(<"$work/dialog-late.txt") != x || $(<"$work/dialog-named.txt") != x || $(<"$work/dialog-other.txt") != other ]]; then
  echo "smoke: FAIL (dialog-untitled): a Save As from the dialog did not save" >&2
  exit 1
fi
check_closed "$work/recovery-dialog-untitled" dialog-untitled
check_closed "$work/recovery-dialog-save-as" dialog-save-as
# The close button. Weston has none that a program could press.
if [[ $compositor != Wayland ]]; then
  printf 'text\n' >"$work/dialog-close.txt"
  printf '1text\n' >"$work/dialog-close-expected.txt"
  press_close() {
    if [[ $compositor == Windows ]]; then
      powershell.exe -NoProfile -Command \
        "if (-not (Get-Process pleat | Where-Object MainWindowTitle -eq 'dialog-close.txt - pleat').CloseMainWindow()) { exit 1 }"
    else
      python3 "$here/close-window.py" 'dialog-close.txt - pleat'
    fi
  }
  close_twice() {
    wait_for_signal "$1" ready
    press_close || return 1
    # The script goes on when it sees this.
    printf 'theirs\n' >"$work/dialog-close.txt"
    wait_for_signal "$1" saved
    press_close
  }
  launches=close_twice run_case dialog-close "$work/dialog-close.txt" "$work/dialog-close-expected.txt" "$here/../tests/smoke/dialog-close.script"
fi
for name in one two three; do printf '%s\n' "$name" >"$work/tabs-crash-$name.txt"; done
crash_run tabs-crash "$work/recovery-tabs" "$work/tabs-crash-one.txt" 'type edited \nopen tabs-crash-two.txt\ntype edited \nopen tabs-crash-three.txt\nkey ctrl-\\\ntype edited \nexpect-tabs tabs-crash-one.txt * | (tabs-crash-two.txt *) || [tabs-crash-three.txt *]\nwait 6000\ncrash\n'
printf 'text\n' >"$work/banner-discard.txt"
for number in 1 2 3; do
  crash_run "banner-crash-$number" "$work/recovery-banner-discard" "$work/banner-discard.txt" 'type edited \nwait-for-checkpoint\ncrash\n'
done
cp "$work/banner-discard.txt" "$work/banner-discard-expected.txt"
store=$work/recovery-banner-discard run_case banner-discard "$work/banner-discard.txt" "$work/banner-discard-expected.txt" "$here/../tests/smoke/banner-discard.script"
printf 'text\n' >"$work/tabs-recover.txt"
cp "$work/tabs-recover.txt" "$work/tabs-recover-expected.txt"
store=$work/recovery-tabs run_case tabs-recover "$work/tabs-recover.txt" "$work/tabs-recover-expected.txt" "$here/../tests/smoke/tabs-recover.script"
for name in one two three; do
  if [[ $(<"$work/tabs-crash-$name.txt") != "edited $name" ]]; then
    echo "smoke: FAIL (tabs-recover): the edits of tab $name are lost" >&2
    exit 1
  fi
done
mkdir -p "$work/list-one-in-a-folder-with-a-name-that-fills-the-line" "$work/list-two"
for number in 1 2 3 4 5; do printf '%s\n' "$number" >"$work/list-$number.txt"; done
printf 'text\n' >"$work/list.txt"
printf '12text\n' >"$work/list-expected.txt"
printf 'one\n' >"$work/list-one-in-a-folder-with-a-name-that-fills-the-line/same.txt"
printf 'two\n' >"$work/list-two/same.txt"
run_case document-list "$work/list.txt" "$work/list-expected.txt" "$here/../tests/smoke/document-list.script"
printf 'ab\r\n\303\251cd' >"$work/status-line.txt"
printf 'ab\r\n\303\251cd1\r\n' >"$work/status-line-expected.txt"
printf 'a\nb\r\n' >"$work/status-line-lf.txt"
printf 'one' >"$work/status-line-one.txt"
run_case status-line "$work/status-line.txt" "$work/status-line-expected.txt" "$here/../tests/smoke/status-line.script"
printf 'mine\n' >"$work/tabs-hidden.txt"
printf 'theirs\n' >"$work/tabs-hidden-expected.txt"
printf '1\n2\n3\n' >"$work/tabs-hidden-other.txt"
change_hidden() {
  wait_for_signal "$1" shown
  printf 'theirs\n' >"$work/tabs-hidden.txt"
}
launches=change_hidden mode=eager plugin=lines.wasm grants=document.read,ui.render run_case tabs-hidden "$work/tabs-hidden.txt" "$work/tabs-hidden-expected.txt" "$here/../tests/smoke/tabs-hidden.script"
# Panes side by side (12g2, R-028).
printf 'text\n' >"$work/panes.txt"
printf 'text\n12' >"$work/panes-expected.txt"
printf '1\n2\n3\n' >"$work/panes-other.txt"
printf 'third\n' >"$work/panes-third.txt"
mode=eager plugin=lines.wasm grants=document.read,ui.render run_case panes "$work/panes.txt" "$work/panes-expected.txt" "$here/../tests/smoke/panes.script"
printf 'text\n' >"$work/panes-narrow.txt"
cp "$work/panes-narrow.txt" "$work/panes-narrow-expected.txt"
for name in two three four; do printf '%s\n' "$name" >"$work/panes-narrow-$name.txt"; done
run_case panes-narrow "$work/panes-narrow.txt" "$work/panes-narrow-expected.txt" "$here/../tests/smoke/panes-narrow.script"
printf 'mine\n' >"$work/panes-reload.txt"
printf 'theirs\n' >"$work/panes-reload-expected.txt"
printf '1\n2\n3\n' >"$work/panes-reload-other.txt"
change_unfocused() {
  wait_for_signal "$1" shown
  printf 'theirs\n' >"$work/panes-reload.txt"
}
launches=change_unfocused mode=eager plugin=lines.wasm grants=document.read,ui.render run_case panes-reload "$work/panes-reload.txt" "$work/panes-reload-expected.txt" "$here/../tests/smoke/panes-reload.script"
# The banners of a document (12h2, R-011).
printf 'text\n' >"$work/banner-panes.txt"
printf 'mine text\n' >"$work/banner-panes-expected.txt"
printf 'other\n' >"$work/banner-panes-other.txt"
change_both() {
  wait_for_signal "$1" edited
  printf 'theirs\n' >"$work/banner-panes.txt"
  printf 'theirs\n' >"$work/banner-panes-other.txt"
}
launches=change_both run_case banner-panes "$work/banner-panes.txt" "$work/banner-panes-expected.txt" "$here/../tests/smoke/banner-panes.script"
if [[ $(<"$work/banner-panes-other.txt") != theirs ]]; then
  echo "smoke: FAIL (banner-panes): the other file was overwritten" >&2
  exit 1
fi
# Themes (plan increment 12e1, R-031): the ones of Pleat and a file, which
# changes while pleat runs.
printf 'text\n' >"$work/theme.txt"
printf '12text\n' >"$work/theme-expected.txt"
change_theme() {
  local main=$settings settings
  local own=$work/themes/dusk.toml
  wait_for_signal "$1" light
  settings=$main save_settings $'[ui]\ntheme = "pleat-light"'
  wait_for_signal "$1" own
  mkdir -p "$work/themes"
  settings=$own save_settings $'appearance = "dark"\n[tokens]\nbackground = "#010203"'
  settings=$main save_settings $'[ui]\ntheme = "dusk"'
  wait_for_signal "$1" saved
  settings=$own save_settings $'appearance = "light"\n[tokens]\nbackground = "#040506"'
  wait_for_signal "$1" broken
  settings=$own save_settings $'appearance = "light"\n[tokens]\nbackground = "blue"'
  wait_for_signal "$1" missing
  settings=$main save_settings $'[ui]\ntheme = "nowhere"'
  wait_for_signal "$1" dark
  settings=$main save_settings ''
}
table=no launches=change_theme run_case theme "$work/theme.txt" "$work/theme-expected.txt" "$here/../tests/smoke/theme.script"
# The theme of a plugin, and the styles of its panel (12e2, R-031).
printf 'plain\nthe end\n' >"$work/theme-plugin.txt"
cp "$work/theme-plugin.txt" "$work/theme-plugin-expected.txt"
change_plugin_theme() {
  local first
  first=$(<"$settings")
  wait_for_signal "$1" light
  save_settings "${first/example.pictures.dusk/pleat-light}"
  wait_for_signal "$1" own
  settings=$work/themes/own.toml save_settings $'appearance = "dark"\n[tokens]\n"example.pictures.end" = "#010203"'
  save_settings "${first/example.pictures.dusk/own}"
  wait_for_signal "$1" 'own token'
  settings=$work/themes/own.toml save_settings $'appearance = "dark"\n[tokens]\n"example.pictures.end" = "#040506"'
  wait_for_signal "$1" back
  save_settings "$first"
  wait_for_signal "$1" disabled
  save_settings "${first/eager/disabled}"
}
config=$'[ui]\ntheme = "example.pictures.dusk"\n' mode=eager launches=change_plugin_theme plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case theme-plugin "$work/theme-plugin.txt" "$work/theme-plugin-expected.txt" "$here/../tests/smoke/theme-plugin.script"
rm -r "$work/themes"
printf 'abc\n' >"$work/plugin-replaced.txt"
cp "$work/plugin-replaced.txt" "$work/plugin-replaced-expected.txt"
# Windows lets nobody write to a loaded library, but it can get another name.
replace_plugin() {
  local file=$work/plugins-plugin-replaced/$native
  wait_for_signal "$1" replaced
  mv "$file" "$file.old"
  cp "$(dirname "$binary")/uppercase.wasm" "$file"
  wait_for_signal "$1" back
  rm "$file"
  mv "$file.old" "$file"
}
mode=eager launches=replace_plugin plugin=$native trusted=true run_case plugin-replaced "$work/plugin-replaced.txt" "$work/plugin-replaced-expected.txt" "$here/../tests/smoke/plugin-replaced.script"
# A plugin that is a link, which then leads elsewhere. Linux only: a link needs a
# right on Windows.
if [[ $compositor != Windows ]]; then
  mkdir "$work/plugins-plugin-linked" "$work/linked-one" "$work/linked-two"
  printf 'abc\n' >"$work/plugin-linked.txt"
  cp "$work/plugin-linked.txt" "$work/plugin-linked-expected.txt"
  cp "$(dirname "$binary")/uppercase.wasm" "$work/linked-one/"
  cp "$(dirname "$binary")/lines.wasm" "$work/linked-two/uppercase.wasm"
  ln -s "$work/linked-one/uppercase.wasm" "$work/plugins-plugin-linked/uppercase.wasm"
  link_plugin() {
    local link=$work/plugins-plugin-linked/uppercase.wasm
    wait_for_signal "$1" elsewhere
    ln -sfn "$work/linked-two/uppercase.wasm" "$link"
    wait_for_signal "$1" back
    cp "$work/linked-one/uppercase.wasm" "$work/linked-two/uppercase.wasm"
  }
  launches=link_plugin run_case plugin-linked "$work/plugin-linked.txt" "$work/plugin-linked-expected.txt" "$here/../tests/smoke/plugin-linked.script"
fi
# The settings of the plugin, in a file next to pleat.toml, whose folder is new.
printf 'Abc\n' >"$work/plugin-settings.txt"
cp "$work/plugin-settings.txt" "$work/plugin-settings-expected.txt"
configure_plugin() {
  local settings=$work/config/plugins/example.upper.toml
  wait_for_signal "$1" lower
  mkdir -p "$work/config/plugins"
  save_settings 'lower = true'
  wait_for_signal "$1" broken
  save_settings $'lower = false\nother = inf'
  wait_for_signal "$1" 'another folder'
  mkdir "$work/config/new"
  cp "$work/config/plugins/example.upper.toml" "$work/config/new/"
  mv "$work/config/plugins" "$work/config/old"
  mv "$work/config/new" "$work/config/plugins"
  wait_for_signal "$1" upper
  save_settings ''
}
launches=configure_plugin plugin=sdk.wasm run_case plugin-settings "$work/plugin-settings.txt" "$work/plugin-settings-expected.txt" "$here/../tests/smoke/plugin-settings.script"
rm -r "$work/config"
# The session (plan increment 12i2, R-029, AC-029). The first run leaves the
# window that the second one finds.
mkdir "$work/session"
for name in one two three four; do
  for i in $(seq -w 1 200); do printf '%s %s\n' "$name" "$i"; done >"$work/session/$name.txt"
done
cp "$work/session/one.txt" "$work/session-expected.txt"
session_case() {
  local name=$1
  session=$work/session/$name.toml run_case "$2" "$work/session/one.txt" "$work/session-expected.txt" "$here/../tests/smoke/$2.script"
}
session_case window session-save
alone=yes session_case window session-restore
# The file of a launch gets a tab beside the ones of the session, and a crash
# offers its edits in the tab of their file.
alone=yes session_case window session-crash-prepare
session=$work/session/window.toml crash_run session-crash "$work/recovery-session" "$work/session/four.txt" \
  'expect-tabs one.txt | two.txt | [four.txt] || (three.txt)\ntype edited \nkey ctrl-shift-tab\nexpect-tabs one.txt | [two.txt] | four.txt * || (three.txt)\nwait 6000\ncrash\n'
alone=yes store=$work/recovery-session session_case window session-recover
# In safe mode nothing comes back, and the file stays.
cp "$work/session/window.toml" "$work/session/window-before.toml"
safe=yes session_case window session-safe-mode
if ! cmp "$work/session/window-before.toml" "$work/session/window.toml"; then
  echo "smoke: FAIL (session-safe-mode): safe mode wrote the session" >&2
  exit 1
fi
# A file that is gone.
rm "$work/session/two.txt"
alone=yes session_case window session-missing
if [[ -e $work/session/two.txt ]]; then
  echo "smoke: FAIL (session-missing): pleat wrote a file that was gone" >&2
  exit 1
fi
# Two windows, when the user signs out.
printf 'two\n' >"$work/session/two.txt"
open_second() {
  wait_for_signal "$1" ready
  launch_again 0 "$work/session/three.txt"
}
launches=open_second session_case windows session-windows
alone=yes session_case windows session-windows-restore
# The folders of a window come back with it (plan increment 12n1, R-028).
mkdir -p "$work/session/notes" "$work/session/src"
session_case folders folders
rm -r "$work/session/src"
alone=yes session_case folders folders-restore
if ! grep -q 'opened = true' "$work/session/folders.toml"; then
  echo "smoke: FAIL (folders-restore): the session has no folder" >&2
  exit 1
fi
# A provider of workspaces names folders (plan increment 12n2, R-016). `gone` is
# not there.
mkdir -p "$work/session/src" "$work/session/shared" "$work/config/plugins"
{
  printf "roots = '''\n"
  for folder in notes shared gone; do
    native_path "$work/session/$folder"
  done
  printf "'''\n"
} >"$work/config/plugins/example.spaces.toml"
workspace_case() {
  local script
  script=$(<"$here/../tests/smoke/$1.script")
  script=${script//@PLUGIN@/The plugin example.spaces names folders that you have not opened before. Show them?}
  script=${script//@NOTES@/"$(native_path "$work/session/notes")"}
  script=${script//@SHARED@/"$(native_path "$work/session/shared")"}
  script=${script//@GONE@/"$(native_path "$work/session/gone")"}
  printf '%s\n' "$script" >"$work/$1.steps"
  mode=eager plugin=spaces.wasm grants=workspace.read,workspace.write,ui.render folders=$work/session/known.toml \
    session=$work/session/workspace.toml run_case "$1" "$work/session/one.txt" "$work/session-expected.txt" "$work/$1.steps"
}
# Before the answer, Pleat does not touch a folder that the user does not know.
# Git for Windows has another program of this name.
if [[ $compositor != Windows ]] && command -v strace >/dev/null; then
  trace=$work/session/trace workspace_case workspace-untouched
  rm -f "$work/session/known.toml" "$work/session/workspace.toml"
  # The start of Pleat names the file too.
  if ! grep -v execve "$work/session/trace" | grep -F "$work/session/one.txt\"" >/dev/null; then
    echo "smoke: FAIL (workspace-untouched): the trace has no files" >&2
    exit 1
  fi
  if grep -E "$work/session/(notes|shared|gone)[/\"]" "$work/session/trace"; then
    echo "smoke: FAIL (workspace-untouched): pleat looked at a folder before the answer" >&2
    exit 1
  fi
else
  echo "smoke: skipped (workspace-untouched): no strace for this system"
fi
workspace_case workspace-open
alone=yes workspace_case workspace-again
# The bundled plugin workspace keeps workspaces after Pleat closes (plan
# increment 13c, R-016).
for name in workspace-keep workspace-kept; do
  mode=eager plugin=workspace.wasm grants=workspace.read,workspace.write,storage.private \
    folders=$work/session/kept.toml data=$work/session/data \
    run_case "$name" "$work/session/one.txt" "$work/session-expected.txt" "$here/../tests/smoke/$name.script"
done
if ! grep -q '^{"workspace.1":\["Mine",' "$work/session/data/plugin-pleat.workspace.json"; then
  echo "smoke: FAIL (workspace-kept): the file of the plugin has no workspace" >&2
  exit 1
fi
# The bundled plugin file-explorer opens files of two folders, and the window comes
# back after a restart (plan increment 13d, AC-028).
mkdir -p "$work/explorer/notes/deep" "$work/explorer/src"
printf 'start\n' >"$work/explorer/start.txt"
printf 'a\n' >"$work/explorer/notes/a.txt"
printf 'b\n' >"$work/explorer/notes/b.txt"
printf 'deep\n' >"$work/explorer/notes/deep/c.txt"
printf 'source\n' >"$work/explorer/src/main.txt"
for name in explorer-open explorer-again; do
  launch_alone=
  [[ $name == explorer-open ]] || launch_alone=yes
  alone=$launch_alone mode=eager plugin=file-explorer.wasm grants=workspace.read,ui.render,jobs.spawn,events.subscribe \
    folders=$work/explorer/known.toml session=$work/explorer/session.toml \
    run_case "$name" "$work/explorer/start.txt" "$work/explorer/start.txt" "$here/../tests/smoke/$name.script"
done
# A link takes the place of a folder while Pleat is closed: no plugin reads its
# target until the user opens the folder again. A link needs a privilege on Windows.
if [[ $compositor != Windows ]]; then
  mkdir "$work/explorer/private"
  printf 'private\n' >"$work/explorer/private/secret.txt"
  mv "$work/explorer/notes" "$work/explorer/old"
  ln -s private "$work/explorer/notes"
  alone=yes mode=eager plugin=file-explorer.wasm grants=workspace.read,ui.render,jobs.spawn,events.subscribe \
    folders=$work/explorer/known.toml session=$work/explorer/session.toml \
    run_case explorer-elsewhere "$work/explorer/start.txt" "$work/explorer/start.txt" "$here/../tests/smoke/explorer-elsewhere.script"
fi
rm -r "$work/config"
# A session that names a file twice, once with another spelling, has one tab for it.
{
  printf 'version = 1\n[[windows]]\nbounds = [0, 0, 900, 650]\n'
  printf '[[windows.panes]]\nshown = 0\n'
  printf "[[windows.panes.tabs]]\npath = '%s'\n" "$(native_path "$work/session/one.txt")" \
    "$(native_path "$work/session/four.txt")"
  printf '[[windows.panes]]\nshown = 1\n'
  printf "[[windows.panes.tabs]]\npath = '%s'\n" "$(native_path "$work/session")/../session/one.txt" \
    "$(native_path "$work/session/three.txt")" "$(native_path "$work/session/three.txt")"
} >"$work/session/twice.toml"
alone=yes session_case twice session-twice
# A launch with a file of the session shows its tab, and reads no other file.
{
  printf 'version = 1\n[[windows]]\nbounds = [0, 0, 900, 650]\n[[windows.panes]]\nshown = 1\n'
  printf "[[windows.panes.tabs]]\npath = '%s'\ncaret = 4\n" "$(native_path "$work/session/one.txt")"
  printf "[[windows.panes.tabs]]\npath = '%s'\n" "$(native_path "$work/session/four.txt")"
} >"$work/session/launch.toml"
cp "$work/session/launch.toml" "$work/session/launch-new.toml"
session_case launch session-launch
# So does one whose file has no tab yet.
opens=$work/session/three.txt session_case launch-new session-launch-new
cp "$work/session/launch.toml" "$work/session/launch-absent.toml"
opens=$work/session/five.txt session_case launch-absent session-launch-absent
if [[ $(cat "$work/session/five.txt") != new ]]; then
  echo "smoke: FAIL (session-launch-absent): the new file is not there" >&2
  exit 1
fi
# 100 tabs of 1 MB: only the shown one is read.
mkdir "$work/session/many"
head -c 1000000 /dev/zero | tr '\0' 'x' >"$work/session/x.txt"
{
  printf 'version = 1\n[[windows]]\nbounds = [0, 0, 900, 650]\n[[windows.panes]]\nshown = 49\n'
  for i in $(seq 1 100); do
    { printf 'file %s ' "$i" && cat "$work/session/x.txt"; } >"$work/session/many/$i.txt"
    printf "[[windows.panes.tabs]]\npath = '%s'\n" "$(native_path "$work/session/many/$i.txt")"
  done
} >"$work/session/many.toml"
alone=yes session_case many session-many
rm -r "$work/session"
# A wrong flag opens no window.
for flag in files.autosave=1 files.autosave ''; do
  status=0
  timeout 60 "$binary" --set ${flag:+"$flag"} >"$work/flag.log" 2>&1 || status=$?
  if [[ $status != 2 ]] || ! grep -q '^usage: pleat ' "$work/flag.log"; then
    cat "$work/flag.log"
    echo "smoke: FAIL: --set $flag ended with status $status" >&2
    exit 1
  fi
done

# A read-only installation (R-001): a second launch works, and nothing is
# written to the folder. Root ignores the mode, but not the comparison.
install_copy "$work/installed-read-only"
read_only "$work/installed-read-only"
ls -lA "$work/installed-read-only" >"$work/installed-before"
printf 'base\n' >"$work/read-only-installation.txt"
cp "$work/read-only-installation.txt" "$work/read-only-installation-expected.txt"
open_other() {
  wait_for_signal "$1" ready
  launch_again 0 "$work/second-launch-other.txt"
}
binary=$work/installed-read-only/$program launches=open_other run_case read-only-installation "$work/read-only-installation.txt" "$work/read-only-installation-expected.txt" "$here/../tests/smoke/read-only-installation.script"
ls -lA "$work/installed-read-only" >"$work/installed-after"
if ! diff "$work/installed-before" "$work/installed-after"; then
  echo "smoke: FAIL (read-only-installation): the installation folder changed" >&2
  exit 1
fi
writable "$work/installed-read-only"

# A sample plugin made for another plugin API is refused from its manifest
# (plan increment 9a, R-020): the text stays, and the window says why. The
# new version has the same length, so the module stays whole.
install_copy "$work/installed-other-api"
LC_ALL=C sed 's/"api": "0\.4"/"api": "0.9"/' "$(dirname "$binary")/uppercase.wasm" >"$work/installed-other-api/uppercase.wasm"
if cmp -s "$(dirname "$binary")/uppercase.wasm" "$work/installed-other-api/uppercase.wasm"; then
  echo "smoke: FAIL (plugin-refused): the sample plugin has no API version to change" >&2
  exit 1
fi
printf 'abc\n' >"$work/plugin-refused.txt"
cp "$work/plugin-refused.txt" "$work/plugin-refused-expected.txt"
binary=$work/installed-other-api/$program run_case plugin-refused "$work/plugin-refused.txt" "$work/plugin-refused-expected.txt" "$here/../tests/smoke/plugin-refused.script"

# A sample plugin that requires one that is not installed does not load, and
# the window names it (plan increment 9e, R-019). The dependency takes the
# place of the contributions in the manifest, padded to the same length.
install_copy "$work/installed-dependency"
old='"contributes": {\n    "commands": \[{ "id": "example\.upper\.run", "title": "Upper case selection" }\]\n  }'
plain=${old//\\n/$'\n'}
plain=${plain//\\/}
printf -v new '%-*s' "${#plain}" '"dependencies": [{"id": "example.words", "version": "^1.2", "optional": false}]'
LC_ALL=C sed -z "s/$old/$new/" "$(dirname "$binary")/uppercase.wasm" >"$work/installed-dependency/uppercase.wasm"
if cmp -s "$(dirname "$binary")/uppercase.wasm" "$work/installed-dependency/uppercase.wasm"; then
  echo "smoke: FAIL (plugin-dependency): the sample plugin has no contributions to replace" >&2
  exit 1
fi
printf 'abc\n' >"$work/plugin-dependency.txt"
cp "$work/plugin-dependency.txt" "$work/plugin-dependency-expected.txt"
binary=$work/installed-dependency/$program run_case plugin-dependency "$work/plugin-dependency.txt" "$work/plugin-dependency-expected.txt" "$here/../tests/smoke/plugin-dependency.script"

# A sample plugin that changed after its SHA-256 was recorded does not load
# (plan increment 9c, R-025). It is a good plugin otherwise.
install_copy "$work/installed-modified"
LC_ALL=C sed 's/"name": "Upper case"/"name": "Lower case"/' "$(dirname "$binary")/uppercase.wasm" >"$work/installed-modified/uppercase.wasm"
if cmp -s "$(dirname "$binary")/uppercase.wasm" "$work/installed-modified/uppercase.wasm"; then
  echo "smoke: FAIL (plugin-modified): the sample plugin has no name to change" >&2
  exit 1
fi
printf 'abc\n' >"$work/plugin-modified.txt"
cp "$work/plugin-modified.txt" "$work/plugin-modified-expected.txt"
digest=$(plugin_digest "$(dirname "$binary")") binary=$work/installed-modified/$program run_case plugin-modified "$work/plugin-modified.txt" "$work/plugin-modified-expected.txt" "$here/../tests/smoke/plugin-modified.script"

# A plugin without a grant cannot use what it declares (plan increment 10b,
# R-014).
printf 'abc\n' >"$work/plugin-ungranted.txt"
cp "$work/plugin-ungranted.txt" "$work/plugin-ungranted-expected.txt"
grants=document.read,commands.register run_case plugin-ungranted "$work/plugin-ungranted.txt" "$work/plugin-ungranted-expected.txt" "$here/../tests/smoke/plugin-ungranted.script"

# The panel of a plugin (plan increment 11c2, R-017).
printf 'a\nb\n' >"$work/plugin-panel.txt"
printf '\na\nb\n' >"$work/plugin-panel-expected.txt"
printf 'other' >"$work/plugin-panel-other.txt"
awk 'BEGIN { for (i = 0; i < 62; i++) print "a" }' >"$work/plugin-panel-deep.txt"
cp "$work/plugin-panel-deep.txt" "$work/plugin-panel-deep-expected.txt"
awk 'BEGIN { for (i = 0; i < 12000; i++) print "a" }' >"$work/plugin-panel-large.txt"
{
  printf 'X'
  cat "$work/plugin-panel-large.txt"
} >"$work/plugin-panel-large-expected.txt"
awk 'BEGIN { for (i = 0; i < 250000; i++) print "abcdefg" }' >"$work/plugin-panel-limit.txt"
{
  printf 'XYZ'
  cat "$work/plugin-panel-limit.txt"
} >"$work/plugin-panel-limit-expected.txt"
cp "$work/plugin-panel-limit.txt" "$work/plugin-panel-quarantined.txt"
cp "$work/plugin-panel-limit.txt" "$work/plugin-panel-quarantined-expected.txt"
awk 'BEGIN { for (i = 0; i < 300; i++) printf "a"; print "" }' >"$work/plugin-panel-narrow.txt"
cp "$work/plugin-panel-narrow.txt" "$work/plugin-panel-narrow-expected.txt"
for name in plugin-panel plugin-panel-deep plugin-panel-large plugin-panel-narrow; do
  mode=eager plugin=lines.wasm grants=document.read,ui.render run_case "$name" "$work/$name.txt" "$work/$name-expected.txt" "$here/../tests/smoke/$name.script"
done
# A render has the fuel of background work, which is enough to count these lines.
for name in plugin-panel-limit plugin-panel-quarantined; do
  config=$'[plugins."example.lines".limits]\nbackground_fuel = 10000000' \
    mode=eager plugin=lines.wasm grants=document.read,ui.render run_case "$name" "$work/$name.txt" "$work/$name-expected.txt" "$here/../tests/smoke/$name.script"
done
for name in plugin-panel-none plugin-panel-ungranted; do
  printf 'a\n' >"$work/$name.txt"
  cp "$work/$name.txt" "$work/$name-expected.txt"
done
cp "$fixtures/shift_jis-lf.txt" "$work/plugin-panel-utf8.txt"
mode=eager plugin=lines.wasm grants=document.read,ui.render run_case plugin-panel-utf8 "$work/plugin-panel-utf8.txt" "$work/unrepresentable-utf8-expected.txt" "$here/../tests/smoke/plugin-panel-utf8.script"
run_case plugin-panel-none "$work/plugin-panel-none.txt" "$work/plugin-panel-none-expected.txt" "$here/../tests/smoke/plugin-panel-none.script"
mode=eager plugin=lines.wasm grants=document.read run_case plugin-panel-ungranted "$work/plugin-panel-ungranted.txt" "$work/plugin-panel-ungranted-expected.txt" "$here/../tests/smoke/plugin-panel-ungranted.script"

# The images of a panel (plan increment 11c3, R-017): the lines of the document
# name them. A folder of its own, for the image beside the plugin.
mkdir -p "$work/plugins-pictures/icons"
base64 -d >"$work/plugins-pictures/icons/small.png" <<<iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAIAAABwJOjsAAAAI0lEQVR42u3NsQ0AAAjAoP7/tJ7hIAk7TZ1ILBaLxWKx+E+8ffodDqIehz0AAAAASUVORK5CYII=
base64 -d >"$work/wide.png" <<<iVBORw0KGgoAAAANSUhEUgAAAhAAAABkCAIAAABYTp4gAAABMUlEQVR42u3VMQ0AAAjAsPk3DRbgb1IFe1YNABxIAIBhAGAYABgGAIYBgGEAYBgAIAEAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAGAYABgGAIYBgGEAYBgAGAYAGAYAhgGAYQBgGAAYBgCGAYBhAIBhAPC271l9xOMLO/UAAAAASUVORK5CYII=
printf '%s\n' '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"><rect width="99" height="50"/></svg>' >"$work/drawn.svg"
printf '%s\n' '<svg xmlns="http://www.w3.org/2000/svg" width="99" height="99"><filter id="f"><feTurbulence numOctaves="999999999" baseFrequency="0.1"/></filter><rect width="99" height="99" filter="url(#f)"/></svg>' >"$work/endless.svg"
printf '\377\n' >"$work/words.svg"
printf 'plugin icons/small.png\ndocument drawn.svg\ndocument wide.png\ndocument icons/small.png\ndocument words.svg\ndocument drawn.svg | document wide.png\nplugin icons/small.png | a label that is longer than the panel is wide, so that it has to wrap beside the icon\ndocument wide.png | a label that wraps beside a wide image\nthe end\n' >"$work/plugin-pictures.txt"
printf 'document endless.svg\ndocument drawn.svg\n' >"$work/plugin-pictures-endless.txt"
cp "$work/plugin-pictures.txt" "$work/plugin-pictures-expected.txt"
{
  cat "$work/plugin-pictures-endless.txt"
  printf 'X'
} >"$work/plugin-pictures-endless-expected.txt"
for name in plugin-pictures plugin-pictures-endless; do
  mode=eager plugins=$work/plugins-pictures plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case "$name" "$work/$name.txt" "$work/$name-expected.txt" "$here/../tests/smoke/$name.script"
done

# A panel with buttons (plan increment 13d, R-017).
printf 'text\n' >"$work/buttons.txt"
printf 'bctext\n' >"$work/buttons-expected.txt"
cp "$fixtures/invalid-utf-16le.txt" "$work/buttons-read-only.txt"
mode=eager plugin=spaces.wasm grants=workspace.read,workspace.write,ui.render \
  run_case plugin-buttons "$work/buttons.txt" "$work/buttons-expected.txt" "$here/../tests/smoke/plugin-buttons.script"
# A button opens a file of a folder of the window. The file goes at `gone`.
mkdir -p "$work/opens/folder/in"
printf 'one\ntwo \303\251 three\nfour\n' >"$work/opens/folder/in/place.txt"
printf 'text\n' >"$work/opens/text.txt"
remove_place() {
  wait_for_signal "$1" gone
  rm "$work/opens/folder/in/place.txt"
}
mode=eager plugin=spaces.wasm grants=workspace.read,workspace.write,ui.render launches=remove_place \
  run_case plugin-opens "$work/opens/text.txt" "$work/opens/text.txt" "$here/../tests/smoke/plugin-opens.script"

# A panel with an input line and jobs that the user stops (plan increment 13e).
mkdir -p "$work/config/plugins"
printf 'ask = true\n' >"$work/config/plugins/example.spaces.toml"
printf 'text\n' >"$work/input.txt"
printf 'atext\n' >"$work/input-expected.txt"
config=$'[keys]\n"f7" = "example.spaces.add"' mode=eager plugin=spaces.wasm \
  grants=document.read,document.edit,workspace.read,workspace.write,ui.render,jobs.spawn,commands.register \
  run_case plugin-input "$work/input.txt" "$work/input-expected.txt" "$here/../tests/smoke/plugin-input.script"
# On Wayland it needs the click, as the case `clipboard` does.
printf 'text\n' | tee "$work/input-paste.txt" >"$work/input-paste-expected.txt"
if [[ $compositor != Wayland || -n ${PLEAT_WESTON_X_DISPLAY:-} ]]; then
  click=$([[ $compositor != Wayland ]] || echo yes) mode=eager plugin=spaces.wasm \
    grants=document.read,document.edit,workspace.read,workspace.write,ui.render,commands.register \
    run_case plugin-input-paste "$work/input-paste.txt" "$work/input-paste-expected.txt" "$here/../tests/smoke/plugin-input-paste.script"
fi
rm -r "$work/config"

# The bundled plugin search finds a word in a folder and in a document (plan
# increment 13e, R-032a, AC-039a).
mkdir -p "$work/search/folder/b"
printf 'start\n' >"$work/search/start.txt"
printf 'hay needle\nneedles\n' >"$work/search/folder/a.txt"
printf '\303\251 needle\n' >"$work/search/folder/b/c.txt"
mode=eager plugin=search.wasm grants=document.read,workspace.read,ui.render,jobs.spawn,events.subscribe \
  run_case search "$work/search/start.txt" "$work/search/start.txt" "$here/../tests/smoke/search.script"

# Several panels and custom surfaces of two plugins (plan increment 12m, R-017,
# AC-017).
printf 'plain\nthe end\n' >"$work/panels.txt"
cp "$work/panels.txt" "$work/panels-expected.txt"
cp "$fixtures/invalid-utf-16le.txt" "$work/panels-read-only.txt"
mkdir "$work/plugins-panels"
cp "$(dirname "$binary")/lines.wasm" "$work/plugins-panels/"
change_panels() {
  local first
  first=$(<"$settings")
  wait_for_signal "$1" light
  first=${first/example.pictures.dusk/pleat-light}
  save_settings "$first"
  wait_for_signal "$1" disabled
  # The first one is that of `lines`.
  save_settings "${first/eager/disabled}"
}
config=$(printf '[ui]\ntheme = "example.pictures.dusk"\n' && plugin_table lines.wasm "$(plugin_digest "$(dirname "$binary")" lines.wasm)" document.read,ui.render && printf 'mode = "eager"') \
  mode=eager launches=change_panels plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case panels "$work/panels.txt" "$work/panels-expected.txt" "$here/../tests/smoke/panels.script"
printf 'fail\nthe end\n' >"$work/panels-tabs.txt"
cp "$work/panels-tabs.txt" "$work/panels-tabs-expected.txt"
mode=eager plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case panels-tabs "$work/panels-tabs.txt" "$work/panels-tabs-expected.txt" "$here/../tests/smoke/panels-tabs.script"

# The local logs (plan increment 14a, R-040, a part of AC-040): the entries are
# there without the text of the document or of a setting, which standard error
# has. An old log goes, and another file of that age stays.
printf 's3cr3t-text\n' >"$work/local-logs.txt"
cp "$work/local-logs.txt" "$work/local-logs-expected.txt"
mkdir -p "$work/config/plugins" "$work/own-logs"
printf 's3cr3t_setting = inf\n' >"$work/config/plugins/example.pictures.toml"
old_log=$work/own-logs/pleat-20200101T000000Z-1-1.jsonl
touch -d '10 days ago' "$old_log" "$work/own-logs/notes.jsonl"
PLEAT_LOG_DIR=$(native_path "$work/own-logs") mode=eager plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render \
  without_network local-logs "$work/local-logs.txt" "$work/local-logs-expected.txt" "$here/../tests/smoke/local-logs.script"
rm -r "$work/config"
for text in s3cr3t-text s3cr3t_setting; do
  if ! grep -q "$text" "$work/local-logs.log"; then
    echo "smoke: FAIL (local-logs): standard error does not have $text, so the case proves nothing" >&2
    exit 1
  fi
  if grep -r "$text" "$work/own-logs"; then
    echo "smoke: FAIL (local-logs): the log has $text" >&2
    exit 1
  fi
done
for entry in \
  '"message":"a file with settings has problems","file":".*example.pictures.toml","problems":1}$' \
  '"message":"a problem with a plugin","plugin":"example.pictures","problem":"panel failed","error":"error of the plugin","status":-1}$'; do
  if ! grep -q "^{\"time\":\"[0-9T:.-]*Z\",\"process\":[0-9]*,\"level\":\"warning\",$entry" "$work/own-logs"/pleat-*.jsonl; then
    echo "smoke: FAIL (local-logs): no entry has $entry" >&2
    exit 1
  fi
done
if [[ -e $old_log || ! -e $work/own-logs/notes.jsonl ]]; then
  echo "smoke: FAIL (local-logs): the wrong old files are gone" >&2
  exit 1
fi
# Pleat runs without a folder for them, as in a read-only installation.
PLEAT_LOG_DIR=$(native_path "$work/local-logs.txt/logs") mode=eager plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render \
  run_case local-logs-none "$work/local-logs.txt" "$work/local-logs-expected.txt" "$here/../tests/smoke/local-logs.script"
if [[ $(grep -c '^pleat: cannot write the log: ' "$work/local-logs-none.log") != 1 ]]; then
  echo "smoke: FAIL (local-logs-none): standard error does not say once that there is no log" >&2
  exit 1
fi

# The report of a crash (plan increment 14b, R-040, a part of AC-040): it has the
# place and the calls, and not the text of the document, which the message on
# standard error quotes.
printf 's3cr3t-text\n' >"$work/crash-report.txt"
PLEAT_LOG_DIR=$(native_path "$work/crash-logs") \
  watch_network crash_run crash-report "$work/crash-report-store" "$work/crash-report.txt" 'wait-for-start s3cr3t-text\npanic\n'
if ! grep -q 's3cr3t-text' "$work/crash-report.log"; then
  echo "smoke: FAIL (crash-report): standard error does not have the text, so the case proves nothing" >&2
  exit 1
fi
reports=("$work/crash-logs"/crash-*.txt)
if [[ ${#reports[@]} != 1 || ! -f ${reports[0]} ]]; then
  echo "smoke: FAIL (crash-report): there is not one report: ${reports[*]}" >&2
  exit 1
fi
cat "${reports[0]}"
for line in 'Pleat [0-9.]* on ' 'thread: main$' 'place: .*smoke.rs:' 'message: left out, ' 'main: 0x' ' *3: *0x'; do
  if ! grep -q "^$line" "${reports[0]}"; then
    echo "smoke: FAIL (crash-report): the report has no line with $line" >&2
    exit 1
  fi
done
if ! grep -q "\"level\":\"error\",\"message\":\"Pleat crashed\",\"report\":\"$(basename "${reports[0]}")\"}$" "$work/crash-logs"/pleat-*.jsonl; then
  echo "smoke: FAIL (crash-report): the log does not name the report" >&2
  exit 1
fi
if grep -r 's3cr3t' "$work/crash-logs"; then
  echo "smoke: FAIL (crash-report): the report or the log has the text of the document" >&2
  exit 1
fi

# The report of a crash that is no panic (plan increment 14h).
"$here/smoke-faults.sh" "$binary"

# Every common workflow with the keyboard alone (plan increment 14e, R-039a, a
# part of AC-039a). The search comes with the bundled plugins (13). The case
# `clipboard` has the clipboard, which on Weston needs keys from outside.
printf 'one two\nthree\n' >"$work/keyboard.txt"
printf 'Xone two\nthree\n' >"$work/keyboard-expected.txt"
printf 'other\n' >"$work/keyboard-other.txt"
printf 'plugins = ["example.upper"]\n' >"$work/keyboard-disabled.toml"
cat >"$work/keyboard.steps" <<EOF
expect-window-banner Upper case is off because it failed 3 times in 10 minutes | Enable | Close
key ctrl-shift-p
type close the first
expect-palette Close the first banner of a plugin
key enter
expect-no-window-banner
key ctrl-shift-p
type close the first
key enter
expect-status There is no banner of a plugin to close
key ctrl-o
cancel-file
key ctrl-o
choose-file $(native_path "$work/keyboard-other.txt")
wait-for-start other
expect-tabs keyboard.txt | [keyboard-other.txt]
key ctrl-tab
expect-tabs [keyboard.txt] | keyboard-other.txt
key shift-end
expect-selection 0 7
type 4
expect-start 4
key ctrl-z
expect-start one two
key home
type X
expect-start Xone two
key ctrl-s
expect-status Saved
expect-unmodified
key ctrl-\\
expect-tabs (keyboard-other.txt) || [keyboard.txt]
key alt-left
expect-tabs [keyboard-other.txt] || (keyboard.txt)
type 1
key ctrl-shift-s
choose-file $(native_path "$work/keyboard-copy.txt")
wait-for-status Saved
expect-path keyboard-copy.txt
type 2
key ctrl-w
expect-dialog Save the edits of keyboard-copy.txt? | [Save] | Don't save | Cancel
key tab
key enter
expect-tabs [keyboard.txt]
key ctrl-b
expect-list >[keyboard.txt]
key ctrl-w
expect-closed
EOF
if grep -vE '^((key|type|choose-file|expect-[a-z-]*|wait-for-[a-z-]*) .*|cancel-file|expect-[a-z-]*)$' "$work/keyboard.steps"; then
  echo "smoke: FAIL (keyboard): a step needs more than the keyboard" >&2
  exit 1
fi
quarantine=$work/keyboard-disabled.toml run_case keyboard "$work/keyboard.txt" "$work/keyboard-expected.txt" "$work/keyboard.steps"
if [[ $(<"$work/keyboard-copy.txt") != 1other || $(<"$work/keyboard-other.txt") != other ]]; then
  echo "smoke: FAIL (keyboard): Save As or Don't save did something else" >&2
  exit 1
fi

# The metrics of the plugins and a profile (plan increment 14c, R-040): they have
# what the plugins used, and not the text of the document.
printf 's3cr3t-text\nb\n' >"$work/metrics.txt"
printf '2 lines\ns3cr3t-text\nb\n' >"$work/metrics-expected.txt"
mode=eager plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render,jobs.spawn without_network metrics "$work/metrics.txt" "$work/metrics-expected.txt" "$here/../tests/smoke/metrics.script"

# A background job of a plugin (plan increment 12j2, R-019, R-036).
printf 'a\nb\n' >"$work/plugin-job.txt"
printf '2 lines\nxa\nb\n' >"$work/plugin-job-expected.txt"
mode=eager plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render,jobs.spawn run_case plugin-job "$work/plugin-job.txt" "$work/plugin-job-expected.txt" "$here/../tests/smoke/plugin-job.script"

# The bundled plugin syntax-highlight (plan increment 13a2, R-046, AC-046).
# Without it, the same edits give the same bytes.
mkdir "$work/syntax"
printf '[package]\nname = "a" # b\n' >"$work/syntax/two.toml"
printf '{"key": "value", "is": true}\n' >"$work/syntax/three.json"
printf '# Title\n\nA \140code\140.\n' >"$work/syntax/four.md"
printf 'pub fn a() -> u8 {\n    "b"\n}\n' >"$work/syntax/one.rs"
printf 'x pub fn a() -> u8 {\n    "b"\n}\n' >"$work/syntax-expected.rs"
cp "$work/syntax/one.rs" "$work/syntax.rs"
plugin=syntax-highlight.wasm grants=document.read run_case syntax "$work/syntax/one.rs" "$work/syntax-expected.rs" "$here/../tests/smoke/syntax.script"
cp "$work/syntax.rs" "$work/syntax/one.rs"
plugin=syntax-highlight.wasm table=no run_case syntax-off "$work/syntax/one.rs" "$work/syntax-expected.rs" "$here/../tests/smoke/syntax-off.script"
awk 'BEGIN { print "/*"; for (i = 0; i < 100000; i++) print "let a = \"a\";"; print "\"last\"" }' >"$work/syntax-large.rs"
cp "$work/syntax-large.rs" "$work/syntax-large-expected.rs"
plugin=syntax-highlight.wasm grants=document.read run_case syntax-large "$work/syntax-large.rs" "$work/syntax-large-expected.rs" "$here/../tests/smoke/syntax-large.script"

# The bundled plugin markdown (plan increment 13b2, R-033, AC-033). Looking at a
# document in each mode changes only what the edit does.
mkdir "$work/markdown"
printf '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>\n' >"$work/markdown/a b.svg"
printf '# One\n\nTwo *three* and\nfour www.five.org.\n\n1. six\n2. seven\n\n- [x] eight\n\n| a | b |\n| - | - |\n| c | ~~d~~ |\n\n![e](a%%20b.svg)\n\n![f](https://example.invalid/g.png)\n\n<script>alert(1)</script>\n\n    code\n\nlast  \nline' >"$work/markdown/text.md"
{ printf 'x'; cat "$work/markdown/text.md"; } >"$work/markdown-expected.md"
plugin=markdown.wasm grants=document.read,ui.render without_network markdown "$work/markdown/text.md" "$work/markdown-expected.md" "$here/../tests/smoke/markdown.script"
# A document of 100,000 lines (plan increment 13f, AC-035).
{
  printf 'See [the end][last].\n\n'
  awk 'BEGIN { for (i = 0; i < 24999; i++) printf "Words %05d\n\n- item\n\n", i }'
  printf 'The last words.\n\n[last]: x'
} >"$work/markdown-large.md"
{ printf 'x'; cat "$work/markdown-large.md"; } >"$work/markdown-large-expected.md"
plugin=markdown.wasm grants=document.read,ui.render run_case markdown-large "$work/markdown-large.md" "$work/markdown-large-expected.md" "$here/../tests/smoke/markdown-large.script"
# More definitions than a view keeps trees for, which show nothing.
{ awk 'BEGIN { for (i = 0; i < 2000; i++) printf "[a%d]: b\n", i }'; printf '\n# The end\n'; } >"$work/markdown-definitions.md"
{ printf 'x\n\n'; cat "$work/markdown-definitions.md"; } >"$work/markdown-definitions-expected.md"
plugin=markdown.wasm grants=document.read,ui.render run_case markdown-definitions "$work/markdown-definitions.md" "$work/markdown-definitions-expected.md" "$here/../tests/smoke/markdown-definitions.script"
printf '# One\n\n- two\n' >"$work/text-no-view.txt"
{ printf 'x'; cat "$work/text-no-view.txt"; } >"$work/text-no-view-expected.txt"
plugin=markdown.wasm grants=document.read,ui.render mode=eager run_case text-no-view "$work/text-no-view.txt" "$work/text-no-view-expected.txt" "$here/../tests/smoke/text-no-view.script"

# The colors of a highlighter (plan increment 12k, R-035, AC-035).
printf 'plugin a\n"b\nstring c\nd"\ndocument e\nfile\n' >"$work/colors.pic"
printf 'plugin "other"\n' >"$work/colors-other.pic"
# 8,192 bytes before a line is the middle of an "e" with an accent, where the
# highlighter cannot begin to read.
LC_ALL=C awk 'BEGIN { for (i = 0; i < 100000; i++) printf "plugin %04d\303\251\n", i % 10000 }' >"$work/colors-large.pic"
for name in colors colors-large; do
  cp "$work/$name.pic" "$work/$name-expected.pic"
  plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case "$name" "$work/$name.pic" "$work/$name-expected.pic" "$here/../tests/smoke/$name.script"
done

# The preview and the split view of a renderer (plan increment 12l, R-016).
{
  printf 'one\ntwo\n'
  awk 'BEGIN { for (i = 0; i < 100; i++) print "line" }'
  printf 'the end\n'
} >"$work/views.pic"
cp "$work/views.pic" "$work/views-expected.pic"
printf 'other\n' >"$work/views-other.pic"
plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case views "$work/views.pic" "$work/views-expected.pic" "$here/../tests/smoke/views.script"
# The images are from the folder of the document, also after Save As.
mkdir -p "$work/views-folder/other"
printf '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>\n' >"$work/views-folder/drawn.svg"
printf '<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"/>\n' >"$work/views-folder/other/drawn.svg"
printf 'document drawn.svg\n' >"$work/views-folder/images.pic"
cp "$work/views-folder/images.pic" "$work/views-folder-expected.pic"
plugin=pictures.wasm grants=document.read,document.edit,commands.register,ui.render run_case views-folder "$work/views-folder/images.pic" "$work/views-folder-expected.pic" "$here/../tests/smoke/views-folder.script"

# A plugin that runs out of fuel fails alone: the text stays and typing goes
# on (plan increment 10a, R-014).
awk 'BEGIN { for (i = 0; i < 250000; i++) printf "abcdefg\n" }' >"$work/plugin-limit.txt"
{
  printf 'xABCDEFG\n'
  tail -n +2 "$work/plugin-limit.txt"
} >"$work/plugin-limit-expected.txt"
run_case plugin-limit "$work/plugin-limit.txt" "$work/plugin-limit-expected.txt" "$here/../tests/smoke/plugin-limit.script"

# A plugin that ran out of fuel starts anew (R-022): one of the SDK does
# nothing more in its old instance, so without that the second command fails.
awk 'BEGIN { for (i = 0; i < 250000; i++) printf "abcdefg\n" }' >"$work/plugin-restart.txt"
plugin=sdk.wasm run_case plugin-restart "$work/plugin-restart.txt" "$work/plugin-limit-expected.txt" "$here/../tests/smoke/plugin-limit.script"

# A plugin that traps three times is disabled, the edits before and after it
# stay, and it is still disabled after a restart, until it is no longer in the
# file (plan increment 10c, R-022). The first instruction of `pleat_invoke`
# becomes `unreachable`.
install_copy "$work/installed-trap"
LC_ALL=C sed 's/\x20\x00\x41\x00\x41\xc0\x00\x41\xc0\x00/\x00\x01\x41\x00\x41\xc0\x00\x41\xc0\x00/' "$(dirname "$binary")/uppercase.wasm" >"$work/installed-trap/uppercase.wasm"
if cmp -s "$(dirname "$binary")/uppercase.wasm" "$work/installed-trap/uppercase.wasm"; then
  echo "smoke: FAIL (plugin-quarantine): the sample plugin has no invoke to change" >&2
  exit 1
fi
printf 'abc\n' >"$work/plugin-quarantine.txt"
printf 'xyzabc\n' >"$work/plugin-quarantine-expected.txt"
printf '# Plugins that Pleat disabled because they failed repeatedly.\nplugins = ["example.upper"]\n' >"$work/disabled.toml"
quarantine=$work/data-quarantine/quarantine.toml disabled=$work/disabled.toml binary=$work/installed-trap/$program run_case plugin-quarantine "$work/plugin-quarantine.txt" "$work/plugin-quarantine-expected.txt" "$here/../tests/smoke/plugin-quarantine.script"
printf 'abc\n' >"$work/plugin-quarantined.txt"
printf 'xabc\n' >"$work/plugin-quarantined-expected.txt"
quarantine=$work/disabled.toml run_case plugin-quarantined "$work/plugin-quarantined.txt" "$work/plugin-quarantined-expected.txt" "$here/../tests/smoke/plugin-quarantined.script"
printf 'plugins = []\n' >"$work/enabled.toml"
printf 'abc\n' >"$work/plugin-enabled.txt"
printf 'ABC\n' >"$work/plugin-enabled-expected.txt"
quarantine=$work/enabled.toml run_case plugin-enabled "$work/plugin-enabled.txt" "$work/plugin-enabled-expected.txt" "$here/../tests/smoke/plugin-enabled.script"

# Enable in Pleat: in all windows at once, and also after a restart (12h3).
printf 'abc\n' >"$work/plugin-enable.txt"
printf 'ABC\n' >"$work/plugin-enable-expected.txt"
printf 'other\n' >"$work/plugin-enable-other.txt"
cp "$work/disabled.toml" "$work/enable.toml"
printf '# Plugins that Pleat disabled because they failed repeatedly.\nplugins = []\n' >"$work/enable-expected.toml"
open_enable_other() {
  wait_for_signal "$1" ready
  launch_again 0 "$work/plugin-enable-other.txt"
}
launches=open_enable_other quarantine=$work/enable.toml disabled=$work/enable-expected.toml run_case plugin-enable "$work/plugin-enable.txt" "$work/plugin-enable-expected.txt" "$here/../tests/smoke/plugin-enable.script"
printf 'abc\n' >"$work/plugin-enable-again.txt"
cp "$work/plugin-enable-again.txt" "$work/plugin-enable-again-expected.txt"
cp "$work/disabled.toml" "$work/enable-again.toml"
case $compositor in
  Windows) attrib +r "$(cygpath -w "$work/enable-again.toml")" ;;
  *) chmod a-w "$work/enable-again.toml" ;;
esac
quarantine=$work/enable-again.toml disabled=$work/disabled.toml binary=$work/installed-trap/$program run_case plugin-enable-again "$work/plugin-enable-again.txt" "$work/plugin-enable-again-expected.txt" "$here/../tests/smoke/plugin-enable-again.script"
case $compositor in
  Windows) attrib -r "$(cygpath -w "$work/enable-again.toml")" ;;
  *) chmod u+w "$work/enable-again.toml" ;;
esac

# After two starts that crashed before the window was there, the next one
# offers safe mode (plan increment 10d, R-022). One does not, and a crash
# later does not count: crash_run checks that.
crash_start "$work/startup-twice"
crash_start "$work/startup-twice"
printf 'abc\n' >"$work/safe-mode-refused.txt"
printf 'ABC\n' >"$work/safe-mode-refused-expected.txt"
startup=$work/startup-twice run_case safe-mode-refused "$work/safe-mode-refused.txt" "$work/safe-mode-refused-expected.txt" "$here/../tests/smoke/safe-mode-refused.script"
crash_start "$work/startup-accepted"
crash_start "$work/startup-accepted"
printf 'abc\n' >"$work/safe-mode-accepted.txt"
printf 'xabc\n' >"$work/safe-mode-accepted-expected.txt"
startup=$work/startup-accepted run_case safe-mode-accepted "$work/safe-mode-accepted.txt" "$work/safe-mode-accepted-expected.txt" "$here/../tests/smoke/safe-mode-accepted.script"
crash_start "$work/startup-panel"
crash_start "$work/startup-panel"
printf 'abc\n' >"$work/plugin-panel-offer.txt"
cp "$work/plugin-panel-offer.txt" "$work/plugin-panel-offer-expected.txt"
startup=$work/startup-panel mode=eager plugin=lines.wasm grants=document.read,ui.render run_case plugin-panel-offer "$work/plugin-panel-offer.txt" "$work/plugin-panel-offer-expected.txt" "$here/../tests/smoke/plugin-panel-offer.script"
crash_start "$work/startup-once"
printf 'abc\n' >"$work/safe-mode-not-offered.txt"
printf 'ABC\n' >"$work/safe-mode-not-offered-expected.txt"
startup=$work/startup-once run_case safe-mode-not-offered "$work/safe-mode-not-offered.txt" "$work/safe-mode-not-offered-expected.txt" "$here/../tests/smoke/safe-mode-not-offered.script"
# A window that is closed before it has drawn a frame is no failed start: the
# file stays as it was. A display that draws first makes it a good start.
printf '..' >"$work/startup-early"
printf 'close\n' >"$work/early.script"
if ! PLEAT_STARTUP_FILE=$(native_path "$work/startup-early") PLEAT_RECOVERY_DIR=$(native_path "$work/recovery-early") \
  PLEAT_SMOKE_SCRIPT=$work/early.script timeout 60 "$binary" >"$work/early.log" 2>&1; then
  cat "$work/early.log"
  echo "smoke: FAIL (early-close): pleat did not end well" >&2
  exit 1
fi
if [[ -e $work/startup-early && $(<"$work/startup-early") != .. ]]; then
  echo "smoke: FAIL (early-close): a closed window counts as a failed start" >&2
  exit 1
fi
# Typing does not wait for a renderer that takes 500 ms, and no result for an
# older text is shown (plan increment 12j, AC-036). In the second case an edit
# cancels no job, so that each stale result arrives.
printf 'abc\n' >"$work/render.txt"
{
  printf 'render 500\n'
  for _ in {1..100}; do printf 'type x\n'; done
  printf 'wait-for-render\nkey ctrl-s\nexpect-status Saved\nclose\n'
} >"$work/render.script"
printf '%sabc\n' "$(printf 'x%.0s' {1..100})" >"$work/render-expected.txt"
run_case render-cancelled "$work/render.txt" "$work/render-expected.txt" "$work/render.script"
printf 'abc\n' >"$work/render-all.txt"
{
  printf 'render-all 100\n'
  for _ in {1..20}; do printf 'type x\n'; done
  printf 'wait-for-render\nkey ctrl-s\nexpect-status Saved\nclose\n'
} >"$work/render-all.script"
printf '%sabc\n' "$(printf 'x%.0s' {1..20})" >"$work/render-all-expected.txt"
run_case render-stale "$work/render-all.txt" "$work/render-all-expected.txt" "$work/render-all.script"

# `--safe-mode` starts without plugins.
printf 'abc\n' >"$work/safe-mode.txt"
printf 'xabc\n' >"$work/safe-mode-expected.txt"
safe=yes run_case safe-mode "$work/safe-mode.txt" "$work/safe-mode-expected.txt" "$here/../tests/smoke/safe-mode.script"

# A closed window stops its plugins (plan increment 10a, R-015): this one
# returns -1 from `deactivate` in place of 0, and Pleat says so.
install_copy "$work/installed-stop"
LC_ALL=C sed 's/\x04\x00\x41\x00\x0b/\x04\x00\x41\x7f\x0b/' "$(dirname "$binary")/uppercase.wasm" >"$work/installed-stop/uppercase.wasm"
if cmp -s "$(dirname "$binary")/uppercase.wasm" "$work/installed-stop/uppercase.wasm"; then
  echo "smoke: FAIL (plugin-stop): the sample plugin has no deactivate to change" >&2
  exit 1
fi
printf 'abc\n' >"$work/plugin-stop.txt"
printf 'ABC\n' >"$work/plugin-stop-expected.txt"
logged='pleat: example.upper: the plugin failed as it stopped: the plugin returned error -1' \
  binary=$work/installed-stop/$program run_case plugin-stop "$work/plugin-stop.txt" "$work/plugin-stop-expected.txt" "$here/../tests/smoke/plugin-stop.script"

# Two installations with one file: two processes, and each sees the other's
# save as a change on disk (R-011).
install_copy "$work/installed-one"
install_copy "$work/installed-two"
printf 'base\n' >"$work/two-installations.txt"
printf 'two one base\n' >"$work/two-installations-expected.txt"
# Types <text> in the file and saves it, in the second installation.
save_in_two() {
  local status=0
  printf 'type %s\nkey ctrl-s\nexpect-status Saved\nexpect-windows 1\nclose\n' "$1" >"$work/two.script"
  PLEAT_STARTUP_FILE=$(native_path "$work/startup-two") \
    PLEAT_RECOVERY_DIR=$(native_path "$work/recovery-two") PLEAT_SMOKE_SCRIPT=$work/two.script \
    timeout 180 "$work/installed-two/$program" "$work/two-installations.txt" >"$work/two.log" 2>&1 || status=$?
  cat "$work/two.log"
  if ((status != 0)); then
    echo "smoke: FAIL: the second installation ended with status $status" >&2
    exit 1
  fi
}
edit_in_two() {
  wait_for_signal "$1" ready
  save_in_two 'one '
  wait_for_signal "$1" edited
  save_in_two 'two '
}
binary=$work/installed-one/$program launches=edit_in_two run_case two-installations "$work/two-installations.txt" "$work/two-installations-expected.txt" "$here/../tests/smoke/two-installations.script"

# Resize keeps the text, the caret and the selection (checklist item 7). The
# script replaces the selection, bytes 3 to 7 of the first line, with R.
sed '1s/^\(...\)..../\1R/' "$work/resize.txt" >"$work/resize-expected.txt"
run_case resize "$work/resize.txt" "$work/resize-expected.txt" "$here/../tests/smoke/resize.script"

# No case wrote a secret of a document, of a setting or of the environment, or
# what it pasted from another application, to its logs and reports (R-040,
# AC-040).
if ! grep -qr '"level":"warning"' "$work/logs"; then
  echo "smoke: FAIL (logs): no case logged a problem, so the logs prove nothing" >&2
  exit 1
fi
if grep -rE 's3cr3t|from outside' "$work/logs" "$work/own-logs" "$work/crash-logs"; then
  echo "smoke: FAIL (logs): a log or a report has a secret" >&2
  exit 1
fi
echo "smoke: ok ($compositor, logs): no log or report has a secret"

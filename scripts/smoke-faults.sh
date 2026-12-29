#!/usr/bin/env bash
# The report of a crash that is no panic (plan increment 14h, R-040, a part of
# AC-040). A native plugin reads a wrong address, fills the stack, also on a
# thread of its own, and aborts. Each time Pleat must end, and the report must
# say what happened and where, without the text of the document, of the clipboard
# and of the stack. The next start names each report once in the log and deletes
# what a process without a fault left.
#
# scripts/smoke.sh runs it. Alone, it tells how often a fault leaves a report:
# Usage: scripts/smoke-faults.sh <pleat binary> [<runs of each fault>]
# With more than one run, a missing report and a hang are counted, and only the
# summary fails. fault.so or fault.dll must be next to the binary:
# cargo run -p pleat-plugins --example sample-c -- target/release/fault.so
# Runs on the display of the environment, as scripts/smoke.sh does.
set -euo pipefail

binary=${1:?usage: smoke-faults.sh <pleat binary> [<runs of each fault>]}
runs=${2:-1}
# Pleat that takes longer than this hangs. It needs a few seconds.
limit=60
native_path() { printf '%s\n' "$1"; }
library=fault.so
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    compositor=Windows library=fault.dll
    native_path() { cygpath -w "$1"; }
    ;;
  *)
    compositor=X11
    [[ -z ${WAYLAND_DISPLAY:-} ]] || compositor=Wayland
    ;;
esac
if [[ ! -f $(dirname "$binary")/$library ]]; then
  echo "smoke: FAIL: no $library next to $binary (see the usage above)" >&2
  exit 1
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The system may keep a core file, which has all the memory.
ulimit -c 0 || true
mkdir "$work/plugins"
cp "$(dirname "$binary")/$library" "$work/plugins/"
printf '[plugins."example.fault"]\ndigest = "%s"\nnative_trusted = true\ngrants = ["document.read", "commands.register"]\n' \
  "$(sha256sum <"$work/plugins/$library" | cut -d ' ' -f 1)" >"$work/pleat.toml"

# Runs Pleat on the steps <steps> (printf format) and sets status, which is 124
# if it hangs. Usage: run <log> <steps>
run() {
  # shellcheck disable=SC2059 # The steps are a format: they hold \n.
  printf "compositor $compositor\n$2" >"$work/steps.script"
  status=0
  rm -f "$work/startup"
  # The shell says how the process ended.
  {
    PLEAT_CONFIG_FILE=$(native_path "$work/pleat.toml") PLEAT_PLUGIN_FOLDER=$(native_path "$work/plugins") \
      PLEAT_LOG_DIR=$(native_path "$work/logs") PLEAT_STARTUP_FILE=$(native_path "$work/startup") \
      PLEAT_QUARANTINE_FILE=$(native_path "$work/quarantine.toml") \
      PLEAT_RECOVERY_DIR=$(native_path "$work/recovery") \
      PLEAT_SMOKE_SCRIPT=$(native_path "$work/steps.script") \
      timeout --kill-after=5 "$limit" "$binary" "$(native_path "$work/text.txt")" >"$1" 2>&1 || status=$?
  } 2>/dev/null
  # The kill after a hang that no signal ends.
  ((status != 137)) || status=124
}

# The place of the plugin in a report: its start and its end.
plugin_place() {
  sed -n "s/^module: \(0x[0-9a-f]*\)-\(0x[0-9a-f]*\) $library\$/\1 \2/p" "$1"
}

# What is wrong with the report of the fault <kind>, or nothing. Usage: problem
# <report> <kind> <place>, which is plugin if the fault was in its code, and
# wanted if there also is a wrong address.
problem() {
  local instruction start end
  grep -q '^Pleat [0-9.]* on [a-z]* [a-z0-9_]*' "$1" || echo "no version and system"
  grep -q '^module: 0x[0-9a-f]*-0x[0-9a-f]* pleat' "$1" || echo "no place of the program"
  grep -q -E "^fault: ($2)" "$1" || echo "another fault than $2"
  read -r start end <<<"$(plugin_place "$1")"
  instruction=$(sed -n 's/^instruction: \(0x[0-9a-f]*\).*/\1/p' "$1")
  if [[ -z ${start:-} || -z $instruction ]]; then
    echo "no place of the plugin or of the fault"
  elif [[ $3 != no-place ]] && ! ((instruction >= start && instruction < end)); then
    echo "the fault is not in the plugin"
  fi
  [[ $3 != wanted ]] || grep -q '^wanted: 0x10' "$1" || echo "not the wrong address"
}

failed=0
fail() {
  echo "smoke: FAIL (fault-$1, $compositor): $2" >&2
  failed=1
}

# Ends Pleat with the fault <name> as often as asked. Usage: fault <name> <kind>
# <place>, as for problem
fault() {
  local name=$1 reports=0 hangs=0 left=0 log reported found
  printf '%s s3cr3t-text\n' "$name" >"$work/text.txt"
  for ((i = 1; i <= runs; i++)); do
    log=$work/$name-$i.log
    rm -rf "$work/logs"
    run "$log" 'key shift-end\nkey ctrl-c\nrun example.fault.run\nclose\n'
    if ((status == 124)); then
      hangs=$((hangs + 1))
      continue
    fi
    # 1 and 2 are the ones of a start that failed.
    if ((status <= 2)) || grep -q '^smoke: ' "$log"; then
      cat "$log" >&2
      fail "$name" "Pleat did not end with a fault (status $status)"
      return
    fi
    if grep -r 's3cr3t' "$work/logs"; then
      fail "$name" "a report or a log has a secret"
      return
    fi
    reported=("$work/logs"/crash-*-fault.txt)
    if ! grep -q '^fault: ' "${reported[0]}" 2>/dev/null; then
      left=$((left + 1))
      continue
    fi
    found=$(problem "${reported[0]}" "$2" "$3")
    if [[ -n $found ]]; then
      cat "${reported[0]}" "$log" >&2
      fail "$name" "$found"
      return
    fi
    reports=$((reports + 1))
    mkdir -p "$work/kept"
    cp "${reported[0]}" "$work/kept/$name.txt"
  done
  echo "smoke: fault-$name ($compositor): $runs runs, $reports reports, $left without one, $hangs hangs"
  if ((hangs > 0)); then
    fail "$name" "Pleat hangs"
  elif ((left > 0)); then
    # Pleat promises none there: its handler gets no stack of its own, and the
    # abort of a plugin with its own C library does not reach it.
    if [[ $compositor == Windows && $name != read ]]; then
      echo "smoke: not checked (fault-$name): Windows left no report"
    else
      fail "$name" "there is no report"
    fi
  fi
}

fault read 'SIGSEGV$|EXCEPTION_ACCESS_VIOLATION' wanted
# The rest needs this report.
[[ -f $work/kept/read.txt ]] || exit 1
cat "$work/kept/read.txt"
fault stack 'SIGSEGV, full stack|EXCEPTION_STACK_OVERFLOW' plugin
fault thread 'SIGSEGV, full stack|EXCEPTION_STACK_OVERFLOW' plugin
fault abort SIGABRT no-place

# The next start, with the report of the first fault and with the beginnings of
# two more: one of a process that is gone, and one in a file that is no report.
printf 'text\n' >"$work/text.txt"
rm -rf "$work/logs"
mkdir "$work/logs"
report=crash-20261229T120000Z-7-fault.txt
cp "$work/kept/read.txt" "$work/logs/$report"
sed '/^$/,$d' "$work/kept/read.txt" | tee "$work/logs/crash-20261229T120000Z-8-fault.txt" >"$work/logs/crash-notes.txt"
for start in 1 2; do
  run "$work/next-$start.log" 'wait 1000\nclose\n'
  if ((status != 0)); then
    cat "$work/next-$start.log" >&2
    fail next "Pleat ended with the status $status"
  fi
done
left=$(cd "$work/logs" && echo crash-*)
if [[ $left != "$report crash-notes.txt" ]]; then
  fail next "the wrong reports are left: $left"
fi
if [[ $(cat "$work/logs"/pleat-*.jsonl | grep -c "\"level\":\"error\",\"message\":\"an earlier Pleat crashed\",\"report\":\"$report\"}\$") != 1 ]]; then
  fail next "the log does not name the report once"
fi

# Without a folder for the reports, nothing is kept, and Pleat says only what it
# says of its log. The fault still ends Pleat.
printf 'read s3cr3t-text\n' >"$work/text.txt"
rm -rf "$work/logs"
printf 'no folder\n' >"$work/logs"
run "$work/none.log" 'wait 500\nclose\n'
if ((status != 0)) || grep '^pleat: ' "$work/none.log" | grep -v '^pleat: cannot write the log: '; then
  fail none "status $status, or Pleat says something about its reports"
fi
run "$work/none.log" 'key shift-end\nrun example.fault.run\nclose\n'
if ((status <= 2 || status == 124)); then
  fail none "the fault does not end Pleat (status $status)"
fi
((failed == 0)) || exit 1
echo "smoke: ok ($compositor, faults)"

#!/usr/bin/env bash
# Fuzzes one entry point of the plugin ABI under AddressSanitizer (AC-021). A
# finding ends it with an error. Most leave their input in fuzz/artifacts; a leak
# at the end does not. One host runs all inputs of a native plugin, so an input can
# need the ones before it. `balance` runs the first payloads of the host targets
# some times without AddressSanitizer: what they allocate has to be released.
#
# Usage: scripts/fuzz.sh <target> <seconds> | balance
#   <target>  records, manifest, library, or a function of the host as a WASM or
#             a native plugin calls it, such as host_wasm:request
#
# Needs Linux and clang, and all but `balance` need cargo-fuzz and a nightly
# toolchain in RUSTUP_TOOLCHAIN.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../fuzz"

target=${1%%:*}
seconds=${2:-}
export PLEAT_FUZZ_FUNCTION=${1#*:}
[[ "$1" == *:* ]] || PLEAT_FUZZ_FUNCTION=request
golden=../docs/abi/golden
corpus="corpus/$target-$PLEAT_FUZZ_FUNCTION"
if [[ "$target" == balance ]]; then
  # The payloads of a host target, and no others.
  target=host_balance
  rm -rf "$corpus"
fi
mkdir -p "$corpus"

# Prints the bytes of a golden payload.
payload() {
  if [[ "$1" == *.json ]]; then
    cat "$1"
  else
    sed 's/#.*//' "$1" | tr -d ' \n\t' | sed 's/../\\x&/g' | xargs -0 printf '%b'
  fi
}

# Prints a number as 4 bytes.
word() {
  local hex
  hex=$(printf '%08x' "$1")
  printf '%b' "\\x${hex:6:2}\\x${hex:4:2}\\x${hex:2:2}\\x${hex:0:2}"
}

# Prints a step of plugin.c: the function, the flags, the kind of the request by
# its place there, and what comes with it, from a file or a text.
step() {
  local size=${#4}
  [[ -f "$4" ]] && size=$(stat -c %s "$4")
  printf '%b' "\\x0$1\\x$2\\x$(printf '%02x' "$3")\\x00"
  word 0
  word "$size"
  if [[ -f "$4" ]]; then cat "$4"; else printf '%s' "$4"; fi
}

# Prints the steps after a request: the function of this run, then a look at the
# result. The first one has 52 bytes to write to. What it reads has 0 bytes, for
# plugin.c divides by one more than the 12 that follow and takes the rest.
look() {
  printf '\x80\x00\x00\x00'
  word 0
  word 52
  printf '\x07\x00\x00\x00'
  word 0
  word 4096
}

# The requests in JSON. 16 times D is the document, 16 times H the last handle in
# an answer, so the one before gives it.
requests=(
  '3 {"point":"command","id":"own.fuzz.more","title":"More","shortcut":"ctrl+k"}'
  '3 {"point":"file_type","id":"own.fuzz.file","title":"T","language":"t","extensions":["t"],"names":["R"]}'
  '3 {"point":"renderer","id":"own.fuzz.view","title":"T","languages":["t"],"modes":["preview"],"styles":["text"]}'
  '3 {"point":"renderer","id":"own.fuzz.long","title":"T","languages":["t"],"modes":["preview"],"parts":true,"styles":["text"]}'
  '3 {"point":"theme","id":"own.fuzz.theme","title":"T","appearance":"dark","tokens":{"text":"#e8e6e3","selection":"#3a4a5e80"}}'
  '3 {"point":"panel","id":"own.fuzz.side","title":"T","styles":["text"],"side":"right"}'
  '3 {"point":"highlighter","id":"own.fuzz.light","title":"T","languages":["t"],"styles":["text"]}'
  '3 {"point":"transform","id":"own.fuzz.upper","title":"T"}'
  '3 {"point":"workspace_provider","id":"own.fuzz.spaces","title":"T"}'
  '3 {"point":"service","id":"own.fuzz.service","version":"1.0.0"}'
  '4 {}'
  '4 {"keys":["steps","none"]}'
  '5 {"service":"own.fuzz.service","version":"1.0"}'
  '6 {"handle":"HHHHHHHHHHHHHHHH","method":"run","params":{"a":[1,"b",null]}}'
  '7 {"event":"pleat.workspace.changed"}'
  '7 {"event":"own.fuzz.event"}'
  '8 {"event":"own.fuzz.event","payload":{"a":[1,"b",null]}}'
  '9 {"name":"own.fuzz.job","params":{"a":[1,"b",null]}}'
  '10 {"job":"HHHHHHHHHHHHHHHH"}'
  '9 {"name":"own.fuzz.job","params":{}}'
  '12 {"values":{"a":[1,"b",null],"b":-0.0,"c":null}}'
  '11 {"keys":["a","none"]}'
  '11 {}'
  '13 {}'
  '14 {"root":"HHHHHHHHHHHHHHHH","path":"","after":null}'
  '13 {}'
  '14 {"root":"HHHHHHHHHHHHHHHH","path":"folder","after":"a"}'
  '13 {}'
  '15 {"root":"HHHHHHHHHHHHHHHH","path":"a.txt","offset":3,"length":9}'
  '13 {}'
  '16 {"root":"HHHHHHHHHHHHHHHH","path":"a.txt","line":1,"column":0,"length":3}'
  '17 {"document":"DDDDDDDDDDDDDDDD","revision":1,"start":2,"end":6}'
  '18 {}'
  '19 {"marks":[{"offset":7,"seen":9,"state":"s"}],"again":false}'
)

# What the plugin writes where the host asks it for a workspace, after the bits of
# the call in plugin.c.
answers=(
  '50 {"workspaces":[{"id":"home","title":"Home"},{"id":"b","title":"B"}]}'
  '60 {"title":"Home","roots":["/home/a","/b"]}'
  '70 {"workspace":"home"}'
)

for file in "$golden"/*; do
  name=$(basename "$file")
  [[ "$target" != library ]] || break
  payload "$file" >"$corpus/$name"
  [[ "$target" == host_* ]] || continue
  # What the payload is, as a request and as the output of a call: 1, a transform;
  # 2, a highlighter; 3 and 4, a view and a panel.
  calls=() flags=03 kind=0
  case "$(tr -d ' \n\0' <"$corpus/$name" | head -c 4)" in
  PEDT) kind=1 calls=(1) ;;
  PHLT) calls=(2) ;;
  PRND) kind=2 flags=12 calls=(3 4) ;;
  '{"po') kind=3 flags=00 ;;
  '{"pa') flags=00 calls=(3) ;;
  esac
  mv "$corpus/$name" "$corpus/payload"
  for call in "${calls[@]}"; do
    { printf '%b' "\\x${call}0" && step 1 "$flags" 0 "$corpus/payload"; } >"$corpus/$name-$call"
    { printf '%b' "\\x${call}0" && step 6 "$flags" "$kind" "$corpus/payload" && look; } \
      >"$corpus/$name-$call-request"
  done
  { printf '\x00' && step 6 "$flags" "$kind" "$corpus/payload" && look; } >"$corpus/$name"
  rm "$corpus/payload"
done
if [[ "$target" == host_* ]]; then
  before=''
  for index in "${!requests[@]}"; do
    request=${requests[index]}
    # In `activate`, in a command, in a job, in `deactivate` and for an event.
    for mode in 01 00 04 08 80; do
      {
        printf '%b' "\\x$mode"
        if [[ $mode == 80 ]]; then
          # The end of a job is the event, for a plugin does not get its own.
          step 6 00 9 '{"name":"own.fuzz.job","params":{}}'
        fi
        [[ -z "$before" ]] || step 6 00 "${before%% *}" "${before#* }"
        step 6 00 "${request%% *}" "${request#* }"
        [[ $mode != 04 ]] || step 6 00 9 '{"name":"own.fuzz.job","params":{}}'
        look
      } >"$corpus/request-$index-$mode"
    done
    before=$request
  done
  for answer in "${answers[@]}"; do
    { printf '%b' "\\x${answer%% *}" && step 1 00 0 "${answer#* }"; } >"$corpus/answer-${answer%% *}"
  done
fi

if [[ "$target" == host_balance ]]; then
  PLEAT_FUZZ_CORPUS=$PWD/$corpus cargo test --locked --test balance
  exit
fi

longest=8191
if [[ "$target" == library ]]; then
  # The plugin of the other targets.
  longest=32768
  clang=(clang -std=c11 -O1 -I ../include plugin.c)
  linkers=$(rustc --print target-libdir)/../bin/gcc-ld
  "${clang[@]}" -shared -fPIC -fvisibility=hidden -Wl,-z,noseparate-code -s -o "$corpus/linux"
  "${clang[@]}" --target=wasm32 -mcpu=mvp -ffreestanding -nostdlib -Wl,--no-entry \
    "-fuse-ld=$linkers/wasm-ld" -o "$corpus/module"
fi

# Runs the target. More memory than this, or more time for one input, is a finding
# too. Usage: run <option>...
run() {
  cargo fuzz run "$target" "$corpus" -- -max_len="$longest" -dict=abi.dict \
    -rss_limit_mb=4096 -timeout=60 -print_final_stats=1 "$@"
}
if [[ "$target" == host_native ]]; then
  # One host runs all inputs, and what it keeps makes the fuzzer look for leaks
  # after each one, which takes most of the time. So that comes at the end, for
  # the inputs that were worth keeping.
  run -max_total_time="$seconds" -detect_leaks=0
  run -runs=0
else
  run -max_total_time="$seconds"
fi

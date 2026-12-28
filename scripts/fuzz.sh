#!/usr/bin/env bash
# Fuzzes one entry point of the plugin ABI under AddressSanitizer (AC-021). A
# finding ends it with an error and leaves its input in fuzz/artifacts.
#
# Usage: scripts/fuzz.sh <target> <seconds>
#   <target>  records, manifest, or a function of the host as a WASM or a
#             native plugin calls it, such as host_wasm:request
#
# Needs Linux, cargo-fuzz, clang and a nightly toolchain in RUSTUP_TOOLCHAIN.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../fuzz"

target=${1%%:*}
seconds=$2
export PLEAT_FUZZ_FUNCTION=${1#*:}
[[ "$1" == *:* ]] || PLEAT_FUZZ_FUNCTION=request
golden=../docs/abi/golden
corpus="corpus/$target-$PLEAT_FUZZ_FUNCTION"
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
  printf '%b' "\\x0$1\\x0$2\\x$(printf '%02x' "$3")\\x00"
  word 0
  word "$size"
  if [[ -f "$4" ]]; then cat "$4"; else printf '%s' "$4"; fi
}

# Prints the steps after a request: the function of this run, then a look at the
# result.
look() {
  printf '\x80\x00\x00\x00'
  word 0
  word 64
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
  '3 {"point":"theme","id":"own.fuzz.theme","title":"T","appearance":"dark","tokens":{"text":"#e8e6e3","selection":"#3a4a5e80"}}'
  '3 {"point":"panel","id":"own.fuzz.panel","title":"T","styles":["text"],"side":"right"}'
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

for file in "$golden"/*; do
  name=$(basename "$file")
  payload "$file" >"$corpus/$name"
  [[ "$target" == host_* ]] || continue
  case "$name" in
  *edit*) kind=1 ;;
  *render* | *root-row* | *nested-button* | *empty-paragraph*) kind=2 ;;
  *register*) kind=3 ;;
  *) kind=0 ;;
  esac
  # With the document of the call and a header that fits.
  steps="$(mktemp)"
  { printf '\x00' && step 6 3 "$kind" "$corpus/$name" && look; } >"$steps"
  mv "$steps" "$corpus/$name"
done
if [[ "$target" == host_* ]]; then
  before=''
  for index in "${!requests[@]}"; do
    request=${requests[index]}
    # In the start of the plugin, in its command, and in a job of it.
    for mode in 1 0 4; do
      {
        printf '%b' "\\x0$mode"
        [[ -z "$before" ]] || step 6 0 "${before%% *}" "${before#* }"
        step 6 0 "${request%% *}" "${request#* }"
        [[ $mode != 4 ]] || step 6 0 9 '{"name":"own.fuzz.job","params":{}}'
        look
      } >"$corpus/request-$index-$mode"
    done
    before=$request
  done
fi

# Runs the target. A step and its input can be 8,192 bytes long. More memory than
# this, or more time for one input, is a finding too. Usage: run <option>...
run() {
  cargo fuzz run "$target" "$corpus" -- -max_len=8191 -dict=abi.dict \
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

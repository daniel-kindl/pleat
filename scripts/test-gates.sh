#!/usr/bin/env bash
# Tests for size-gate.sh, instruction-gate.sh and perf-exception.sh. Usage: scripts/test-gates.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
failures=0

expect() {
  local want="$1" name="$2" got=0
  shift 2
  "$@" > /dev/null 2>&1 || got=$?
  if [[ "$got" == "$want" ]]; then
    echo "ok   $name"
  else
    echo "FAIL $name: exit $got, want $want"
    failures=$((failures + 1))
  fi
}

sized() { head -c "$2" /dev/zero > "$tmp/$1"; echo "$tmp/$1"; }

# size-gate.sh
expect 0 "size: no baseline" "$here/size-gate.sh" "$(sized a 1000)"
expect 0 "size: +5% passes" "$here/size-gate.sh" "$(sized b 1050)" "$(sized base 1000)"
expect 2 "size: +6% flags" "$here/size-gate.sh" "$(sized c 1060)" "$tmp/base"
expect 1 "size: above ceiling" "$here/size-gate.sh" "$(sized d 20000001)"
expect 1 "size: missing binary" "$here/size-gate.sh" "$tmp/missing"

# instruction-gate.sh, with a stub for cargo: the base run (--save-baseline)
# prints BASE_IR, the head run prints HEAD_IR and exits HEAD_EXIT.
cat > "$tmp/cargo" <<'STUB'
#!/usr/bin/env bash
if [[ " $* " == *" --save-baseline=base "* ]]; then
  printf 'kernel::kernel::move_by_word start:\n  Instructions:  %s|N/A\n' "${BASE_IR:-100}"
  exit 0
fi
printf 'kernel::kernel::move_by_word start:\n  Instructions:  %s|100\n' "${HEAD_IR:-100}"
exit "${HEAD_EXIT:-0}"
STUB
chmod +x "$tmp/cargo"
mkdir -p "$tmp/gate-head" "$tmp/gate-base/crates/pleat-kernel/benches"
touch "$tmp/gate-base/crates/pleat-kernel/benches/kernel.rs"
gate() { env CARGO="$tmp/cargo" "$@" "$here/instruction-gate.sh" "$tmp/gate-head" "$tmp/gate-base"; }
expect 0 "instructions: within limit" gate HEAD_IR=105
expect 2 "instructions: over limit" gate HEAD_IR=106 HEAD_EXIT=3
expect 1 "instructions: head build fails" gate HEAD_EXIT=101
expect 1 "instructions: head count of 0" gate HEAD_IR=0
expect 1 "instructions: base count of 0" gate BASE_IR=0
expect 0 "instructions: base without benchmarks" env CARGO="$tmp/cargo" "$here/instruction-gate.sh" "$tmp/gate-head" "$tmp/gate-head"
expect 0 "instructions: no base" env CARGO="$tmp/cargo" "$here/instruction-gate.sh" "$tmp/gate-head"

# perf-exception.sh entry
entry() { printf '%s\n' "$3" | "$here/perf-exception.sh" entry "$1" "$2"; }
expect 0 "entry: full row" entry 42 "Binary size" "+| 2026-12-15 | #42 | Binary size, Linux x64 | 1 | 2 | +100% | first dependency |"
expect 0 "entry: apostrophe in rationale" entry 42 "Binary size" "+| 2026-12-15 | #42 | Binary size | 1 | 2 | +100% | the owner's call |"
expect 0 "entry: instructions row" entry 42 "Instructions" "+| 2026-12-21 | #42 | Instructions, move_by_word | 1 | 2 | +100% | reason |"
expect 1 "entry: bare mention" entry 42 "Binary size" "+#42"
expect 1 "entry: empty rationale" entry 42 "Instructions" "+| 2026-12-21 | #42 | Instructions, move_by_word | 1 | 2 | +100% |  |"
expect 1 "entry: other pull request" entry 42 "Binary size" "+| 2026-12-15 | #421 | Binary size | 1 | 2 | +100% | reason |"
expect 1 "entry: removed row" entry 42 "Binary size" "-| 2026-12-15 | #42 | Binary size | 1 | 2 | +100% | reason |"
expect 1 "entry: row for another metric" entry 42 "Instructions" "+| 2026-12-21 | #42 | Binary size, Linux x64 | 1 | 2 | +100% | reason |"
expect 1 "entry: no metric given" "$here/perf-exception.sh" entry 42

# perf-exception.sh approval
approval() {
  printf '%s' "$1" > "$tmp/reviews.json"
  printf '%s' "$2" > "$tmp/comments.json"
  REVIEWS_JSON="$tmp/reviews.json" COMMENTS_JSON="$tmp/comments.json" \
    "$here/perf-exception.sh" approval 42 owner HEADSHA "${3:-owner}"
}
expect 0 "approval: owner review of head" approval '[{"user":{"login":"owner"},"state":"APPROVED","commit_id":"HEADSHA"}]' '[]'
expect 1 "approval: owner review of old commit" approval '[{"user":{"login":"owner"},"state":"APPROVED","commit_id":"OLD"}]' '[]'
expect 1 "approval: review dismissed later" approval '[{"user":{"login":"owner"},"state":"APPROVED","commit_id":"HEADSHA"},{"user":{"login":"owner"},"state":"DISMISSED","commit_id":"HEADSHA"}]' '[]'
expect 1 "approval: other user" approval '[{"user":{"login":"someone"},"state":"APPROVED","commit_id":"HEADSHA"}]' '[]'
expect 0 "approval: owner comment for head" approval '[]' '[{"user":{"login":"owner"},"body":"perf-exception approved HEADSHA"}]'
expect 0 "approval: owner comment with phrase on its own line" approval '[]' '[{"user":{"login":"owner"},"body":"Accepted.\r\n  perf-exception approved HEADSHA  \r\n"}]'
expect 1 "approval: quoted error message" approval '[]' '[{"user":{"login":"owner"},"body":"CI says: perf-exception approved HEADSHA, then re-run"}]'
expect 1 "approval: comment with null body" approval '[]' '[{"user":{"login":"owner"},"body":null}]'
expect 1 "approval: owner comment for old head" approval '[]' '[{"user":{"login":"owner"},"body":"perf-exception approved OLD"}]'
expect 1 "approval: owner comment on another author's pull request" approval '[]' '[{"user":{"login":"owner"},"body":"perf-exception approved HEADSHA"}]' someone
expect 0 "approval: review on another author's pull request" approval '[{"user":{"login":"owner"},"state":"APPROVED","commit_id":"HEADSHA"}]' '[]' someone
expect 1 "approval: comment by other user" approval '[]' '[{"user":{"login":"someone"},"body":"perf-exception approved HEADSHA"}]'

if (( failures > 0 )); then
  echo "$failures test(s) failed"
  exit 1
fi
echo "all tests passed"

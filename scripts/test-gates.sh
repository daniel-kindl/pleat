#!/usr/bin/env bash
# Tests for size-gate.sh, instruction-gate.sh, perf-exception.sh, check-lock.sh
# written-paths.sh, foreign-writes.sh and check-linkage.sh. Usage: scripts/test-gates.sh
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

# The same for an archive, whose size is the one of the files in it.
packed() {
  mkdir -p "$tmp/$1/plugins"
  head -c 400 /dev/zero > "$tmp/$1/pleat"
  head -c "$(($2 - 400))" /dev/zero > "$tmp/$1/plugins/search.wasm"
  tar -C "$tmp" -c "$1" | gzip > "$tmp/$1.tar.gz"
  echo "$tmp/$1.tar.gz"
}
expect 0 "archive: no baseline" "$here/size-gate.sh" "$(packed one 1000)"
expect 0 "archive: +5% passes" "$here/size-gate.sh" "$(packed two 1050)" "$tmp/one.tar.gz"
expect 2 "archive: +6% flags" "$here/size-gate.sh" "$(packed three 1060)" "$tmp/one.tar.gz"
expect 0 "archive: above the ceiling of the program" "$here/size-gate.sh" "$(packed four 50000000)"
expect 1 "archive: above its ceiling" "$here/size-gate.sh" "$(packed five 50000001)"
expect 1 "archive: missing baseline" "$here/size-gate.sh" "$tmp/one.tar.gz" "$tmp/missing.tar.gz"
echo broken > "$tmp/broken.tar.gz"
expect 1 "archive: broken" "$here/size-gate.sh" "$tmp/broken.tar.gz"

# check-linkage.sh: the libraries that the program may need.
expect 0 "linkage: Linux" "$here/check-linkage.sh" --names linux libc.so.6 libxcb.so.1
expect 0 "linkage: Windows" "$here/check-linkage.sh" --names windows KERNEL32.dll api-ms-win-core-synch-l1-2-0.dll
for name in libxcb-pleat.so.99 libxcb.so.2 libz.so.1 libcxso.6; do
  expect 1 "linkage: $name" "$here/check-linkage.sh" --names linux libc.so.6 "$name"
done
for name in api-ms-win-core-pleat.dll api-ms-win-crt-runtime-l1-1-0.dll vulkan-1.dll; do
  expect 1 "linkage: $name" "$here/check-linkage.sh" --names windows kernel32.dll "$name"
done

# written-paths.sh: what a trace of strace says that a program wrote.
writes() {
  local name="$1" want="$2" got
  printf '%s\n' "$3" > "$tmp/trace"
  got="$("$here/written-paths.sh" "$tmp/trace" | tr '\n' ' ')"
  if [[ "$got" == "$want" ]]; then
    echo "ok   writes: $name"
  else
    echo "FAIL writes: $name: $got, want $want"
    failures=$((failures + 1))
  fi
}
writes "a read" "" '7 openat(AT_FDCWD</w>, "/a", O_RDONLY|O_CLOEXEC) = 3</a>'
writes "a failed write" "" '7 mkdir("/a", 0777) = -1 EEXIST (File exists)'
writes "a new file" "/a /a " '7 openat(AT_FDCWD</w>, "/a", O_WRONLY|O_CREAT, 0666) = 3</a>'
writes "a new file behind a link" "/b/c /a/c " '7 openat(AT_FDCWD</w>, "/a/c", O_WRONLY|O_CREAT, 0666) = 3</b/c>'
writes "both paths" "/in /out " '7 rename("/in", "/out") = 0'
for call in rmdir creat chmod lchown utime utimes setxattr removexattr mknod truncate; do
  writes "$call" "/a " "7 $call(\"/a\", 0) = 0"
done
for call in fchmodat fchownat unlinkat futimesat; do
  writes "$call with a folder" "/f/a " "7 $call(5</f>, \"a\", 0) = 0"
done
writes "a file descriptor" "/a " '7 fchmod(5</a>, 0600) = 0'
writes "times of a file descriptor" "/a " '7 utimensat(5</a>, NULL, [UTIME_NOW, UTIME_OMIT], 0) = 0'
writes "attributes of a file descriptor" "/a " '7 fsetxattr(5</a>, "system.posix_acl_access", "\2\0", 28, 0) = 0'
writes "attributes of a path" "/a " '7 setxattr("/a", "user.b", "c", 1, 0) = 0'
writes "a socket with a file" "/a " '7 bind(5<socket:[1]>, {sa_family=AF_UNIX, sun_path="/a"}, 110) = 0'
writes "a socket without a file" "" '7 bind(5<socket:[1]>, {sa_family=AF_UNIX, sun_path=@"a"}, 110) = 0'
writes "an unknown call" "/a " '7 paint("/a") = 0'
writes "calls of two threads" "/b " '7 mkdir("/a", 0777 <unfinished ...>
8 mkdir("/b", 0777 <unfinished ...>
7 <... mkdir resumed>) = -1 EEXIST (File exists)
8 <... mkdir resumed>) = 0'
writes "a call without an end" "/a " '7 rmdir("/a" <unfinished ...>'

# foreign-writes.sh: what Pleat in /p may write, with the document /d/one.rs.
foreign() {
  local want="$1" name="$2" path
  shift 2
  {
    echo '7 rename("/d/.pleat-7-0.pleat-save", "/d/one.rs") = 0'
    for path in "$@"; do echo "7 mkdir(\"$path\", 0777) = 0"; done
  } > "$tmp/trace"
  expect "$want" "foreign: $name" "$here/foreign-writes.sh" "$tmp/trace" /p /home/.cache /d/one.rs
}
foreign 0 "a save"
foreign 0 "its own files, caches and devices" /p /p/data/a /home/.cache/fontconfig/a \
  /home/.cache/mesa_shader_cache_db/a /dev/dri/card0 /proc/self/task/7/comm /proc/7/task/8/comm
for path in /d /d/two.rs /d/one.rs.bak /d/.pleat-recovery /d/sub/.pleat-7-0.pleat-save /pleat \
  /p/../a /dev/shm/a /proc/self/root/tmp/a /proc/7/root/a /proc/self/task/7/root/tmp/comm /home/.cache/pleat /home/.config/fontconfig/a /tmp/a a; do
  foreign 1 "$path" "$path"
done
{
  echo '7 rename("/d/.pleat-7-0.pleat-save", "/d/one.rs") = 0'
  echo '7 openat(AT_FDCWD</w>, "/p/data/log", O_WRONLY|O_CREAT, 0666) = 3</outside/log>'
} > "$tmp/trace"
expect 1 "foreign: a link out of its folder" "$here/foreign-writes.sh" "$tmp/trace" /p /home/.cache /d/one.rs
echo '7 mkdir("/p/data", 0777) = 0' > "$tmp/trace"
expect 1 "foreign: no save" "$here/foreign-writes.sh" "$tmp/trace" /p /home/.cache /d/one.rs

# instruction-gate.sh, with a stub for cargo that acts as iai-callgrind: a
# base run (--save-baseline=base) stores BASE_IR under --home; a head run with
# --baseline=base compares HEAD_IR with it and exits 3 above the limit, which
# it reads from --callgrind-limits=ir=<n>%. HEAD_FAIL=<code> fails the head
# build. Any other command line fails, so the gate's arguments are checked.
cat > "$tmp/cargo" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1 $2 $3 $4 $5 $6 $7" == "bench -p pleat-kernel-bench --bench kernel --locked --" ]] || exit 90
shift 7
home="" save="" baseline="" limit=""
for arg in "$@"; do
  case "$arg" in
    --home=*) home="${arg#--home=}" ;;
    --save-baseline=base) save=1 ;;
    --baseline=base) baseline=1 ;;
    --callgrind-limits=ir=*%) limit="${arg#--callgrind-limits=ir=}"; limit="${limit%\%}" ;;
    *) exit 91 ;;
  esac
done
[[ -n "$home" ]] || exit 92
mkdir -p "$home"
# Each run must happen in its own tree: the base run in gate-base, the head
# run in gate-head.
if [[ -n "$save" ]]; then
  [[ "$PWD" == */gate-base ]] || exit 94
  printf 'kernel::kernel::move_by_word start:\n  Instructions:  %s|N/A\n' "${BASE_IR:-100}"
  echo "${BASE_IR:-100}" > "$home/base"
  exit 0
fi
[[ "$PWD" == */gate-head ]] || exit 95
[[ -z "${HEAD_FAIL:-}" ]] || exit "$HEAD_FAIL"
ir="${HEAD_IR:-100}"
if [[ -z "$baseline" ]]; then
  printf 'kernel::kernel::move_by_word start:\n  Instructions:  %s|N/A\n' "$ir"
  exit 0
fi
[[ -f "$home/base" && -n "$limit" ]] || exit 93
base="$(cat "$home/base")"
printf 'kernel::kernel::move_by_word start:\n  Instructions:  %s|%s\n' "$ir" "$base"
if (( ir * 100 > base * (100 + limit) )); then exit 3; fi
STUB
chmod +x "$tmp/cargo"
mkdir -p "$tmp/gate-head" "$tmp/gate-base/crates/pleat-kernel-bench/benches"
touch "$tmp/gate-base/crates/pleat-kernel-bench/benches/kernel.rs"
gate() { env CARGO="$tmp/cargo" "$@" "$here/instruction-gate.sh" "$tmp/gate-head" "$tmp/gate-base"; }
expect 0 "instructions: +5% passes" gate HEAD_IR=105
expect 2 "instructions: +6% flags" gate HEAD_IR=106
expect 2 "instructions: +6% on a larger base flags" gate BASE_IR=1000 HEAD_IR=1060
expect 1 "instructions: head build fails" gate HEAD_FAIL=101
expect 1 "instructions: head count of 0" gate HEAD_IR=0
expect 1 "instructions: base count of 0" gate BASE_IR=0
expect 0 "instructions: base without benchmarks" env CARGO="$tmp/cargo" HEAD_IR=200 "$here/instruction-gate.sh" "$tmp/gate-head" "$tmp/gate-head"
expect 0 "instructions: no base" env CARGO="$tmp/cargo" HEAD_IR=200 "$here/instruction-gate.sh" "$tmp/gate-head"

# perf-exception.sh entry
entry() { printf '%s\n' "$3" | "$here/perf-exception.sh" entry "$1" "$2"; }
expect 0 "entry: full row" entry 42 "Binary size" "+| 2026-12-15 | #42 | Binary size, Linux x64 | 1 | 2 | +100% | first dependency |"
expect 0 "entry: apostrophe in rationale" entry 42 "Binary size" "+| 2026-12-15 | #42 | Binary size | 1 | 2 | +100% | the owner's call |"
expect 0 "entry: instructions row" entry 42 "Instructions" "+| 2026-12-21 | #42 | Instructions, move_by_word | 1 | 2 | +100% | reason |"
expect 0 "entry: wall-clock row" entry 42 "cold_startup_p95" "+| 2026-12-28 | #42 | cold_startup_p95 | 1 | 2 | +100% | reason |"
expect 1 "entry: wall-clock row without rationale" entry 42 "cold_startup_p95" "+| 2026-12-28 | #42 | cold_startup_p95 | 1 | 2 | +100% |  |"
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

# perf-exception.sh check: the entry and the approval together, as CI runs it.
check() {
  printf '%s' "$1" > "$tmp/reviews.json"
  printf '[]' > "$tmp/comments.json"
  printf '%s\n' "$3" | REVIEWS_JSON="$tmp/reviews.json" COMMENTS_JSON="$tmp/comments.json" \
    "$here/perf-exception.sh" check 42 "$2" owner HEADSHA owner
}
approved='[{"user":{"login":"owner"},"state":"APPROVED","commit_id":"HEADSHA"}]'
row='+| 2026-12-21 | #42 | Instructions, move_by_word | 1 | 2 | +100% | reason |'
expect 0 "check: approved row for the metric" check "$approved" Instructions "$row"
expect 1 "check: approved row without a rationale" check "$approved" Instructions "+| 2026-12-21 | #42 | Instructions, move_by_word | 1 | 2 | +100% |  |"
expect 0 "check: approved row for the distribution" check "$approved" "Distribution size" "+| 2026-12-28 | #42 | Distribution size, Linux x64 | 1 | 2 | +100% | reason |"
expect 1 "check: row without approval" check '[]' Instructions "$row"
expect 1 "check: approved row for another metric" check "$approved" Instructions "+| 2026-12-21 | #42 | Binary size, Linux x64 | 1 | 2 | +100% | reason |"

# check-lock.sh, in a repository whose commit has the lock of a base.
locked() {
  local name="$1" version="$2"; shift 2
  printf '[[package]]\nname = "%s"\nversion = "%s"\n' "$name" "$version"
  printf 'source = "registry+https://example.org"\ndependencies = [\n'
  printf ' "%s",\n' "$@"
  printf ']\n\n'
}
resvg() { locked resvg 0.49.0 log "$@"; }
swash() { locked swash 0.2.10 "skrifa $1" yazi; }
oo7() { locked oo7 0.7.3 "$@" zeroize; }
other() { locked other 1.0.0 "$@" zeroize; }
unix() { locked accesskit_unix 0.22.1 "$@" zeroize; }
older() { locked older 1.0.0 "$@" zeroize; }
# The approved update moves oo7 to a zbus 6 and accesskit_unix to a zbus 5, and
# no other crate.
six() { oo7 "zbus 6.10.0"; other "zbus 6.9.0"; }
five() { unix "zbus 5.19.2"; older "zbus 5.19.0"; }
moved() { six; five; }
lock="$tmp/lock"
git init -q "$lock"
{ resvg usvg; swash 0.40.0; oo7 "zbus 6.9.0"; other "zbus 6.9.0"; unix "zbus 5.19.0"; older "zbus 5.19.0"; } > "$lock/Cargo.lock"
git -C "$lock" add Cargo.lock
git -C "$lock" -c user.name=test -c user.email=test@example.org -c commit.gpgsign=false commit -qm base
check_lock() { cat > "$lock/Cargo.lock"; (cd "$lock" && "$here/check-lock.sh" HEAD); }
expect 0 "lock: unchanged" check_lock < <(resvg usvg; swash 0.40.0; moved)
expect 0 "lock: a new dependency" check_lock < <(resvg rgb usvg; swash 0.40.0; moved)
expect 1 "lock: another version" check_lock < <(resvg usvg; swash 0.44.0; moved)
expect 1 "lock: a lost dependency" check_lock < <(resvg; swash 0.40.0; moved)
expect 1 "lock: the approved update is not made" check_lock < <(resvg usvg; swash 0.40.0; oo7 "zbus 6.9.0"; other "zbus 6.9.0"; five)
expect 1 "lock: the update to another version" check_lock < <(resvg usvg; swash 0.40.0; oo7 "zbus 6.11.0"; other "zbus 6.9.0"; five)
expect 1 "lock: the updated dependency is lost" check_lock < <(resvg usvg; swash 0.40.0; oo7; other "zbus 6.9.0"; five)
expect 1 "lock: the update in another crate" check_lock < <(resvg usvg; swash 0.40.0; oo7 "zbus 6.10.0"; other "zbus 6.10.0"; five)
expect 1 "lock: the older update is not made" check_lock < <(resvg usvg; swash 0.40.0; six; unix "zbus 5.19.0"; older "zbus 5.19.0")
expect 1 "lock: the older update to another version" check_lock < <(resvg usvg; swash 0.40.0; six; unix "zbus 5.19.1"; older "zbus 5.19.0")
expect 1 "lock: the older update in another crate" check_lock < <(resvg usvg; swash 0.40.0; six; unix "zbus 5.19.2"; older "zbus 5.19.2")

if (( failures > 0 )); then
  echo "$failures test(s) failed"
  exit 1
fi
echo "all tests passed"

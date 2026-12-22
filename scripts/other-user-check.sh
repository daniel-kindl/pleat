#!/usr/bin/env bash
# Checks that another user on the same machine gets nothing through the
# endpoint of a Pleat installation (plan increment 8f, R-047, AC-047, Linux):
# 1. A launch whose endpoint another user holds shows an error, does not run,
#    and sends that user no byte.
# 2. Another user's launch against a running Pleat fails, forwards nothing
#    and gets no byte.
# The other user's side is a plain socket client, which checks nothing: only
# Pleat's own checks keep the data in.
# Usage: scripts/other-user-check.sh <pleat binary> <hold example> <other user>
# Needs python3, sha256sum, and root or sudo without a password to run
# commands as the other user. It never needs a display: no launch here gets
# as far as a window.
set -euo pipefail

usage='usage: other-user-check.sh <pleat binary> <hold example> <other user>'
pleat=${1:?$usage}
hold=${2:?$usage}
other=${3:?$usage}
if [[ $(id -un) == "$other" ]]; then
  echo "other-user-check: FAIL: run it as a user other than $other" >&2
  exit 1
fi

as_other() {
  if [[ $(id -u) == 0 ]]; then
    runuser -u "$other" -- "$@"
  else
    sudo -n -u "$other" -- "$@"
  fi
}

work=$(mktemp -d)
pids=()
cleanup() {
  local pid
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  rm -rf "$work"
}
trap cleanup EXIT
fail() {
  echo "other-user-check: FAIL: $1" >&2
  cat "$work"/*.log >&2 || true
  exit 1
}
wait_for() { # wait_for <text> <log>
  local tries=100
  while ((tries-- > 0)); do
    if grep -q "$1" "$2" 2>/dev/null; then return; fi
    sleep 0.1
  done
  fail "no '$1' in $2"
}

# An installation both users can read.
chmod 755 "$work"
installation=$work/installation
mkdir -m 755 "$installation"
cp "$pleat" "$installation/pleat"
chmod 755 "$installation/pleat"
printf 'secret name\n' >"$work/secret-document.txt"
name=pleat-1-$(printf '%s' "$(realpath "$installation")" | sha256sum | cut -d ' ' -f 1)

# 1. The other user holds the endpoint and prints how many bytes it gets.
as_other python3 -c '
import socket, sys
server = socket.socket(socket.AF_UNIX)
server.bind("\0" + sys.argv[1])
server.listen()
print("squatting", flush=True)
while True:
    client = server.accept()[0]
    client.settimeout(5)
    got = b""
    try:
        while chunk := client.recv(4096):
            got += chunk
    except OSError:
        pass
    print("squatter got", len(got), "bytes", flush=True)
' "$name" >"$work/squatter.log" 2>&1 &
squatter=$!
pids+=("$squatter")
wait_for squatting "$work/squatter.log"
status=0
timeout 30 "$installation/pleat" "$work/secret-document.txt" >"$work/launch.log" 2>&1 || status=$?
((status == 1)) || fail "the launch ended with status $status, not 1"
grep -q 'another user' "$work/launch.log" || fail "the launch did not name another user"
wait_for 'squatter got' "$work/squatter.log"
if grep -q 'squatter got [1-9]' "$work/squatter.log"; then
  fail "the other user received application data"
fi
[[ $(ls "$installation") == pleat ]] || fail "the launch wrote to the installation"
as_other pkill -u "$other" -f "$name" || true
wait "$squatter" 2>/dev/null || true

# 2. This user holds it; the other user sends a complete, valid request.
"$hold" "$installation" >"$work/hold.log" 2>&1 &
pids+=("$!")
wait_for "holding $name" "$work/hold.log"
as_other python3 -c '
import socket, struct, sys
client = socket.socket(socket.AF_UNIX)
client.settimeout(10)
client.connect("\0" + sys.argv[1])
got = b""
try:
    client.sendall(struct.pack("<II", 1, 9) + b"/tmp/evil")
    while chunk := client.recv(4096):
        got += chunk
except (BrokenPipeError, ConnectionResetError):
    pass
print("intruder got", len(got), "bytes", flush=True)
' "$name" >"$work/intruder.log" 2>&1 || fail "the connection was not closed"
grep -q 'intruder got 0 bytes' "$work/intruder.log" || fail "the other user got an answer"
status=0
as_other timeout 30 "$installation/pleat" /tmp/evil >"$work/other-launch.log" 2>&1 || status=$?
((status == 1)) || fail "the other user's launch ended with status $status, not 1"
grep -q 'another user' "$work/other-launch.log" || fail "the other user's launch did not say why"
# The endpoint still works for its own user, and saw only that request.
timeout 30 "$installation/pleat" "$work/secret-document.txt" >"$work/own.log" 2>&1 ||
  fail "this user's launch was not forwarded"
wait_for secret-document "$work/hold.log"
if grep -q evil "$work/hold.log"; then fail "the other user's request was taken"; fi
echo "other-user-check: ok: another user cannot forward or receive application data"

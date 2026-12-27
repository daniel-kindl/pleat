#!/usr/bin/env bash
# Starts Pleat from its portable archive, as a user does: unpacked, with the
# pleat.toml and the plugins that are in it and no other setting. Each bundled
# plugin must do its work. Then the folder moves, and the settings, the session
# and the workspace must be there (spec R-001, R-002; plan increment 15a).
#
# Usage: scripts/smoke-archive.sh <archive of scripts/package.sh>
# Runs on the display of the environment, as scripts/smoke.sh does: wrap it in
# display-check.sh for a headless one.
set -euo pipefail
archive=${1:?usage: smoke-archive.sh <archive>}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

program=pleat
unpack() {
  mkdir "$1"
  if [[ $program == pleat.exe ]]; then
    "$SYSTEMROOT/System32/tar.exe" -x -f "$(native_path "$archive")" -C "$(native_path "$1")"
  else
    tar -x -f "$archive" -C "$1"
  fi
}
native_path() { printf '%s\n' "$1"; }
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    compositor=Windows program=pleat.exe
    native_path() { cygpath -w "$1"; }
    ;;
  *)
    compositor=X11
    [[ -z ${WAYLAND_DISPLAY:-} ]] || compositor=Wayland
    ;;
esac
unpack "$work/first"
name=$(basename "$archive")
name=${name%.zip}
name=${name%.tar.gz}
if [[ $(ls "$work/first") != "$name" ]]; then
  echo "smoke-archive: FAIL: the archive does not hold the one folder $name" >&2
  exit 1
fi
installation=$work/first/$name
files=$(cd "$installation" && find . -type f | LC_ALL=C sort | tr '\n' ' ')
expected="./LICENSE ./THIRD-PARTY-NOTICES.txt ./$program ./pleat.toml ./plugins/file-explorer.wasm ./plugins/markdown.wasm ./plugins/search.wasm ./plugins/syntax-highlight.wasm ./plugins/workspace.wasm "
if [[ $files != "$expected" ]]; then
  echo "smoke-archive: FAIL: the archive holds other files: $files" >&2
  exit 1
fi

# The notices name what is in the program, in a plugin and in the standard library
# of Rust (AC-043).
for package in 'gpui ' 'wasmi ' 'pulldown-cmark ' 'regex-automata ' 'hashbrown-.*standard library' \
  'addr2line (in the Rust standard library'; do
  if ! grep -q "^$package" "$installation/THIRD-PARTY-NOTICES.txt"; then
    echo "smoke-archive: FAIL: the notices do not name $package" >&2
    exit 1
  fi
done
# It builds others and is not in the archive.
if grep -q '^cc [0-9]' "$installation/THIRD-PARTY-NOTICES.txt"; then
  echo "smoke-archive: FAIL: the notices name a crate that only builds others" >&2
  exit 1
fi

# Starts the installation with one script and no other setting than that. A driven
# run keeps its session, folders and data of plugins only in files that a variable
# names: with keep=yes, they are the ones that Pleat has without a script.
# Usage: start <case> [file]
start() {
  local case=$1 status=0 kept=() data
  shift
  if [[ ${keep:-} == yes ]]; then
    data=$(native_path "$installation/data")
    kept=(PLEAT_SESSION_FILE="$data/session.toml" PLEAT_FOLDERS_FILE="$data/folders.toml"
      PLEAT_PLUGIN_DATA="$data/plugins")
  fi
  {
    printf 'compositor %s\n' "$compositor"
    cat "$here/../tests/smoke/$case.script"
  } >"$work/$case.script"
  # shellcheck disable=SC2046 # The names of variables are words.
  env $(env | sed -n 's/^\(PLEAT_[A-Z_]*\)=.*/-u \1/p') PLEAT_SMOKE_SCRIPT="$(native_path "$work/$case.script")" "${kept[@]}" \
    timeout 180 "$installation/$program" "$@" >"$work/$case.log" 2>&1 || status=$?
  cat "$work/$case.log"
  if ((status != 0)) || ! grep -q -x "smoke: passed ($compositor)" "$work/$case.log"; then
    echo "smoke-archive: FAIL ($case): status $status" >&2
    exit 1
  fi
  if grep -s -E '"level":"(warning|error)"' "$installation"/logs/*.jsonl; then
    echo "smoke-archive: FAIL ($case): the log has a problem" >&2
    exit 1
  fi
  echo "smoke: ok ($compositor, $case)"
}

mkdir -p "$work/documents/notes"
printf 'pub fn one() {}\n' >"$work/documents/one.rs"
printf '# Two\n\nwords\n' >"$work/documents/two.md"
printf 'hay needle\n' >"$work/documents/notes/a.txt"
keep=yes start archive-first "$work/documents/one.rs"
if [[ $(head -n 1 "$work/documents/two.md") != 'x# Two' ]]; then
  echo "smoke-archive: FAIL: the edit was not saved" >&2
  exit 1
fi

mkdir "$work/second"
mv "$installation" "$work/second/moved"
installation=$work/second/moved
printf '\n[ui]\ntheme = "pleat-light"\n' >>"$installation/pleat.toml"
keep=yes start archive-moved

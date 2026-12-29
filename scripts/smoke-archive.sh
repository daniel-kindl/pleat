#!/usr/bin/env bash
# Starts Pleat from its portable archive, as a user does: unpacked, with the
# pleat.toml and the plugins that are in it and no other setting. Each bundled
# plugin must do its work. Then the folder moves, and the settings, the session
# and the workspace must be there (spec R-001, R-002; plan increment 15a). Last,
# each bundled plugin is turned off, deleted and put back, and the installation
# is read-only (15c). Before all that, the release manifest and pleat --verify
# (15e).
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
# On Windows, something can hold a file for a moment after Pleat has ended. That may
# not be a process that Pleat left. Usage: move <from> <to>
move() {
  local tries=1
  [[ $program != pleat.exe ]] || tries=10
  until mv "$1" "$2"; do
    if [[ $program == pleat.exe ]] && tasklist | grep -i '^pleat'; then
      echo "smoke-archive: FAIL: pleat still runs" >&2
      exit 1
    fi
    if ((--tries == 0)); then
      echo "smoke-archive: FAIL: cannot move $1" >&2
      exit 1
    fi
    sleep 1
  done
}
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
signature=
[[ ! -f $installation/release-manifest.toml.minisig ]] || signature="./release-manifest.toml.minisig "
expected="./LICENSE ./THIRD-PARTY-NOTICES.txt ./$program ./pleat.toml ./plugins/file-explorer.wasm ./plugins/markdown.wasm ./plugins/search.wasm ./plugins/syntax-highlight.wasm ./plugins/workspace.wasm ./release-manifest.toml $signature"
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

# The release manifest lists each file but itself, its signature and pleat.toml,
# with its SHA-256 (AC-038a).
listed=$(sed -n 's/^path = "\(.*\)"$/\1/p;s/^sha256 = "\(.*\)"$/\1/p' "$installation/release-manifest.toml" |
  paste -d ' ' - - | awk '{ print $2 "  " $1 }')
found=$(cd "$installation" && find . -type f ! -name pleat.toml ! -name 'release-manifest.toml*' |
  sed 's|^\./||' | LC_ALL=C sort | while read -r file; do
  printf '%s  %s\n' "$(sha256sum <"$file" | cut -d ' ' -f 1)" "$file"
done)
if [[ $listed != "$found" ]]; then
  echo "smoke-archive: FAIL (manifest): the release manifest does not have the files" >&2
  diff <(echo "$listed") <(echo "$found") >&2
  exit 1
fi

# pleat --verify needs no display and writes nothing. Usage: verify <status> <words>
verify() {
  local status=0 before after
  before=$(cd "$installation" && find . | LC_ALL=C sort)
  env -u DISPLAY -u WAYLAND_DISPLAY timeout 60 "$installation/$program" --verify >"$work/verify.log" 2>&1 || status=$?
  cat "$work/verify.log"
  after=$(cd "$installation" && find . | LC_ALL=C sort)
  if ((status != $1)) || ! grep -q -F "$2" "$work/verify.log" || [[ $before != "$after" ]]; then
    echo "smoke-archive: FAIL (verify): status $status, expected $1 and: $2" >&2
    exit 1
  fi
}
if [[ ! -f $here/../docs/trust/release-key.pub ]]; then
  verify 1 'this build has no release key'
elif [[ -z $signature ]]; then
  verify 1 'release-manifest.toml.minisig is missing'
else
  verify 0 'files are as signed'
  cp "$installation/LICENSE" "$work/LICENSE"
  echo changed >>"$installation/LICENSE"
  verify 1 'LICENSE: is not the file of the release'
  cp "$work/LICENSE" "$installation/LICENSE"
fi
echo "smoke: ok (verify)"

# What anyone can check with minisign, with a key of this run (AC-038a).
if command -v minisign >/dev/null; then
  mkdir "$work/sign"
  # minisign 2 makes keys of another kind unless it is told: -E.
  edwards=()
  [[ $(minisign -h 2>&1 || true) != *'Ed25519 key'* ]] || edwards=(-E)
  for key in release other; do
    minisign -G -W "${edwards[@]}" -p "$work/sign/$key.pub" -s "$work/sign/$key.key" >/dev/null
  done
  cp "$installation/release-manifest.toml" "$work/sign/manifest"
  minisign -S -s "$work/sign/release.key" -m "$work/sign/manifest" -x "$work/sign/signature" >/dev/null
  accepts() {
    minisign -V -q -p "$work/sign/$1.pub" -m "$work/sign/manifest" -x "$work/sign/signature" >/dev/null 2>&1
  }
  if ! accepts release || accepts other; then
    echo "smoke-archive: FAIL (minisign): the signature of the manifest" >&2
    exit 1
  fi
  echo '# changed' >>"$work/sign/manifest"
  if accepts release; then
    echo "smoke-archive: FAIL (minisign): a changed manifest was accepted" >&2
    exit 1
  fi
  echo "smoke: ok (minisign)"
else
  echo "smoke: skipped (minisign): not installed"
fi

mkdir "$work/steps"
# Words before the program.
traced=()
cp "$here"/../tests/smoke/archive-*.script "$work/steps/"
# Starts the installation with one script and no other setting than that. A driven
# run keeps its session, folders and data of plugins only in files that a variable
# names: with keep=yes, they are the ones that Pleat has without a script. With
# logged=yes, the log may have problems.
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
    cat "$work/steps/$case.script"
  } >"$work/$case.script"
  # shellcheck disable=SC2046 # The names of variables are words.
  env $(env | sed -n 's/^\(PLEAT_[A-Z_]*\)=.*/-u \1/p') PLEAT_SMOKE_SCRIPT="$(native_path "$work/$case.script")" "${kept[@]}" \
    timeout 180 "${traced[@]}" "$installation/$program" "$@" >"$work/$case.log" 2>&1 || status=$?
  cat "$work/$case.log"
  if ((status != 0)) || ! grep -q -x "smoke: passed ($compositor)" "$work/$case.log"; then
    echo "smoke-archive: FAIL ($case): status $status" >&2
    exit 1
  fi
  if [[ ${logged:-} != yes ]] && grep -s -E '"level":"(warning|error)"' "$installation"/logs/*.jsonl; then
    echo "smoke-archive: FAIL ($case): the log has a problem" >&2
    exit 1
  fi
  echo "smoke: ok ($compositor, $case)"
}

# Runs a start and looks at every path that it writes, where strace is: only its
# own files and the document that it saves. Usage: audited <document> <command>...
audited() {
  local document=$1
  shift
  # Git for Windows has another program of this name.
  if [[ $program != pleat ]] || ! command -v strace >/dev/null; then
    echo "smoke: skipped (writes): no strace for this system"
    "$@"
    return
  fi
  traced=(strace -f -qq -y -s 4096 -e "trace=%file,bind,fchmod,fchown,fsetxattr,fremovexattr" -o "$work/trace")
  "$@"
  traced=()
  if ! "$here/foreign-writes.sh" "$work/trace" "$installation" "${XDG_CACHE_HOME:-${HOME:-}/.cache}" \
    "$document" >&2; then
    echo "smoke-archive: FAIL (writes): pleat wrote outside its folder" >&2
    exit 1
  fi
}

mkdir -p "$work/documents/notes"
printf 'pub fn one() {}\n' >"$work/documents/one.rs"
printf '# Two\n\nwords\n' >"$work/documents/two.md"
printf 'hay needle\n' >"$work/documents/notes/a.txt"
keep=yes audited "$work/documents/two.md" start archive-first "$work/documents/one.rs"
if [[ -e $work/trace ]] && ! "$here/written-paths.sh" "$work/trace" | grep -F "$installation/data/" >/dev/null; then
  echo "smoke-archive: FAIL (writes): the trace has not the files of Pleat" >&2
  exit 1
fi
if [[ $(head -n 1 "$work/documents/two.md") != 'x# Two' ]]; then
  echo "smoke-archive: FAIL: the edit was not saved" >&2
  exit 1
fi

mkdir "$work/second"
move "$installation" "$work/second/moved"
installation=$work/second/moved
printf '\n[ui]\ntheme = "pleat-light"\n' >>"$installation/pleat.toml"
# This start has no network, where the system lets a user make a namespace.
if [[ $program == pleat ]] && unshare --user --map-current-user --net true 2>/dev/null; then
  traced=(unshare --user --map-current-user --net)
else
  echo "smoke: skipped (offline): this system gives a user no namespace of the network"
fi
keep=yes start archive-moved
traced=()

# Runs steps on the file one.rs of a new folder, types there and saves. With
# twice=yes, a second window opens before the end. Usage: edits <case> <steps>
edits() {
  local documents=$work/edits end=$'close-window\nexpect-closed'
  [[ ${twice:-} != yes ]] || end=$'key ctrl-shift-n\nwait-for-windows 2\nwait-for-other-frame\nquit'
  rm -rf "$documents"
  mkdir -p "$documents/notes"
  printf 'pub fn one() {}\n' >"$documents/one.rs"
  printf '# Two\n\nwords\n' >"$documents/two.md"
  printf '%s\n' "$2" 'open one.rs' 'type x ' 'key ctrl-s' 'expect-status Saved' "$end" \
    >"$work/steps/$1.script"
  start "$1" "$documents/one.rs"
  if [[ $(<"$documents/one.rs") != 'x pub fn one() {}' ]]; then
    echo "smoke-archive: FAIL ($1): the edit was not saved" >&2
    exit 1
  fi
}

# How often the log has the one entry about a plugin without a file.
said_to_be_gone() {
  cat "$installation"/logs/*.jsonl 2>/dev/null |
    grep -c '"level":"info","message":"a plugin of the settings has no file","plugin":"pleat\.'"$1"'"' || true
}

# Each plugin disabled, deleted and restored (AC-002): without it, its colors, view,
# commands and panels are not there and the rest works.
unpack "$work/plugins"
installation=$work/plugins/$name
for plugin in syntax-highlight markdown workspace file-explorer search; do
  case $plugin in
    syntax-highlight)
      with='wait-for-color #e0a458 pub'
      # Colors come after the first frame, so a plugin that runs gets time for them.
      without=$'wait 2000\nwait-for-color #d9dce1 pub fn one() {}'
      ;;
    markdown)
      with=$'open two.md\nkey ctrl-shift-v\nwait-for-view preview Markdown | Two | words'
      without=$'open two.md\nkey ctrl-shift-v\nexpect-status The preview did not open\nexpect-no-view'
      ;;
    workspace)
      with=$'key ctrl-shift-p\ntype save workspace\nexpect-palette Save workspace…\nkey escape'
      without=$'key ctrl-shift-p\ntype workspace\nexpect-palette-not workspace\nkey escape'
      ;;
    file-explorer)
      with=$'key ctrl-shift-e\nwait-for-panel Files\nkey escape'
      without=$'expect-unbound ctrl-shift-e\nexpect-no-panel\nkey ctrl-shift-p\ntype files\nexpect-palette-not Show or hide Files\nkey escape'
      ;;
    search)
      with=$'key ctrl-shift-f\nwait-for-panel In: this document\nkey escape'
      without=$'expect-unbound ctrl-shift-f\nexpect-no-panel\nkey ctrl-shift-p\ntype search\nexpect-palette-not Show or hide Search\nkey escape'
      ;;
  esac
  without=$'expect-status-not Warning\n'$without
  cp "$installation/pleat.toml" "$work/pleat.toml"
  sed "/^\[plugins\.\"pleat\.$plugin\"\]/,/^mode/s/^mode = .*/mode = \"disabled\"/" "$work/pleat.toml" >"$installation/pleat.toml"
  if cmp -s "$work/pleat.toml" "$installation/pleat.toml"; then
    echo "smoke-archive: FAIL: pleat.toml has no mode of $plugin" >&2
    exit 1
  fi
  edits "$plugin-disabled" "$without"
  cp "$work/pleat.toml" "$installation/pleat.toml"
  move "$installation/plugins/$plugin.wasm" "$work/"
  # Each window looks for the plugins, and the log says it once.
  twice=yes edits "$plugin-deleted" "$without"
  if [[ $(said_to_be_gone "$plugin") != 1 ]]; then
    echo "smoke-archive: FAIL: the log does not say once that $plugin has no file" >&2
    cat "$installation"/logs/*.jsonl >&2
    exit 1
  fi
  move "$work/$plugin.wasm" "$installation/plugins/"
  edits "$plugin-restored" "$with"
done

# A read-only installation says what it does not keep, still saves documents and
# stays as it was (AC-001). Root may write everywhere. On Windows a rule of the
# folder denies it, also to an administrator.
unpack "$work/read-only"
installation=$work/read-only/$name
if [[ $program == pleat ]]; then
  chmod -R a-w "$installation"
  trap 'chmod -R u+w "$work"; rm -rf "$work"' EXIT
fi
if [[ $program == pleat && ! -w $installation ]]; then
  keep=yes audited "$work/edits/one.rs" edits read-only $'expect-status Pleat cannot write to its folder\nexpect-status-not Recovery is off\nwait-for-color #e0a458 pub'
  if [[ $(cd "$installation" && find . -type f | LC_ALL=C sort | tr '\n' ' ') != "$expected" ]]; then
    echo "smoke-archive: FAIL (read-only): the installation has other files" >&2
    exit 1
  fi
  # The count of failed starts and some folders in it may still be written.
  # They neither hide that nor offer safe mode, and stay as they were.
  unpack "$work/left-count"
  installation=$work/left-count/$name
  mkdir -p "$installation/data/recovery" "$installation/data/plugins" "$installation/logs"
  printf ... >"$installation/data/startup"
  chmod -R a-w "$installation"
  chmod u+w "$installation/data/startup"
  for folder in data/recovery data/plugins logs; do
    chmod u+w "$installation/$folder"
    touch -d 2020-01-01 "$installation/$folder"
  done
  keep=yes edits left-count $'expect-status Pleat cannot write to its folder\nwait-for-color #e0a458 pub\nkey ctrl-shift-o\nchoose-folder notes\nwait-for-folders >notes\nkey escape\nkey ctrl-shift-p\ntype save workspace\nkey enter\nexpect-palette Save with Pleat\ntype Mine\nkey enter\nexpect-status Saved the workspace Mine'
  years=$(for folder in data/recovery data/plugins logs; do date -r "$installation/$folder" +%Y; done | sort -u)
  if [[ $(<"$installation/data/startup") != ... || $years != 2020 ]]; then
    echo "smoke-archive: FAIL (left-count): Pleat wrote to its folder" >&2
    exit 1
  fi
  # Only data/ refuses files: the settings and the logs are kept.
  unpack "$work/no-data"
  installation=$work/no-data/$name
  mkdir "$installation/data"
  chmod a-w "$installation/data"
  logged=yes edits no-data $'expect-status Recovery is off\nexpect-status-not Pleat cannot write to its folder'
elif [[ $program != pleat ]]; then
  folder=$(cygpath -w "$installation")
  # Git Bash may write anywhere for an administrator, so another program tries:
  # once before the rule, to show that it can, and once after.
  try="New-Item -ItemType File -Path '$folder\\probe'"
  powershell.exe -NoProfile -Command "$try" >/dev/null
  rm "$installation/probe"
  trap 'MSYS_NO_PATHCONV=1 icacls "$folder" /remove:d "*S-1-1-0" >/dev/null; rm -rf "$work"' EXIT
  MSYS_NO_PATHCONV=1 icacls "$folder" /deny "*S-1-1-0:(OI)(CI)(WD,AD,WEA,WA,DC,DE)" >/dev/null
  powershell.exe -NoProfile -Command "$try" >/dev/null 2>&1 || true
  if [[ -e $installation/probe ]]; then
    echo "smoke-archive: FAIL (read-only): the folder is not read-only" >&2
    exit 1
  fi
  keep=yes edits read-only $'expect-status Pleat cannot write to its folder\nexpect-status-not Recovery is off\nwait-for-color #e0a458 pub'
  MSYS_NO_PATHCONV=1 icacls "$folder" /remove:d "*S-1-1-0" >/dev/null
  if [[ $(cd "$installation" && find . -type f | LC_ALL=C sort | tr '\n' ' ') != "$expected" ]]; then
    echo "smoke-archive: FAIL (read-only): the installation has other files" >&2
    exit 1
  fi
else
  echo "smoke: skipped (read-only): this user can write everywhere"
fi

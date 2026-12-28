#!/usr/bin/env bash
# Prints each path that a traced Pleat wrote and may not (spec R-001), and then
# fails. It may write its own files, the documents and what R-001 leaves out: the
# caches of the graphics driver and of the fonts, and the devices, of which
# /dev/shm is a folder for files. A thread may write its name.
#
# Usage: scripts/foreign-writes.sh <trace> <installation> <cache> <document>...
# The trace is as scripts/written-paths.sh needs it, and the cache is the folder
# of the user for caches. A trace without a write to a document proves nothing, so
# that fails too.
set -euo pipefail
usage="usage: foreign-writes.sh <trace> <installation> <cache> <document>..."
trace=${1:?$usage} installation=${2:?$usage} cache=${3:?$usage} first=${4:?$usage}
shift 3
written=$("$(dirname "$0")/written-paths.sh" "$trace" | sort -u)
allowed() {
  local path=$1 document
  shift
  case $path in
    */../* | */.. | /dev/shm*) return 1 ;;
    "$installation" | "$installation"/* | /dev/*) return 0 ;;
    "$cache" | "$cache"/fontconfig | "$cache"/fontconfig/* | "$cache"/mesa_shader_cache*) return 0 ;;
  esac
  [[ ! $path =~ ^/proc/(self|[0-9]+)/task/[0-9]+/comm$ ]] || return 0
  for document in "$@"; do
    [[ $path != "$document" ]] || return 0
    # The temporary file of a save.
    [[ ${path%/*} != "${document%/*}" || ! ${path##*/} =~ ^\.pleat-[0-9]+-[0-9]+\.pleat-save$ ]] || return 0
  done
  return 1
}
status=0
has_document=
while IFS= read -r path; do
  for document in "$@"; do
    [[ $path != "$document" ]] || has_document=yes
  done
  if ! allowed "$path" "$@"; then
    printf '%s\n' "$path"
    status=1
  fi
done <<<"$written"
if [[ -z $has_document ]]; then
  echo "foreign-writes: the trace has no write to a document, such as $first" >&2
  status=1
fi
exit "$status"

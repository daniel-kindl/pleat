#!/usr/bin/env bash
# Fails when Cargo.lock re-resolves a registry crate that both trees have.
# A published crate never changes, so it loses a resolved dependency only
# when Cargo picks another version for it: that happened three times
# (`swash` from `skrifa` 0.40.0 to 0.44.0). Put such an entry back by hand.
# A new feature may add a dependency, so additions pass.
#
# Usage: scripts/check-lock.sh <base-commit>
set -euo pipefail
export LC_ALL=C

if (($# != 1)); then
  echo "usage: $0 <base-commit>" >&2
  exit 2
fi
base=$1

# Lost dependencies that no re-resolution caused, each with its reason.
known=(
  # zbus 6.6.0 left Cargo.lock for the patched 6.9.0 (RUSTSEC-2026-0724).
  "ashpd 0.14.3: no longer depends on zbus 6.6.0"
  "notify-rust 4.19.0: no longer depends on zbus 6.6.0"
  "oo7 0.7.3: no longer depends on zbus 6.6.0"
)

# One line for each registry package: "name version<TAB>dep,dep,...".
edges() {
  awk '
    function flush() {
      if (name != "" && registry) print name " " version "\t" deps
      name = ""; version = ""; deps = ""; registry = 0; indeps = 0
    }
    /^\[\[package\]\]$/ { flush(); next }
    /^name = / { gsub(/"/, "", $3); name = $3; next }
    /^version = / { gsub(/"/, "", $3); version = $3; next }
    /^source = "registry\+/ { registry = 1; next }
    /^dependencies = \[$/ { indeps = 1; next }
    indeps && /^\]$/ { indeps = 0; next }
    indeps { line = $0; gsub(/^ *"|",?$/, "", line); deps = deps line ","; next }
    END { flush() }
  ' | sort
}

base_lock=$(git show "$base:Cargo.lock" | edges)
head_lock=$(edges <Cargo.lock)

# Packages in both trees that lost a dependency.
changed=$(join -t $'\t' <(cut -f1,2 <<<"$base_lock") <(cut -f1,2 <<<"$head_lock") |
  awk -F'\t' '{
    n = split($3, now, ","); delete has
    for (i = 1; i <= n; i++) has[now[i]] = 1
    m = split($2, was, ","); lost = ""
    for (i = 1; i <= m; i++) if (was[i] != "" && !(was[i] in has)) lost = lost " " was[i]
    if (lost != "") print $1 ": no longer depends on" lost
  }')

changed=$(grep -vxF "$(printf '%s\n' "${known[@]}")" <<<"$changed" || true)

if [[ -n "$changed" ]]; then
  echo "error: Cargo.lock re-resolves unchanged registry crates:" >&2
  echo "$changed" >&2
  exit 1
fi
echo "check-lock: no unchanged registry crate was re-resolved"

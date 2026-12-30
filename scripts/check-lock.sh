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

# The dependencies that an approved update moves from one version to another. The
# old version has left Cargo.lock, so it cannot be put back.
moved() {
  # RUSTSEC-2026-0740 and RUSTSEC-2026-0741: zbus 5.19.0 to the patched 5.19.2,
  # and zbus 6.9.0 to the patched 6.10.0.
  sed -E \
    -e '/^(accesskit_unix 0\.22\.1|ashpd 0\.13\.13|atspi-common 0\.13\.0|atspi-proxies 0\.13\.0)\t/ s/([\t,])zbus 5\.19\.0,/\1zbus 5.19.2,/' \
    -e '/^(ashpd 0\.14\.3|notify-rust 4\.19\.0|oo7 0\.7\.3)\t/ s/([\t,])zbus 6\.9\.0,/\1zbus 6.10.0,/'
}

base_lock=$(git show "$base:Cargo.lock" | edges | moved)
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

if [[ -n "$changed" ]]; then
  echo "error: Cargo.lock re-resolves unchanged registry crates:" >&2
  echo "$changed" >&2
  exit 1
fi
echo "check-lock: no unchanged registry crate was re-resolved"

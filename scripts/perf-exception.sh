#!/usr/bin/env bash
# Decide whether a pull request may keep a flagged performance regression
# (spec R-042): docs/perf-exceptions.md must name the pull request (#<number>)
# in this pull request's changes, and the repository owner must have approved
# the pull request.
# Usage: scripts/perf-exception.sh <base-sha> <pr-number> <owner-login>
# Needs GH_TOKEN and GITHUB_REPOSITORY.
set -euo pipefail

base="${1:?usage}"
pr="${2:?usage}"
owner="${3:?usage}"

added="$(git diff "$base" HEAD -- docs/perf-exceptions.md | grep -E '^\+' || true)"
if ! grep -qE "#${pr}([^0-9]|$)" <<< "$added"; then
  echo "error: no entry for #${pr} added to docs/perf-exceptions.md" >&2
  exit 1
fi

state="$(gh api "repos/${GITHUB_REPOSITORY}/pulls/${pr}/reviews" --paginate \
  --jq "[.[] | select(.user.login == \"${owner}\")] | last | .state // \"NONE\"")"
if [[ "$state" != "APPROVED" ]]; then
  echo "error: the owner has not approved #${pr} (latest owner review: ${state})" >&2
  exit 1
fi
echo "perf exception recorded and approved for #${pr}"

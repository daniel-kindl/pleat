#!/usr/bin/env bash
# Decide whether a pull request may keep a flagged performance regression
# (spec R-042). Both checks must pass:
#
#   entry: the pull request adds a row to docs/perf-exceptions.md whose
#          "Pull request" cell is #<number>, whose Metric cell starts with the
#          flagged metric (such as "Binary size" or "Instructions"), and whose
#          Rationale cell is not empty. Reads the added diff lines on stdin.
#   approval: the repository owner approved the current head commit, either
#          with an approving review of that commit (latest owner review wins),
#          or, when the owner is the author and GitHub forbids self-approval,
#          with a comment that has a line that is exactly
#          "perf-exception approved <head-sha>".
#          After commenting, re-run the failed CI job.
#
# Usage:
#   git diff <base> HEAD -- docs/perf-exceptions.md | perf-exception.sh check <pr> <metric> <owner> <head-sha> <author>
#   git diff <base> HEAD -- docs/perf-exceptions.md | perf-exception.sh entry <pr> <metric>
#   perf-exception.sh approval <pr> <owner> <head-sha> <author>
#     Needs GH_TOKEN and GITHUB_REPOSITORY. Tests set REVIEWS_JSON and
#     COMMENTS_JSON to files instead.
set -euo pipefail

trim() {
  local value="$1"
  value="${value#"${value%%[![:space:]]*}"}"
  printf '%s' "${value%"${value##*[![:space:]]}"}"
}

check_entry() {
  local pr="$1" metric="$2" line rationale input
  local -a cells
  # Read all input first, so the writer never gets SIGPIPE.
  input="$(cat)"
  while IFS= read -r line; do
    line="${line%$'\r'}"
    [[ "$line" == "+|"* ]] || continue
    IFS='|' read -r -a cells <<< "${line#+}"
    # cells: "" Date "Pull request" Metric Baseline Candidate Change Rationale ""
    (( ${#cells[@]} >= 8 )) || continue
    [[ "$(trim "${cells[2]}")" == "#${pr}" ]] || continue
    # An exception for one metric does not cover another.
    [[ "$(trim "${cells[3]}")" == "$metric"* ]] || continue
    rationale="$(trim "${cells[7]}")"
    if [[ -n "$rationale" ]]; then
      echo "perf exception entry found for #${pr}, ${metric}"
      return 0
    fi
  done <<< "$input"
  echo "error: no row for #${pr} and metric \"${metric}\" with a rationale added to docs/perf-exceptions.md" >&2
  return 1
}

fetch() {
  # Aggregate all pages into one array.
  # gh does not allow --slurp with --jq.
  gh api "repos/${GITHUB_REPOSITORY}/$1" --paginate --slurp | jq 'add // []'
}

check_approval() {
  local pr="$1" owner="$2" head="$3" author="$4" reviews comments review_state comment_count
  if [[ -n "${REVIEWS_JSON:-}" ]]; then reviews="$(cat "$REVIEWS_JSON")"; else reviews="$(fetch "pulls/${pr}/reviews")"; fi

  # The latest owner review that approves or blocks counts; comments do not
  # change an approval. It must be for the current head commit.
  review_state="$(jq -r --arg owner "$owner" --arg head "$head" '
    [.[] | select(.user.login == $owner and (.state == "APPROVED" or .state == "CHANGES_REQUESTED" or .state == "DISMISSED"))]
    | last
    | if . == null then "NONE" elif .state != "APPROVED" then .state elif .commit_id == $head then "APPROVED" else "APPROVED_OLD_COMMIT" end' <<< "$reviews" | tr -d '\r')"
  if [[ "$review_state" == "APPROVED" ]]; then
    echo "owner approved head ${head}"
    return 0
  fi

  if [[ "$author" != "$owner" ]]; then
    echo "error: no owner approval of head ${head} (latest owner review: ${review_state}). The owner must approve the head commit in a review." >&2
    return 1
  fi

  if [[ -n "${COMMENTS_JSON:-}" ]]; then comments="$(cat "$COMMENTS_JSON")"; else comments="$(fetch "issues/${pr}/comments")"; fi
  # The phrase must be a whole line, so quoting this script's error message
  # in a comment does not approve.
  comment_count="$(jq --arg owner "$owner" --arg phrase "perf-exception approved ${head}" '
    [.[] | select(.user.login == $owner)
         | select((.body // "") | gsub("\r"; "") | split("\n") | any(gsub("^\\s+|\\s+$"; "") == $phrase))]
    | length' <<< "$comments" | tr -d '\r')"
  if (( comment_count > 0 )); then
    echo "owner approved head ${head} by comment"
    return 0
  fi

  echo "error: no owner approval of head ${head} (latest owner review: ${review_state}). The owner can approve it in a review, or post a comment with a line that is exactly: perf-exception approved <head-sha>. Then re-run the job." >&2
  return 1
}

case "${1:-}" in
  # What CI runs: both checks, the entry first.
  check)
    check_entry "${2:?pr}" "${3:?metric}"
    check_approval "$2" "${4:?owner}" "${5:?head-sha}" "${6:?author}"
    ;;
  entry) check_entry "${2:?usage: entry <pr> <metric>}" "${3:?usage: entry <pr> <metric>}" ;;
  approval) check_approval "${2:?pr}" "${3:?owner}" "${4:?head-sha}" "${5:?author}" ;;
  *) echo "usage: perf-exception.sh check <pr> <metric> <owner> <head-sha> <author> | entry <pr> <metric> | approval <pr> <owner> <head-sha> <author>" >&2; exit 64 ;;
esac

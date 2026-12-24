#!/usr/bin/env bash
# Keeps one issue open while the checks after a merge, or the daily ones, fail on
# a branch: nobody is watching a pull request that has already merged.
set -euo pipefail
case $GITHUB_EVENT_NAME in
  push) title="Checks after a merge fail on $GITHUB_REF_NAME" ;;
  *) title="Daily checks fail on $GITHUB_REF_NAME" ;;
esac
api="repos/$GITHUB_REPOSITORY"
run="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID"
open=$(gh issue list --state open --limit 500 --json number,title \
  --jq "map(select(.title == \"$title\")) | first | .number // empty")

# A job that GitHub had no machine for ends as cancelled before its first step,
# and `needs` doesn't count it. It has neither passed nor failed.
ended() {
  gh api --paginate "$api/actions/runs/$GITHUB_RUN_ID/jobs" --jq ".jobs[]
    | select(.conclusion | IN(\"failure\", \"cancelled\", \"timed_out\"))
    | select((.steps | length) $1 0) | \"- [\(.name)](\(.html_url))\""
}
jobs=$(ended '>')
if [ -z "$jobs" ]; then
  missed=$(ended '==')
  if [ -n "$missed" ]; then
    echo "::notice::GitHub had no machine for ${missed//$'\n'/, }"
  elif [ -n "$open" ]; then
    gh issue close "$open" --comment "They pass again: $run"
  fi
  exit
fi

# The pull requests that went in since these checks last passed.
since=$(gh api "$api/actions/workflows/ci.yml/runs?branch=$GITHUB_REF_NAME&event=$GITHUB_EVENT_NAME&status=success&per_page=1" \
  --jq '.workflow_runs[0].head_sha // empty')
merged=
if [ -n "$since" ]; then
  merged=$(gh api --paginate "$api/compare/$since...$GITHUB_SHA" --jq '.commits[].commit.message
    | capture("^(Merge pull request |[^\n]*\\()#(?<n>[0-9]+)") | "#" + .n' | sort -Vu | paste -sd' ')
fi
{
  printf '%s\n\n[The run](%s)\n' "$jobs" "$run"
  # Naming a pull request leaves a link on it, so a long list only gets a count.
  count=$(wc -w <<< "$merged")
  if [ "$count" -gt 20 ]; then
    printf '\nMerged since they last passed: %s pull requests\n' "$count"
  elif [ "$count" -gt 0 ]; then
    printf '\nMerged since they last passed: %s\n' "$merged"
  fi
} > "$RUNNER_TEMP/report.md"

if [ -z "$open" ]; then
  gh issue create --title "$title" --body-file "$RUNNER_TEMP/report.md"
  exit
fi
# Only a job the issue doesn't name yet is news.
told=$(gh issue view "$open" --json body,comments --jq '.body, .comments[].body')
while IFS= read -r job; do
  if ! grep -qF -- "${job%%](*}]" <<< "$told"; then
    gh issue comment "$open" --body-file "$RUNNER_TEMP/report.md"
    break
  fi
done <<< "$jobs"

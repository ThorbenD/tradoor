#!/usr/bin/env bash
# The hold on the production server is the lightweight tag production-hold, pointing
# at the commit the server was rolled back to. While it exists, pushes to main leave
# the server alone.
#   production-hold.sh get          the held commit, or nothing
#   production-hold.sh set <sha>    hold at that commit, moving an existing hold
#   production-hold.sh clear        lift the hold; none is fine
# Needs GITHUB_REPOSITORY and gh with GH_TOKEN. Any answer but found or 404 is an error,
# so a hold is never missed because GitHub had a bad moment.
set -euo pipefail

repo=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is not set}
ref=tags/production-hold

get() {
  local out
  if out=$(gh api "repos/$repo/git/ref/$ref" --jq .object.sha 2>&1); then
    echo "$out"
  elif ! grep -q 'HTTP 404' <<<"$out"; then
    echo "Could not read the production hold: $out" >&2
    return 1
  fi
}

case "${1:-}" in
  get) get ;;
  set)
    sha=${2:?usage: production-hold.sh set <sha>}
    current=$(get)
    if [[ -n "$current" ]]; then
      gh api --method PATCH "repos/$repo/git/refs/$ref" -f sha="$sha" -F force=true >/dev/null
    else
      gh api --method POST "repos/$repo/git/refs" -f ref="refs/$ref" -f sha="$sha" >/dev/null
    fi
    ;;
  clear)
    current=$(get)
    if [[ -n "$current" ]]; then gh api --method DELETE "repos/$repo/git/refs/$ref" >/dev/null; fi
    ;;
  *) echo 'usage: production-hold.sh get | set <sha> | clear' >&2; exit 2 ;;
esac

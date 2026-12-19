#!/usr/bin/env bash
set -euo pipefail

mode=${1:-}
case "$mode" in
  check|draft|publish) ;;
  *) echo 'Expected check, draft, or publish.' >&2; exit 1 ;;
esac

# One branch per release line, release/<major>.<minor> (release/0.14): its commits release 0.14.x.
if [[ ! "$GITHUB_REF" =~ ^refs/heads/release/([0-9]+\.[0-9]+)$ ]]; then
  echo 'Select a release/<major>.<minor> branch, such as release/0.14, before running this workflow.' >&2
  exit 1
fi
branch=${GITHUB_REF#refs/heads/}
line=${BASH_REMATCH[1]}
if [[ "$(git rev-parse HEAD)" != "$GITHUB_SHA" ]]; then
  echo 'The checked-out commit does not match the workflow run.' >&2
  exit 1
fi

version=$(python3 - <<'PY'
import re
import tomllib

with open('Cargo.toml', 'rb') as manifest:
    version = tomllib.load(manifest)['workspace']['package']['version']
if not re.fullmatch(r'(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)', version):
    raise SystemExit('Expected a stable workspace version in Cargo.toml.')
print(version)
PY
)
if [[ "$version" != "$line".* ]]; then
  echo "Cargo.toml says $version, which does not belong to $branch ($line.x)." >&2
  exit 1
fi
tag="v$version"

# Listing releases also finds drafts, whose tag can be absent from Git.
releases=$(gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/releases?per_page=100")
release=$(jq -c --arg tag "$tag" '[.[][] | select(.tag_name == $tag)] | first // null' <<<"$releases")
if jq -e '.draft == false' <<<"$release" >/dev/null; then
  echo "$tag is already published."
  if [[ "$mode" == check ]]; then echo 'pending=false' >> "$GITHUB_OUTPUT"; fi
  exit 0
fi

# A selected older commit must never replace a newer release in the update feed.
if jq -e --arg version "$version" '
  ($version | split(".") | map(tonumber)) as $candidate
  | any(.[][]; .draft == false and .prerelease == false
      and (.tag_name | test("^v[0-9]+\\.[0-9]+\\.[0-9]+$"))
      and ((.tag_name[1:] | split(".") | map(tonumber)) > $candidate))
' <<<"$releases" >/dev/null; then
  echo "A stable release newer than $tag is already published." >&2
  exit 1
fi

if [[ "$mode" == check ]]; then
  echo 'pending=true' >> "$GITHUB_OUTPUT"
  echo "$tag is ready for release checks."
  exit 0
fi

# The build for the Pi (scripts/package-release.sh), attached to the release in the same step
# that creates or publishes it, so a release never exists without it. Unset: nothing attached.
assets=()
if [[ -n "${RELEASE_ASSETS_DIR:-}" ]]; then
  shopt -s nullglob
  assets=("$RELEASE_ASSETS_DIR"/*)
  shopt -u nullglob
  if [[ ${#assets[@]} -eq 0 ]]; then
    echo "No release files in $RELEASE_ASSETS_DIR." >&2
    exit 1
  fi
fi

release_head=$(gh api "repos/$GITHUB_REPOSITORY/git/ref/heads/$branch" --jq .object.sha)
if [[ "$release_head" != "$GITHUB_SHA" ]]; then
  echo 'The release branch advanced during the checks. The new head has its own run.'
  exit 0
fi

refs=$(git ls-remote --tags origin "refs/tags/$tag" "refs/tags/$tag^{}")
tag_sha=$(awk '/\^\{\}$/ { peeled = $1; next } { direct = $1 } END { print peeled ? peeled : direct }' <<<"$refs")
if [[ -n "$tag_sha" && "$tag_sha" != "$GITHUB_SHA" ]]; then
  echo "Tag $tag already points to $tag_sha, not the tested commit $GITHUB_SHA." >&2
  exit 1
fi

if [[ "$mode" == draft ]]; then
  if [[ "$release" == null ]]; then
    gh release create "$tag" --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA" --title "$tag" --generate-notes --draft ${assets[@]+"${assets[@]}"}
  else
    if [[ ${#assets[@]} -gt 0 ]]; then gh release upload "$tag" --repo "$GITHUB_REPOSITORY" --clobber "${assets[@]}"; fi
    gh release edit "$tag" --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA"
  fi
  exit 0
fi

# Reserve the exact tested commit before publishing. A retry can reuse this tag.
if [[ -z "$tag_sha" ]]; then
  gh api --method POST "repos/$GITHUB_REPOSITORY/git/refs" -f "ref=refs/tags/$tag" -f "sha=$GITHUB_SHA" >/dev/null
fi
if [[ "$release" == null ]]; then
  gh release create "$tag" --repo "$GITHUB_REPOSITORY" --title "$tag" --generate-notes --verify-tag --latest ${assets[@]+"${assets[@]}"}
else
  if [[ ${#assets[@]} -gt 0 ]]; then gh release upload "$tag" --repo "$GITHUB_REPOSITORY" --clobber "${assets[@]}"; fi
  gh release edit "$tag" --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA" --draft=false --latest
fi

#!/usr/bin/env bash
set -euo pipefail

mode=${1:-}
case "$mode" in
  check|draft|publish) ;;
  *) echo 'Expected check, draft, or publish.' >&2; exit 1 ;;
esac

# Versioned branches carry the whole tag, without its leading v. Keep supporting rolling release lines.
if [[ "$GITHUB_REF" != refs/heads/releases/* && "$GITHUB_REF" != refs/heads/release/* ]]; then
  echo 'Select a release branch, such as releases/0.14.1.1 or release/0.14.' >&2
  exit 1
fi
branch=${GITHUB_REF#refs/heads/}
if [[ "$(git rev-parse HEAD)" != "$GITHUB_SHA" ]]; then
  echo 'The checked-out commit does not match the workflow run.' >&2
  exit 1
fi

# The tag is the workspace version plus the fork's revision from the required file FORK_REVISION.
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tag=$(bash "$tools/release-tag.sh")
release_branch="releases/${tag#v}"
version=${tag#v}
version=${version%.*}
line_branch="release/${version%.*}"
if [[ "$branch" != "$release_branch" && "$branch" != "$line_branch" ]]; then
  echo "$tag does not belong to $branch. Select $release_branch or $line_branch." >&2
  exit 1
fi

# Listing releases also finds drafts, whose tag can be absent from Git.
releases=$(gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/releases?per_page=100")
release=$(jq -c --arg tag "$tag" '[.[][] | select(.tag_name == $tag)] | first // null' <<<"$releases")
if jq -e '.draft == false' <<<"$release" >/dev/null; then
  if [[ "$branch" == "$release_branch" ]]; then
    published_sha=$(gh api "repos/$GITHUB_REPOSITORY/commits/$tag" --jq .sha)
    if [[ "$published_sha" != "$GITHUB_SHA" ]]; then
      echo "$tag was published at $published_sha. Choose a new fork revision for this commit." >&2
      exit 1
    fi
  fi
  echo "$tag is already published."
  if [[ "$mode" == check ]]; then echo 'pending=false' >> "$GITHUB_OUTPUT"; fi
  exit 0
fi

# A selected older commit must never replace a newer release in the update feed.
# Tags have three or four numbers; a missing fourth counts as 0, so v0.14.1.1 is newer than v0.14.1.
if jq -e --arg tag "$tag" '
  def parts: .[1:] | split(".") | map(tonumber) | . + [0, 0, 0, 0] | .[0:4];
  ($tag | parts) as $candidate
  | any(.[][]; .draft == false and .prerelease == false
      and (.tag_name | test("^v(0|[1-9][0-9]{0,5})\\.(0|[1-9][0-9]{0,5})\\.(0|[1-9][0-9]{0,5})(\\.[1-9][0-9]{0,5})?\\z"))
      and ((.tag_name | parts) > $candidate))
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
  # The tag is worked out in three jobs (check, package, release); the files must be for this one.
  archive=$(bash "$tools/release-archive.sh" "$tag")
  if [[ ! -f "$RELEASE_ASSETS_DIR/$archive" ]]; then
    echo "$RELEASE_ASSETS_DIR has no $archive: the build was packed for another tag or archive generation." >&2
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

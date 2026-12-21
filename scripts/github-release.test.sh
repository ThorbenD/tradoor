#!/usr/bin/env bash
# Runs github-release.sh against stub `gh` and `git`: bash scripts/github-release.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=0123456789abcdef0123456789abcdef01234567

mkdir "$work/stub" "$work/repo" "$work/assets"
echo archive > "$work/assets/tradoor-v0.14.2.1-linux-aarch64-gen2.tar.gz"
echo sums > "$work/assets/SHA256SUMS"

# gh: the release list comes from STUB_RELEASES; writes are logged, one line each.
cat > "$work/stub/gh" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  api)
    case "$*" in
      *--slurp*) echo "$STUB_RELEASES" ;;
      *git/ref/heads/*) echo "$GITHUB_SHA" ;;
      *commits/*) echo "${STUB_PUBLISHED_SHA:-$GITHUB_SHA}" ;;
    esac ;;
  release) echo "$*" >> "$STUB_LOG" ;;
esac
STUB
# git: only what the script asks of it.
cat > "$work/stub/git" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  rev-parse) echo "$GITHUB_SHA" ;;
  ls-remote) ;;
esac
STUB
chmod +x "$work/stub/gh" "$work/stub/git"
# The workspace version and the fork's revision come from the repository's own files (release-tag.sh).
printf '[workspace.package]\nversion = "0.14.2"\n' > "$work/repo/Cargo.toml"
printf '1\n' > "$work/repo/FORK_REVISION"
export PATH="$work/stub:$PATH" GITHUB_REPOSITORY=owner/repo GITHUB_REF=refs/heads/release/0.14 GITHUB_SHA=$sha
export STUB_LOG="$work/log" GITHUB_OUTPUT="$work/output"

fail() { echo "FAIL: $*" >&2; exit 1; }
new_release='[[]]'
published() { printf '[[{"tag_name":"%s","draft":false,"prerelease":false}]]' "$1"; }
draft_release='[[{"tag_name":"v0.14.2.1","draft":true,"prerelease":false}]]'
run() {  # releases-json, then the script's arguments
  : > "$STUB_LOG"
  local releases=$1; shift
  (cd "$work/repo" && STUB_RELEASES=$releases bash "$here/github-release.sh" "$@") >/dev/null
}
run_says() {  # a text the failing script must say, then as run
  local text=$1 err; shift
  : > "$STUB_LOG"
  if err=$(cd "$work/repo" && STUB_RELEASES=$1 bash "$here/github-release.sh" "${@:2}" 2>&1 >/dev/null); then return 1; fi
  grep -q -- "$text" <<<"$err" || { echo "wrong message: $err" >&2; return 1; }
}
line_of() { grep -n -- "$1" "$STUB_LOG" | head -1 | cut -d: -f1; }
revision() { printf '%s\n' "$1" > "$work/repo/FORK_REVISION"; }
assets_for() {  # tags: a fresh assets directory with an archive for each
  rm -rf "$work/assets"; mkdir "$work/assets"; echo sums > "$work/assets/SHA256SUMS"
  local t; for t in "$@"; do echo archive > "$work/assets/tradoor-$t-linux-aarch64-gen2.tar.gz"; done
}

export RELEASE_ASSETS_DIR="$work/assets"

run "$new_release" publish
grep -q '^release create v0.14.2.1 .*--latest ' "$STUB_LOG" && grep -q 'tradoor-v0.14.2.1-linux-aarch64-gen2.tar.gz' "$STUB_LOG" && grep -q 'SHA256SUMS' "$STUB_LOG" || fail "publish did not attach the files: $(cat "$STUB_LOG")"
echo 'ok publish attaches the files to a new release, under the fork tag v0.14.2.1'

run "$draft_release" publish
up=$(line_of '^release upload v0.14.2.1'); ed=$(line_of '^release edit v0.14.2.1 .*--draft=false')
[ -n "$up" ] && [ -n "$ed" ] && [ "$up" -lt "$ed" ] || fail "upload must come before the edit that publishes: $(cat "$STUB_LOG")"
grep -q -- '--clobber' "$STUB_LOG" || fail 'upload without --clobber'
echo 'ok publish of a draft uploads, then publishes'

run "$new_release" draft
grep -q '^release create v0.14.2.1 .*--draft .*SHA256SUMS' "$STUB_LOG" && grep -q 'tar.gz' "$STUB_LOG" || fail "draft did not attach the files: $(cat "$STUB_LOG")"
echo 'ok draft attaches the files'

run "$draft_release" draft
grep -q '^release upload v0.14.2.1' "$STUB_LOG" || fail 'draft of an existing draft did not upload'
echo 'ok draft of a draft uploads'

unset RELEASE_ASSETS_DIR
run "$new_release" publish
if grep -q 'tar.gz\|SHA256SUMS' "$STUB_LOG"; then fail 'files passed without RELEASE_ASSETS_DIR'; fi
run "$draft_release" publish
if grep -q '^release upload' "$STUB_LOG"; then fail 'upload without RELEASE_ASSETS_DIR'; fi
echo 'ok without RELEASE_ASSETS_DIR nothing is attached'

mkdir "$work/empty"
if RELEASE_ASSETS_DIR="$work/empty" run "$new_release" publish 2>/dev/null; then fail 'an empty assets directory was accepted'; fi
if RELEASE_ASSETS_DIR="$work/missing" run "$new_release" publish 2>/dev/null; then fail 'a missing assets directory was accepted'; fi
echo 'ok an empty or missing assets directory fails'

# ---- the files must be for the tag this run works out ----
export RELEASE_ASSETS_DIR="$work/assets"
assets_for v0.14.2
RELEASE_ASSETS_DIR="$work/assets" run_says 'packed for another tag' "$new_release" publish || fail 'an archive of another tag was accepted'
if grep -q '^release' "$STUB_LOG"; then fail 'a release was made from another tag'"'"'s files'; fi
assets_for v0.14.2.1
run "$new_release" publish || fail 'the right archive was refused'
echo 'ok the archive must carry the tag of this run'

# ---- the tag: a fourth number from FORK_REVISION, compared as numbers ----
run "$(published v0.14.2)" publish
grep -q '^release create v0.14.2.1 .*--latest ' "$STUB_LOG" || fail 'the three-number tag of the same version blocked the fork release'
echo 'ok v0.14.2.1 may follow a published v0.14.2'

run "$(published v0.14.2.1)" publish
if grep -q '^release' "$STUB_LOG"; then fail 'an already published tag was touched'; fi
echo 'ok an already published fork tag is left alone'

run_says 'newer than v0.14.2.1' "$(published v0.14.2.2)" publish || fail 'a newer fork revision did not block an older one'
run_says 'newer than v0.14.2.1' "$(published v0.14.3)" publish || fail 'a newer version did not block an older fork revision'
run_says 'newer than v0.14.2.1' "$(published v0.14.2.10)" publish || fail 'v0.14.2.10 did not count as newer than v0.14.2.1'
echo 'ok an older revision never replaces a newer release'

revision 10; assets_for v0.14.2.10
run "$(published v0.14.2.9)" publish
grep -q '^release create v0.14.2.10 ' "$STUB_LOG" || fail 'revision 10 was held back by revision 9 (compared as text?)'
run "$(published v0.14.2.2)" publish
grep -q '^release create v0.14.2.10 ' "$STUB_LOG" || fail 'revision 10 was held back by revision 2'
revision 2; assets_for v0.14.2.2
run_says 'newer than v0.14.2.2' "$(published v0.14.2.10)" publish || fail 'revision 2 replaced revision 10'
echo 'ok revisions are compared as numbers (.2 < .9 < .10)'

revision 2; assets_for v0.14.2.2
run "$(published v0.14.2.1)" publish
grep -q '^release create v0.14.2.2 ' "$STUB_LOG" || fail 'revision 2 did not follow revision 1'
echo 'ok the next revision follows the last'

# ---- only well-formed tags count as releases in the feed ----
revision 1; assets_for v0.14.2.1
for odd in 'v0.14.2.2\n' 'v0.14.2.0' 'v0.14.2.02' 'v0.14.2.2.2' 'v0.14.2.1234567'; do
  run "$(published "$odd")" publish || fail "the odd tag '$odd' blocked the release"
  grep -q '^release create v0.14.2.1 ' "$STUB_LOG" || fail "the odd tag '$odd' was counted as a newer release"
done
echo 'ok tags that are not in the canonical form never block a release'

# ---- the release line is checked against the workspace version, not the tag ----
revision 1; assets_for v0.14.2.1
GITHUB_REF=refs/heads/release/0.15 run_says 'does not belong to' "$new_release" publish || fail 'a 0.14 version was released from release/0.15'
GITHUB_REF=refs/heads/release/0.1 run_says 'does not belong to' "$new_release" publish || fail 'release/0.1 took 0.14.x (prefix match)'
echo 'ok the release line check still holds with a four-number tag'

# ---- a dedicated version branch must carry the complete fork release number ----
GITHUB_REF=refs/heads/releases/0.14.2.1 run "$new_release" publish
grep -q '^release create v0.14.2.1 ' "$STUB_LOG" || fail 'the exact version branch did not release'
GITHUB_REF=refs/heads/releases/0.14.2.1 run "$new_release" draft
grep -q '^release create v0.14.2.1 .*--draft' "$STUB_LOG" || fail 'the exact version branch did not draft'
GITHUB_REF=refs/heads/releases/0.14.2 run_says 'does not belong to' "$new_release" publish || fail 'a version branch without the fork revision was accepted'
GITHUB_REF=refs/heads/releases/0.14.2.2 run_says 'does not belong to' "$new_release" publish || fail 'a different fork revision was accepted'
GITHUB_REF=refs/heads/main run_says 'Select a release branch' "$new_release" publish || fail 'main could publish a release'
GITHUB_REF=refs/heads/releases/0.14.2.1 run "$(published v0.14.2.1)" check
grep -q '^pending=false$' "$GITHUB_OUTPUT" || fail 'the published exact commit was not skipped'
GITHUB_REF=refs/heads/releases/0.14.2.1 STUB_PUBLISHED_SHA=1111111111111111111111111111111111111111 \
  run_says 'Choose a new fork revision' "$(published v0.14.2.1)" check || fail 'an exact version branch drifted from its published tag'
echo 'ok a version branch can draft or publish only its own fork revision and skips the published commit'

# ---- a broken or missing FORK_REVISION stops the release, with its own message ----
revision x
run_says 'FORK_REVISION must hold' "$new_release" publish || fail 'a broken FORK_REVISION was accepted (or the message is wrong)'
rm "$work/repo/FORK_REVISION"
run_says 'FORK_REVISION is missing' "$new_release" publish || fail 'a missing FORK_REVISION was accepted (or the message is wrong)'
mkdir "$work/repo/FORK_REVISION"
run_says 'FORK_REVISION is missing' "$new_release" publish || fail 'a directory as FORK_REVISION was accepted'
rmdir "$work/repo/FORK_REVISION"; revision 1
if grep -q '^release' "$STUB_LOG"; then fail 'a release was made despite the broken FORK_REVISION'; fi
echo 'ok a broken or missing FORK_REVISION stops the release'

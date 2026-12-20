#!/usr/bin/env bash
# Runs github-release.sh against stub `gh` and `git`: bash scripts/github-release.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=0123456789abcdef0123456789abcdef01234567

mkdir "$work/stub" "$work/repo" "$work/assets"
echo archive > "$work/assets/tradoor-v0.14.2-linux-aarch64.tar.gz"
echo sums > "$work/assets/SHA256SUMS"

# gh: the release list comes from STUB_RELEASES; writes are logged, one line each.
cat > "$work/stub/gh" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  api)
    case "$*" in
      *--slurp*) echo "$STUB_RELEASES" ;;
      *git/ref/heads/*) echo "$GITHUB_SHA" ;;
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
# The workspace version comes from the repository's own Cargo.toml (read by release-tag.sh).
printf '[workspace.package]\nversion = "0.14.2"\n' > "$work/repo/Cargo.toml"
export PATH="$work/stub:$PATH" GITHUB_REPOSITORY=owner/repo GITHUB_REF=refs/heads/release/0.14 GITHUB_SHA=$sha
export STUB_LOG="$work/log" GITHUB_OUTPUT="$work/output"

fail() { echo "FAIL: $*" >&2; exit 1; }
new_release='[[]]'
draft_release='[[{"tag_name":"v0.14.2","draft":true,"prerelease":false}]]'
run() {  # releases-json, then the script's arguments
  : > "$STUB_LOG"
  local releases=$1; shift
  (cd "$work/repo" && STUB_RELEASES=$releases bash "$here/github-release.sh" "$@") >/dev/null
}
line_of() { grep -n -- "$1" "$STUB_LOG" | head -1 | cut -d: -f1; }

export RELEASE_ASSETS_DIR="$work/assets"

run "$new_release" publish
grep -q '^release create v0.14.2 .*--latest ' "$STUB_LOG" && grep -q 'tradoor-v0.14.2-linux-aarch64.tar.gz' "$STUB_LOG" && grep -q 'SHA256SUMS' "$STUB_LOG" || fail "publish did not attach the files: $(cat "$STUB_LOG")"
echo 'ok publish attaches the files to a new release'

run "$draft_release" publish
up=$(line_of '^release upload v0.14.2'); ed=$(line_of '^release edit v0.14.2 .*--draft=false')
[ -n "$up" ] && [ -n "$ed" ] && [ "$up" -lt "$ed" ] || fail "upload must come before the edit that publishes: $(cat "$STUB_LOG")"
grep -q -- '--clobber' "$STUB_LOG" || fail 'upload without --clobber'
echo 'ok publish of a draft uploads, then publishes'

run "$new_release" draft
grep -q '^release create v0.14.2 .*--draft .*SHA256SUMS' "$STUB_LOG" && grep -q 'tar.gz' "$STUB_LOG" || fail "draft did not attach the files: $(cat "$STUB_LOG")"
echo 'ok draft attaches the files'

run "$draft_release" draft
grep -q '^release upload v0.14.2' "$STUB_LOG" || fail 'draft of an existing draft did not upload'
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

# ---- the fork revision: a fourth number in the tag ----
export RELEASE_ASSETS_DIR="$work/assets"
printf '1\n' > "$work/repo/FORK_REVISION"
run "$new_release" draft
grep -q '^release create v0.14.2.1 ' "$STUB_LOG" || fail "FORK_REVISION=1 did not make the tag v0.14.2.1: $(cat "$STUB_LOG")"
echo 'ok FORK_REVISION gives the tag a fourth number'

published() { printf '[[{"tag_name":"%s","draft":false,"prerelease":false}]]' "$1"; }
run "$(published v0.14.2)" publish
grep -q '^release create v0.14.2.1 .*--latest ' "$STUB_LOG" || fail 'the three-number tag of the same version blocked the fork release'
echo 'ok v0.14.2.1 may follow a published v0.14.2'

run "$(published v0.14.2.1)" publish
if grep -q '^release' "$STUB_LOG"; then fail 'an already published tag was touched'; fi
echo 'ok an already published fork tag is left alone'

printf '1\n' > "$work/repo/FORK_REVISION"
if run "$(published v0.14.2.2)" publish 2>/dev/null; then fail 'a newer fork revision did not block an older one'; fi
if run "$(published v0.14.3)" publish 2>/dev/null; then fail 'a newer version did not block an older fork revision'; fi
echo 'ok an older revision never replaces a newer release'

printf '2\n' > "$work/repo/FORK_REVISION"
run "$(published v0.14.2.1)" publish
grep -q '^release create v0.14.2.2 ' "$STUB_LOG" || fail 'revision 2 did not follow revision 1'
echo 'ok the next revision follows the last'

printf 'x\n' > "$work/repo/FORK_REVISION"
if run "$new_release" publish 2>/dev/null; then fail 'a broken FORK_REVISION was accepted'; fi
echo 'ok a broken FORK_REVISION stops the release'

#!/usr/bin/env bash
# Runs production-hold.sh against a stub `gh`: bash scripts/production-hold.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=0123456789abcdef0123456789abcdef01234567
other=fedcba9876543210fedcba9876543210fedcba98

# The stub logs its arguments; a lookup answers from STUB_GET: a sha, 404 or 500.
cat > "$work/gh" <<'STUB'
#!/usr/bin/env bash
echo "$*" >> "$STUB_LOG"
case "$*" in
  *"git/ref/tags/production-hold"*)
    case "$STUB_GET" in
      404) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;
      500) echo 'gh: Server Error (HTTP 500)' >&2; exit 1 ;;
      *) echo "$STUB_GET" ;;
    esac ;;
esac
STUB
chmod +x "$work/gh"
export PATH="$work:$PATH" GITHUB_REPOSITORY=owner/repo STUB_LOG="$work/log"

fail() { echo "FAIL: $*" >&2; exit 1; }
run() { : > "$STUB_LOG"; STUB_GET=$1 bash "$here/production-hold.sh" "${@:2}"; }

out=$(run "$sha" get); [ "$out" = "$sha" ] || fail "get with a tag printed '$out'"
echo 'ok get with a tag'

out=$(run 404 get); [ -z "$out" ] || fail "get without a tag printed '$out'"
echo 'ok get without a tag'

if run 500 get 2>/dev/null; then fail 'get on a 500 succeeded'; fi
echo 'ok get on a 500 fails'

run 404 set "$other"
grep -q -- "--method POST repos/owner/repo/git/refs -f ref=refs/tags/production-hold -f sha=$other" "$STUB_LOG" || fail 'set without a tag did not create it'
echo 'ok set creates the tag'

run "$sha" set "$other"
grep -q -- "--method PATCH repos/owner/repo/git/refs/tags/production-hold -f sha=$other -F force=true" "$STUB_LOG" || fail 'set with a tag did not move it'
echo 'ok set moves the tag'

if run 500 set "$other" 2>/dev/null; then fail 'set on a 500 succeeded'; fi
if grep -q -- '--method' "$STUB_LOG"; then fail 'set wrote after a 500'; fi
echo 'ok set on a 500 writes nothing'

run "$sha" clear
grep -q -- '--method DELETE repos/owner/repo/git/refs/tags/production-hold' "$STUB_LOG" || fail 'clear did not delete'
echo 'ok clear deletes'

run 404 clear
if grep -q -- '--method' "$STUB_LOG"; then fail 'clear without a tag wrote'; fi
echo 'ok clear without a tag does nothing'

if run 404 bogus 2>/dev/null; then fail 'an unknown command succeeded'; fi
echo 'ok unknown command fails'

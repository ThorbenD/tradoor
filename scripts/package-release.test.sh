#!/usr/bin/env bash
# Runs package-release.sh against fake build output: bash scripts/package-release.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=0123456789abcdef0123456789abcdef01234567

mkdir "$work/stub"
printf '#!/bin/sh\necho "rustc 1.95.0 (stub)"\n' > "$work/stub/rustc"
chmod +x "$work/stub/rustc"
export PATH="$work/stub:$PATH"

fail() { echo "FAIL: $*" >&2; exit 1; }

new_inputs() {  # fresh fake build output in $work/in
  rm -rf "$work/in" "$work/out"
  mkdir -p "$work/in/bin" "$work/in/web/assets"
  for b in tradoor-server tradoor-recorder tradoor-backfill; do printf 'bin %s' "$b" > "$work/in/bin/$b"; chmod +x "$work/in/bin/$b"; done
  echo '<html></html>' > "$work/in/web/index.html"
  echo 'x' > "$work/in/web/assets/app.js"
}
pack() { BIN_DIR="$work/in/bin" WEB_DIR="$work/in/web" bash "$here/package-release.sh" "$@"; }

new_inputs
pack v0.14.2 "$sha" "$work/out"
archive="$work/out/tradoor-v0.14.2-linux-aarch64-gen2.tar.gz"
[ "$(bash "$here/release-archive.sh" v0.14.2)" = tradoor-v0.14.2-linux-aarch64-gen2.tar.gz ] || fail 'release-archive.sh names another archive'
[ -f "$archive" ] || fail 'no archive'
listing=$(tar -tzf "$archive" | sed 's#/$##' | sort | tr '\n' ' ')
for want in RELEASE bin/tradoor-server bin/tradoor-recorder bin/tradoor-backfill web/index.html web/assets/app.js; do
  grep -qw -- "$want" <<<"$listing" || fail "archive lacks $want: $listing"
done
echo 'ok archive layout'

tar -xzOf "$archive" RELEASE > "$work/RELEASE"
grep -qx 'tag=v0.14.2' "$work/RELEASE" || fail 'RELEASE tag'
grep -qx "sha=$sha" "$work/RELEASE" || fail 'RELEASE sha'
grep -q '^built=' "$work/RELEASE" || fail 'RELEASE built'
grep -qx 'rust=rustc 1.95.0 (stub)' "$work/RELEASE" || fail 'RELEASE rust'
newest=$(ls "$here/../migrations" | sed -n 's/^V\([0-9]*\)__.*/\1/p' | sort -n | tail -1)
grep -qx "schema=$newest" "$work/RELEASE" || fail "RELEASE schema, expected $newest: $(cat "$work/RELEASE")"
echo 'ok RELEASE keys, with the newest migration as schema'

(cd "$work/out" && sha256sum -c --quiet SHA256SUMS) || fail 'SHA256SUMS does not match'
[ "$(wc -l < "$work/out/SHA256SUMS" | tr -d ' ')" = 1 ] || fail 'SHA256SUMS has more than one line'
echo 'ok SHA256SUMS'

expect_fail() {  # description, then the arguments of pack; no archive may be left behind
  local what=$1; shift
  if pack "$@" 2>/dev/null; then fail "$what: succeeded"; fi
  if ls "$work/out"/*.tar.gz >/dev/null 2>&1; then fail "$what: left an archive"; fi
  echo "ok $what fails"
}

new_inputs; expect_fail 'a bad tag' 0.14.2 "$sha" "$work/out"
new_inputs; expect_fail 'a tag with a suffix' v0.14.2-rc1 "$sha" "$work/out"
new_inputs; expect_fail 'a short sha' v0.14.2 0123abc "$work/out"
new_inputs; rm "$work/in/bin/tradoor-recorder"; expect_fail 'a missing binary' v0.14.2 "$sha" "$work/out"
new_inputs; rm "$work/in/web/index.html"; expect_fail 'a missing index.html' v0.14.2 "$sha" "$work/out"
new_inputs; chmod -x "$work/in/bin/tradoor-server"; expect_fail 'a binary that is not executable' v0.14.2 "$sha" "$work/out"
new_inputs; ln -s index.html "$work/in/web/link.html"; expect_fail 'a symbolic link in the web app' v0.14.2 "$sha" "$work/out"
new_inputs; mkdir "$work/none"; MIGRATIONS_DIR="$work/none" expect_fail 'a build without migrations' v0.14.2 "$sha" "$work/out"

# many links: the message must still come out (a pipe into head would end the script silently under pipefail)
new_inputs; for i in $(seq 12); do ln -s index.html "$work/in/web/link$i.html"; done
msg=$(pack v0.14.2 "$sha" "$work/out" 2>&1 >/dev/null) && fail 'twelve symbolic links were accepted'
grep -q 'symbolic links' <<<"$msg" || fail "no message for many links: $msg"
echo 'ok many symbolic links are reported'

# the fork's four-number tags
new_inputs
pack v0.14.1.1 "$sha" "$work/out" >/dev/null || fail 'v0.14.1.1 was refused'
[ -f "$work/out/tradoor-v0.14.1.1-linux-aarch64-gen2.tar.gz" ] || fail 'no archive named after the four-number tag'
echo 'ok a four-number tag is packed'
for bad in v0.14.1.0 v0.14.1.01 v0.14.1.1.1 v0.14.1. v0.14.1.x v0.14.1-rc1 v0.14.1.1234567 v1234567.0.0 v01.2.3; do
  new_inputs
  if pack "$bad" "$sha" "$work/out" >/dev/null 2>&1; then fail "tag $bad was accepted"; fi
done
echo 'ok malformed tags are refused'

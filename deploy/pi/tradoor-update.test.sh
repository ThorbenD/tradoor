#!/usr/bin/env bash
# Tests the release choice and the download checks of tradoor-update with a stub curl and ldd:
#   bash deploy/pi/tradoor-update.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo_root=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=0123456789abcdef0123456789abcdef01234567
other=fedcba9876543210fedcba9876543210fedcba98

fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { echo "ok $*"; }

# ---- stubs: curl answers from $FIX, ldd from LDD_BAD ----
mkdir -p "$work/stub" "$work/fix"
cat > "$work/stub/curl" <<'STUB'
#!/usr/bin/env bash
out=""; url=""
while [ $# -gt 0 ]; do
  case $1 in
    -o) out=$2; shift 2 ;;
    -m|-H|--max-filesize|--proto|--proto-redir) shift 2 ;;
    -*) shift ;;
    *) url=$1; shift ;;
  esac
done
case $url in
  *api.github.com/repos/*/releases\?*) src=$FIX/releases.json ;;
  *api.github.com/repos/*/commits/*) src=$FIX/commits-${url##*/}.json ;;
  *) src=$FIX/${url##*/} ;;
esac
[ -f "$src" ] || exit 22
if [ -n "$out" ]; then cp "$src" "$out"; else cat "$src"; fi
STUB
cat > "$work/stub/ldd" <<'STUB'
#!/usr/bin/env bash
echo "	libc.so.6 => /lib/aarch64-linux-gnu/libc.so.6 (0x1)"
if [ -n "${LDD_BAD:-}" ]; then echo "	libgone.so.1 => not found"; fi
STUB
printf '#!/bin/sh\necho "rustc 1.95.0 (stub)"\n' > "$work/stub/rustc"
chmod +x "$work/stub/curl" "$work/stub/ldd" "$work/stub/rustc"
export PATH="$work/stub:$PATH" FIX="$work/fix"

# ---- load the script without running it ----
export TRADOOR_UPDATE_TEST=1 CONF=/nonexistent APP_DIR="$work/app" STATE="$work/state" OUT="$work/out" BUILD_HOME="$work/home" \
       BUILD_USER="$(id -un)" REPO=owner/repo COOLDOWN_HOURS=24
mkdir -p "$APP_DIR/releases" "$STATE" "$OUT"
# shellcheck disable=SC1091
source "$here/tradoor-update"
set +e
trap - EXIT ERR

now=$(date +%s)
iso() { python3 -c "import sys,time; print(time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(int(sys.argv[1]))))" "$1"; }
old=$(iso $((now - 5 * 86400)))
newer=$(iso $((now - 3 * 86400)))   # published after $old, still outside the cooldown
fresh=$(iso $((now - 3600)))

install_current() {  # tag: pretend it is installed
  rm -rf "$APP_DIR/releases"/* "$APP_DIR/current"
  mkdir -p "$APP_DIR/releases/$1"
  printf 'tag=%s\nsha=%s\n' "$1" "$other" > "$APP_DIR/releases/$1/RELEASE"
  ln -s "releases/$1" "$APP_DIR/current"
}
release_json() {  # tag published complete(1|0)
  local assets='[]'
  [ "$3" = 1 ] && assets="[{\"name\":\"tradoor-$1-linux-aarch64-gen2.tar.gz\",\"state\":\"uploaded\",\"size\":1234},{\"name\":\"SHA256SUMS\",\"state\":\"uploaded\",\"size\":99}]"
  [ "$3" = legacy ] && assets="[{\"name\":\"tradoor-$1-linux-aarch64.tar.gz\",\"state\":\"uploaded\",\"size\":1234},{\"name\":\"SHA256SUMS\",\"state\":\"uploaded\",\"size\":99}]"
  [ "$3" = gen3 ] && assets="[{\"name\":\"tradoor-$1-linux-aarch64-gen3.tar.gz\",\"state\":\"uploaded\",\"size\":1234},{\"name\":\"SHA256SUMS\",\"state\":\"uploaded\",\"size\":99}]"
  [ "$3" = empty ] && assets="[{\"name\":\"tradoor-$1-linux-aarch64-gen2.tar.gz\",\"state\":\"uploaded\",\"size\":0},{\"name\":\"SHA256SUMS\",\"state\":\"uploaded\",\"size\":99}]"
  [ "$3" = starter ] && assets="[{\"name\":\"tradoor-$1-linux-aarch64-gen2.tar.gz\",\"state\":\"starter\",\"size\":1234},{\"name\":\"SHA256SUMS\",\"state\":\"uploaded\",\"size\":99}]"
  printf '{"tag_name":"%s","published_at":"%s","draft":false,"prerelease":false,"assets":%s}' "$1" "$2" "$assets"
}
set_releases() { local IFS=,; echo "[$*]" > "$FIX/releases.json"; }
echo "{\"sha\":\"$sha\"}" > "$FIX/commits-v0.14.2.json"
echo "{\"sha\":\"$sha\"}" > "$FIX/commits-v0.14.3.json"
: > "$STATE/skip"

# ---- ver_gt ----
ver_gt v0.14.2 v0.14.1 || fail 'v0.14.2 is newer than v0.14.1'
ver_gt v0.14.1 v0.14.2 && fail 'v0.14.1 is not newer than v0.14.2'
ver_gt v0.14.2 v0.14.2 && fail 'equal tags are not newer'
ver_gt v0.12.0 v0.9.0 || fail 'v0.12.0 is newer than v0.9.0'
ver_gt v0.9.0 v0.12.0 && fail 'v0.9.0 is not newer than v0.12.0'
ver_gt v1.0.0 v0.99.99 || fail 'v1.0.0 is newer than v0.99.99'
ver_gt v0.14.2 main-0123456789ab || fail 'any release is newer than a name that is no tag'
ver_gt main-0123456789ab v0.14.2 && fail 'a name that is no tag is not newer'
ver_gt v0.14.1.1 v0.14.1 || fail 'v0.14.1.1 is newer than v0.14.1'
ver_gt v0.14.1 v0.14.1.1 && fail 'v0.14.1 is not newer than v0.14.1.1'
ver_gt v0.14.1.2 v0.14.1.1 || fail 'v0.14.1.2 is newer than v0.14.1.1'
ver_gt v0.14.1.1 v0.14.1.1 && fail 'equal fork tags are not newer'
ver_gt v0.14.2 v0.14.1.9 || fail 'v0.14.2 is newer than any v0.14.1.x'
ver_gt v0.14.1.9 v0.14.2 && fail 'v0.14.1.9 is not newer than v0.14.2'
ver_gt v0.14.1.10 v0.14.1.9 || fail 'v0.14.1.10 is newer than v0.14.1.9 (numbers, not text)'
ver_gt v0.14.1.9 v0.14.1.10 && fail 'v0.14.1.9 is not newer than v0.14.1.10'
ver_gt v0.14.10.1 v0.14.9.7 || fail 'v0.14.10.1 is newer than v0.14.9.7'
ver_gt v0.14.1.999999 v0.14.1.999998 || fail 'six digits compare exactly'
ver_gt v0.14.1.1.1 v0.14.1 && fail 'a five-number tag is no tag'
# Not tags, so never installed and never compared: .0 would equal the version itself, long numbers overflow.
for notag in v0.14.1.0 v0.14.1.01 v01.2.3 v0.14.1.1234567 v1234567.0.0 v9223372036854775808.0.0 v0.14.1.1234567890123456789 v0.14.1.; do
  ver_gt "$notag" v0.14.1 && fail "$notag was taken for a tag"
  [[ $notag =~ $TAG_RE ]] && fail "$notag matches the tag pattern"
done
for tag in v0.14.1 v0.14.1.1 v0.14.1.999999 v0.0.0 v0.12.105; do [[ $tag =~ $TAG_RE ]] || fail "$tag does not match the tag pattern"; done
ok 'ver_gt'

# ---- list_releases ----
set_releases "$(release_json v0.14.2 "$old" 1)" "$(release_json v0.14.1 "$old" 0)" \
  '{"tag_name":"v0.15.0","published_at":"'"$old"'","draft":true,"prerelease":false,"assets":[]}' \
  '{"tag_name":"v0.16.0-rc1","published_at":"'"$old"'","draft":false,"prerelease":true,"assets":[]}'
listing=$(list_releases)
grep -qE "^v0.14.2 [0-9]+ 1$" <<<"$listing" || fail "complete release not marked 1: $listing"
grep -qE "^v0.14.1 [0-9]+ 0$" <<<"$listing" || fail "release without assets not marked 0: $listing"
grep -q 'v0.15.0\|v0.16.0' <<<"$listing" && fail "draft or prerelease listed: $listing"
ok 'list_releases marks complete releases and drops drafts and prereleases'
set_releases "$(release_json v0.14.2 "$old" empty)" "$(release_json v0.14.1 "$old" starter)"
listing=$(list_releases)
grep -qE "^v0.14.2 [0-9]+ 0$" <<<"$listing" && grep -qE "^v0.14.1 [0-9]+ 0$" <<<"$listing" || fail "an empty or unfinished upload counts as complete: $listing"
ok 'list_releases wants uploaded assets that are not empty'
set_releases "$(release_json v0.15.0.1 "$old" 1)" "$(release_json v0.14.1.1 "$old" legacy)" "$(release_json v0.16.0.1 "$old" gen3)"
listing=$(list_releases)
grep -qE "^v0.15.0.1 [0-9]+ 1$" <<<"$listing" && grep -qE "^v0.14.1.1 [0-9]+ 1$" <<<"$listing" || fail "this generation or a release from before the generations is not complete: $listing"
grep -qE "^v0.16.0.1 [0-9]+ new$" <<<"$listing" || fail "an archive of a newer generation is not marked new: $listing"
ok 'list_releases takes its own archive generation and older releases, and marks a newer generation'
# The updater before the generations looked for exactly this name: a release packed now has no such archive.
[[ "$(bash "$repo_root/scripts/release-archive.sh" v0.15.0.1)" != "$(legacy_archive_name v0.15.0.1)" ]] || fail 'a release packed now is visible to the updater before the generations'
[ "$(bash "$repo_root/scripts/release-archive.sh" v0.15.0.1)" = "$(archive_name v0.15.0.1)" ] || fail 'packaging and updater disagree on the archive name'
ok 'packaging uses the generation of this updater, which an updater before the generations never finds'

# ---- decide ----
CAND=""
try_decide() { CAND=""; CAND_SHA=""; decide 2>/dev/null; }

install_current v0.12.105
set_releases "$(release_json v0.14.2 "$old" 1)"
try_decide || fail 'decide found no candidate for a complete newer release'
[ "$CAND" = v0.14.2 ] && [ "$CAND_SHA" = "$sha" ] || fail "wrong candidate: $CAND $CAND_SHA"
ok 'decide picks a complete newer release and its commit'

set_releases "$(release_json v0.14.2 "$old" 0)"
try_decide && fail 'a release without assets was chosen'
ok 'decide waits for a release without assets'

set_releases "$(release_json v0.14.2 "$fresh" 1)"
try_decide && fail 'a release inside the cooldown was chosen'
ok 'decide keeps the cooldown'

set_releases "$(release_json v0.14.2 "$old" 1)"
echo v0.14.2 > "$STATE/skip"
try_decide && fail 'a skipped release was chosen'
: > "$STATE/skip"
ok 'decide honours the skip list'

install_current v0.14.2
set_releases "$(release_json v0.14.2 "$old" 1)"
try_decide && fail 'the installed release was chosen'
ok 'decide does nothing when the newest is installed'

set_releases "$(release_json v0.14.1 "$old" 1)"
try_decide && fail 'a downgrade was chosen'
ok 'decide never downgrades'

echo "{\"sha\":\"$sha\"}" > "$FIX/commits-v0.14.1.1.json"
install_current v0.14.1
set_releases "$(release_json v0.14.1.1 "$newer" 1)" "$(release_json v0.14.1 "$old" 1)"
try_decide || fail 'decide did not take the fork revision of the installed version'
[ "$CAND" = v0.14.1.1 ] && [ "$CAND_SHA" = "$sha" ] || fail "wrong candidate: $CAND $CAND_SHA"
install_current v0.14.1.1
try_decide && fail 'the installed fork release was chosen again'
ok 'decide follows a fork revision (v0.14.1 -> v0.14.1.1) and stops there'

install_current v0.12.105
set_releases "$(release_json v0.14.3 "$newer" 1)" "$(release_json v0.14.2 "$old" 1)"
mv "$FIX/commits-v0.14.3.json" "$FIX/commits-v0.14.3.hidden"
try_decide && fail "fell back to an older release ($CAND) although the newest one's commit is unknown"
[ -z "$CAND" ] || fail "CAND set: $CAND"
mv "$FIX/commits-v0.14.3.hidden" "$FIX/commits-v0.14.3.json"
ok 'decide waits when the commit of the newest release cannot be found'

set_releases "$(release_json v0.14.3 "$newer" 0)" "$(release_json v0.14.2 "$old" 1)"
try_decide && [ "$CAND" = v0.14.2 ] || fail "the newest release has no build, expected v0.14.2, got '$CAND'"
ok 'decide passes over a newest release that has no build yet'

echo "{\"sha\":\"$sha\"}" > "$FIX/commits-v0.16.0.1.json"
tg() { echo "$*" >> "$work/tg.log"; }
: > "$work/tg.log"
install_current v0.14.2
set_releases "$(release_json v0.16.0.1 "$newer" gen3)" "$(release_json v0.14.3 "$old" 1)"
try_decide && [ "$CAND" = v0.14.3 ] || fail "a release for a newer updater was not passed over: '$CAND'"
try_decide
grep -q 'v0.16.0.1 braucht einen neueren tradoor-update' "$work/tg.log" || fail 'no Telegram for a release that needs a newer updater'
[ "$(wc -l < "$work/tg.log" | tr -d ' ')" = 1 ] || fail "expected one Telegram for that release: $(cat "$work/tg.log")"
ok 'decide passes over a release for a newer updater and reports it once'

install_current main-0123456789ab
set_releases "$(release_json v0.14.2 "$old" 1)"
try_decide && [ "$CAND" = v0.14.2 ] || fail 'an adopted install (main-<sha>) was not upgraded'
ok 'decide upgrades an adopted install'

# ---- the archive checks ----
mkdir -p "$work/bin_x" "$work/in/bin" "$work/in/web"
elf() {  # file machine-bytes (octal escapes): a 64-bit little-endian ELF header, 24 bytes
  printf '\177ELF\002\001\001\000\000\000\000\000\000\000\000\000\002\000%b\000\000\000\000\000' "$2" > "$1"
  chmod +x "$1"
}
make_inputs() {  # machine for the binaries
  rm -rf "$work/in"; mkdir -p "$work/in/bin" "$work/in/web"
  for b in tradoor-server tradoor-recorder tradoor-backfill; do elf "$work/in/bin/$b" "$1"; done
  echo '<html></html>' > "$work/in/web/index.html"
}
AARCH64='\267\000'; X86='\076\000'
arch_name=tradoor-v0.14.2-linux-aarch64-gen2.tar.gz

publish() {  # archive dir with the archive and its SHA256SUMS in $FIX
  rm -f "$FIX/$arch_name" "$FIX/SHA256SUMS"
  BIN_DIR="$work/in/bin" WEB_DIR="$work/in/web" bash "$repo_root/scripts/package-release.sh" v0.14.2 "$sha" "$FIX" >/dev/null
}
FETCH_RC=0
fetch() { rm -rf "$OUT/v0.14.2"; ( cmd__fetch v0.14.2 "${1:-$sha}" ) >"$work/fetch.log" 2>&1; FETCH_RC=$?; return $FETCH_RC; }
# reject PATTERN MESSAGE [sha]: the fetch must fail, and for the reason the pattern names
reject() {
  local pat=$1 msg=$2; shift 2
  if fetch "$@"; then fail "$msg"; fi
  grep -q -- "$pat" "$work/fetch.log" || fail "$msg: rejected for another reason: $(cat "$work/fetch.log")"
  [ "$FETCH_RC" != 75 ] || fail "$msg: reported as a download problem (75), not as a failed check"
}
raw_publish() {  # an archive made by hand, whatever the packaging script would refuse
  rm -f "$FIX/$arch_name" "$FIX/SHA256SUMS"
  printf 'tag=v0.14.2\nsha=%s\nbuilt=x\nrust=x\n' "$sha" > "$work/in/RELEASE"
  tar -czf "$FIX/$arch_name" -C "$work/in" bin web RELEASE
  (cd "$FIX" && sha256sum "$arch_name" > SHA256SUMS)
}

make_inputs "$AARCH64"; publish
fetch || fail 'a good archive was rejected'
[ -f "$OUT/v0.14.2/RELEASE" ] && [ -x "$OUT/v0.14.2/bin/tradoor-server" ] && [ -f "$OUT/v0.14.2/web/index.html" ] || fail 'the good archive was not extracted'
[ ! -e "$OUT/v0.14.2/dl" ] || fail 'the download directory was left behind'
ok 'cmd__fetch installs a good archive'

grep -q 'schema=' "$OUT/v0.14.2/RELEASE" || fail 'the packed RELEASE names no schema'
legacy_name=tradoor-v0.14.2-linux-aarch64.tar.gz
mv "$FIX/$arch_name" "$FIX/$legacy_name"; (cd "$FIX" && sha256sum "$legacy_name" > SHA256SUMS)
fetch || fail "an archive from before the generations was rejected: $(cat "$work/fetch.log")"
grep -q "Lade $legacy_name" "$work/fetch.log" || fail 'the legacy archive was not the one fetched'
rm -f "$FIX/$legacy_name"
ok 'cmd__fetch still takes the archive of a release from before the generations'
publish

reject 'RELEASE-Commit passt nicht' 'an archive for another commit was accepted' "$other"
ok 'cmd__fetch rejects a RELEASE whose commit is not the tag'

publish; printf 'tampered' >> "$FIX/$arch_name"
reject 'Prüfsumme falsch' 'an archive with a wrong sum was accepted'
ok 'cmd__fetch rejects a wrong checksum'

publish; : > "$FIX/SHA256SUMS"
reject 'SHA256SUMS nennt' 'an empty SHA256SUMS was accepted'
publish; mv "$FIX/$arch_name" "$FIX/tradoor-v0.14.2-linux-aarch64-gen3.tar.gz"; (cd "$FIX" && sha256sum tradoor-v0.14.2-linux-aarch64-gen3.tar.gz > SHA256SUMS)
reject 'SHA256SUMS nennt weder' 'an archive of a newer generation was fetched'
rm -f "$FIX/tradoor-v0.14.2-linux-aarch64-gen3.tar.gz"
# A later updater (generation 3) still installs this generation's archives.
publish
fetch_gen3() { rm -rf "$OUT/v0.14.2"; ( ARCHIVE_GEN=3; cmd__fetch v0.14.2 "$sha" ) >"$work/fetch.log" 2>&1; }
fetch_gen3 || fail "an updater of generation 3 rejected a generation-2 archive: $(cat "$work/fetch.log")"
grep -q "Lade $arch_name" "$work/fetch.log" || fail 'generation 3 fetched another archive'
listing=$(ARCHIVE_GEN=3; set_releases "$(release_json v0.14.2 "$old" 1)"; list_releases)
grep -qE "^v0.14.2 [0-9]+ 1$" <<<"$listing" || fail "generation 3 does not count a generation-2 release as complete: $listing"
ok 'an updater of a later generation still lists and fetches older generations'
publish; sed 's/^[0-9a-f]*/0000000000000000000000000000000000000000000000000000000000000000/' "$FIX/SHA256SUMS" > "$FIX/s" && mv "$FIX/s" "$FIX/SHA256SUMS"
reject 'Prüfsumme falsch' 'a wrong sum line was accepted'
ok 'cmd__fetch rejects an empty or wrong SHA256SUMS'

evil_archive() {  # name-in-archive [link-target]
  python3 - "$FIX/$arch_name" "$1" "${2:-}" <<'PY'
import io, sys, tarfile
path, name, link = sys.argv[1:4]
with tarfile.open(path, 'w:gz') as t:
    info = tarfile.TarInfo(name)
    if link:
        info.type = tarfile.SYMTYPE; info.linkname = link; t.addfile(info)
    else:
        data = b'x'; info.size = 1; t.addfile(info, io.BytesIO(data))
PY
  (cd "$FIX" && sha256sum "$arch_name" > SHA256SUMS)
}
evil_archive '../escaped'; reject 'unzulässige Pfade' 'a ../ member was accepted'
[ ! -e "$OUT/escaped" ] && [ ! -e "$work/escaped" ] || fail 'a ../ member was extracted'
evil_archive '/tmp/tradoor-test-escaped'; reject 'unzulässige Pfade' 'an absolute member was accepted'
[ ! -e /tmp/tradoor-test-escaped ] || fail 'an absolute member was extracted'
evil_archive 'bin/link' '/etc/passwd'; reject 'enthält Links' 'a symlink member was accepted'
ok 'cmd__fetch rejects ../, absolute and link members before extracting'

long_archive() {  # first-member [link-target]: a bad member first, then enough ordinary ones to fill the pipe
  python3 - "$FIX/$arch_name" "$1" "${2:-}" <<'PY'
import io, sys, tarfile
path, name, link = sys.argv[1:4]
with tarfile.open(path, 'w:gz') as t:
    info = tarfile.TarInfo(name)
    if link:
        info.type = tarfile.SYMTYPE; info.linkname = link; t.addfile(info)
    else:
        info.size = 1; t.addfile(info, io.BytesIO(b'x'))
    for n in range(60000):
        i = tarfile.TarInfo('web/assets/file-%d.js' % n); i.size = 0; t.addfile(i)
PY
  (cd "$FIX" && sha256sum "$arch_name" > SHA256SUMS)
}
long_archive '../escaped'; reject 'unzulässige Pfade' 'a ../ member before a long list was accepted'
long_archive 'bin/link' '/etc/passwd'; reject 'enthält Links' 'a link before a long list was accepted'
ok 'cmd__fetch rejects a bad first member followed by a long list'

evil_archive 'etc/cron.d/x'; reject 'unzulässige Pfade' 'a member outside bin/, web/ and RELEASE was accepted'
ok 'cmd__fetch allows only bin/, web/ and RELEASE'

make_inputs "$AARCH64"; publish; rm "$FIX/$arch_name"
fetch && fail 'a missing archive was accepted'
[ "$FETCH_RC" = 75 ] || fail "a missing archive should exit 75, got $FETCH_RC"
ok 'cmd__fetch tells a missing download (75) from a failed check'

make_inputs "$X86"; publish
reject 'kein aarch64-Binary' 'an x86 binary was accepted'
ok 'cmd__fetch rejects a binary of another architecture'

make_inputs "$AARCH64"; echo 'not an ELF file' > "$work/in/bin/tradoor-recorder"; chmod +x "$work/in/bin/tradoor-recorder"; publish
reject 'kein aarch64-Binary' 'a text file as binary was accepted'
ok 'cmd__fetch rejects a file that is no ELF binary'

make_inputs "$AARCH64"; rm "$work/in/web/index.html"; echo x > "$work/in/web/other.txt"; raw_publish
reject 'index.html fehlt' 'a build without index.html was accepted'
ok 'cmd__fetch rejects a build without web/index.html'

make_inputs "$AARCH64"; publish
LDD_BAD=1 reject 'Bibliotheken fehlen' 'a binary with a missing library was accepted'
ok 'cmd__fetch rejects a binary with a missing library'

# ---- an archive that unpacks to more than the limit ----
big_archive() {  # a few bytes compressed, many unpacked
  python3 - "$FIX/$arch_name" <<'PY'
import io, sys, tarfile
with tarfile.open(sys.argv[1], 'w:gz') as t:
    i = tarfile.TarInfo('web/big.bin'); i.size = 200000; t.addfile(i, io.BytesIO(b'\0' * 200000))
PY
  (cd "$FIX" && sha256sum "$arch_name" > SHA256SUMS)
}
big_archive
MAX_UNPACKED_BYTES=100000 reject 'entpackt größer' 'an archive that unpacks past the limit was accepted'
ok 'cmd__fetch rejects an archive that unpacks past the limit'

# ---- download problems: one Telegram per release, and they do not count towards the skip list ----
tg() { echo "$*" >> "$work/tg.log"; }
printf '#!/bin/sh\nexit ${STUB_RC:-0}\n' > "$work/stub/systemd-run"; chmod +x "$work/stub/systemd-run"
: > "$work/tg.log"; rm -f "$STATE"/fails.* "$STATE"/netfail.*; : > "$STATE/skip"
STUB_RC=75 build_release v0.14.2 "$sha" 2>/dev/null; STUB_RC=75 build_release v0.14.2 "$sha" 2>/dev/null; STUB_RC=75 build_release v0.14.2 "$sha" 2>/dev/null
[ "$(wc -l < "$work/tg.log" | tr -d ' ')" = 1 ] || fail "expected one Telegram for three download problems, got: $(cat "$work/tg.log")"
[ ! -e "$STATE/fails.v0.14.2" ] || fail 'a download problem counted as a failed check'
is_skipped v0.14.2 && fail 'a download problem put the release on the skip list'
ok 'a download problem sends one Telegram and never skips the release'

: > "$work/tg.log"
STUB_RC=1 build_release v0.14.2 "$sha" 2>/dev/null; STUB_RC=1 build_release v0.14.2 "$sha" 2>/dev/null
is_skipped v0.14.2 || fail 'two failed checks did not skip the release'
[ "$(wc -l < "$work/tg.log" | tr -d ' ')" = 2 ] || fail "each failed check should report: $(cat "$work/tg.log")"
: > "$STATE/skip"
ok 'failed checks still count and skip after two'

# ---- the environment does not redirect the root script outside tests ----
got=$(env -u TRADOOR_UPDATE_TEST REPO=evil/repo APP_DIR=/evil CONF=/evil/conf STATE=/evil/state OUT=/evil/out \
  BUILD_USER=evil BUILD_HOME=/evil/home MAX_UNPACKED_BYTES=999999999999 \
  bash -c 'source "$1"; echo "$REPO $APP_DIR $STATE $BUILD_USER $BUILD_HOME $MAX_UNPACKED_BYTES"' _ "$here/tradoor-update")
[ "$got" = "ThorbenD/tradoor /var/www/tradoor /var/lib/tradoor-update tradoor-build /var/lib/tradoor-build 500000000" ] || fail "the environment redirected the updater: $got"
ok 'REPO, paths, build user and size limit are not taken from the environment'

#!/usr/bin/env bash
# Packs a built release for the Pi: bash scripts/package-release.sh <tag> <sha> <out-dir>
#
# Reads the binaries from $BIN_DIR (default target/release) and the web app from $WEB_DIR
# (default web/dist). Writes <out-dir>/tradoor-<tag>-linux-aarch64-gen<N>.tar.gz (the name from
# scripts/release-archive.sh), laid out like a release directory on the Pi (bin/, web/, RELEASE),
# and <out-dir>/SHA256SUMS for it. RELEASE names the newest migration (schema=), so the updater can
# refuse a rollback to this release on a database it cannot start on.
# Nothing is written unless every input is there.
set -euo pipefail

die() { echo "package-release: $*" >&2; exit 1; }

tag=${1:-}; sha=${2:-}; out=${3:-}
[[ $tag =~ ^v(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})(\.[1-9][0-9]{0,5})?$ ]] || die "expected a tag such as v0.14.1 or v0.14.1.1, got '$tag'"
[[ $sha =~ ^[0-9a-f]{40}$ ]] || die "expected the 40-hex commit of the tag, got '$sha'"
[[ -n $out ]] || die 'usage: package-release.sh <tag> <sha> <out-dir>'

bin_dir=${BIN_DIR:-target/release}
web_dir=${WEB_DIR:-web/dist}
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
migrations=${MIGRATIONS_DIR:-$tools/../migrations}
schema=$(find "$migrations" -maxdepth 1 -name 'V*__*.sql' -exec basename {} \; 2>/dev/null | sed -n 's/^V\([0-9][0-9]*\)__.*/\1/p' | sort -n | tail -1)
[[ $schema =~ ^[0-9]+$ ]] || die "no migrations in $migrations"
name=$(bash "$tools/release-archive.sh" "$tag")
binaries=(tradoor-server tradoor-recorder tradoor-backfill)
for b in "${binaries[@]}"; do
  [[ -f $bin_dir/$b && -x $bin_dir/$b ]] || die "$bin_dir/$b is missing or not executable"
done
[[ -f $web_dir/index.html ]] || die "$web_dir/index.html is missing"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/bin"
for b in "${binaries[@]}"; do cp "$bin_dir/$b" "$stage/bin/$b"; done
cp -R "$web_dir" "$stage/web"
# The Pi refuses an archive with links, so a release with one would never be installed.
links=$(find "$stage" -type l)
[[ -z $links ]] || die "the build contains symbolic links, which the Pi refuses: $(head -5 <<<"$links" | tr '\n' ' ')"
printf 'tag=%s\nsha=%s\nbuilt=%s\nrust=%s\nschema=%s\n' "$tag" "$sha" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(rustc --version)" "$schema" > "$stage/RELEASE"

# GNU tar can give a stable order and root ownership; other tars still pack, just without.
tar_opts=()
if tar --version 2>/dev/null | grep -q 'GNU tar'; then tar_opts=(--sort=name --owner=0 --group=0 --numeric-owner); fi

mkdir -p "$out"
tar ${tar_opts[@]+"${tar_opts[@]}"} -C "$stage" -czf "$out/$name.tmp" bin web RELEASE
mv "$out/$name.tmp" "$out/$name"
(cd "$out" && sha256sum "$name" > SHA256SUMS)
echo "packed $out/$name"

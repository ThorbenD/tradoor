#!/usr/bin/env bash
# Runs release-tag.sh against fake manifests: bash scripts/release-tag.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { echo "ok $*"; }

manifest() {  # workspace version: a fresh directory with a Cargo.toml, no FORK_REVISION
  rm -rf "$work/repo"; mkdir "$work/repo"
  cat > "$work/repo/Cargo.toml" <<TOML
[workspace]
members = ["crates/a"]

[workspace.dependencies]
serde = { version = "1.0.200" }
version = "9.9.9"

[workspace.package]
version = "$1"
edition = "2021"

[package]
version = "7.7.7"
TOML
}
tag() { (cd "$work/repo" && bash "$here/release-tag.sh" "$@"); }
revision() { printf -- "$1" >"$work/repo/FORK_REVISION"; }  # printf format, so \n and \r can be tested

manifest 0.14.1
[ "$(tag)" = v0.14.1 ] || fail "without FORK_REVISION the tag is the plain version, got $(tag)"
[ "$(tag --version)" = 0.14.1 ] || fail "--version: $(tag --version)"
ok 'no FORK_REVISION: the plain upstream-style tag'

revision '1\n'
[ "$(tag)" = v0.14.1.1 ] || fail "tag with revision 1: $(tag)"
[ "$(tag --version)" = 0.14.1 ] || fail '--version must not carry the revision'
revision '12'
[ "$(tag)" = v0.14.1.12 ] || fail "revision without a newline: $(tag)"
ok 'FORK_REVISION adds the fourth field, --version stays the workspace version'

for bad in '' '0\n' '01\n' '1a\n' '-1\n' '1.1\n' '1 2\n' '1\n2\n' '1\r\n' ' 1\n'; do
  revision "$bad"
  if tag >/dev/null 2>&1; then fail "FORK_REVISION '$bad' was accepted"; fi
done
ok 'FORK_REVISION must be one positive whole number'

manifest 0.14.1-rc1; revision '1\n'
if tag >/dev/null 2>&1; then fail 'a pre-release version was accepted'; fi
manifest 0.14; if tag >/dev/null 2>&1; then fail 'a two-number version was accepted'; fi
rm -rf "$work/repo"; mkdir "$work/repo"; echo '[package]' > "$work/repo/Cargo.toml"
if tag >/dev/null 2>&1; then fail 'a manifest without a workspace version was accepted'; fi
ok 'only a stable X.Y.Z workspace version is accepted'

manifest 0.14.1
if tag --bogus >/dev/null 2>&1; then fail 'an unknown option was accepted'; fi
ok 'unknown options fail'

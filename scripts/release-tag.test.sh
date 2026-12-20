#!/usr/bin/env bash
# Runs release-tag.sh against fake manifests: bash scripts/release-tag.test.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { echo "ok $*"; }

manifest() {  # workspace version: a fresh directory with a Cargo.toml and FORK_REVISION=1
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
  echo 1 > "$work/repo/FORK_REVISION"
}
tag() { (cd "$work/repo" && bash "$here/release-tag.sh" "$@"); }
revision() { printf -- "$1" > "$work/repo/FORK_REVISION"; }  # printf format, so \n and \r can be tested
# fails, and says it with this text on stderr
rejects() {  # message-pattern, description, then the script's arguments
  local pattern=$1 what=$2 err; shift 2
  if err=$(tag "$@" 2>&1 >/dev/null); then fail "$what was accepted"; fi
  grep -q -- "$pattern" <<<"$err" || fail "$what failed with the wrong message: $err"
}

manifest 0.14.1
[ "$(tag)" = v0.14.1.1 ] || fail "tag with revision 1: $(tag)"
[ "$(tag --version)" = 0.14.1 ] || fail "--version: $(tag --version)"
revision '12'
[ "$(tag)" = v0.14.1.12 ] || fail "revision without a newline: $(tag)"
revision '999999\n'
[ "$(tag)" = v0.14.1.999999 ] || fail "six digits: $(tag)"
ok 'the tag is the version plus the revision; --version stays the workspace version'

for bad in '' '0\n' '01\n' '1a\n' '-1\n' '1.1\n' '1 2\n' '1\n2\n' '1\r\n' ' 1\n' '1000000\n' '9223372036854775808\n' '1234567890123456789\n'; do
  revision "$bad"
  rejects 'FORK_REVISION must hold' "FORK_REVISION '$bad'"
done
ok 'FORK_REVISION must be one positive whole number of at most six digits'

manifest 0.14.1; rm "$work/repo/FORK_REVISION"
rejects 'FORK_REVISION is missing' 'a missing FORK_REVISION'
rejects 'FORK_REVISION is missing' 'a missing FORK_REVISION with --version' --version
manifest 0.14.1; rm "$work/repo/FORK_REVISION"; mkdir "$work/repo/FORK_REVISION"
rejects 'FORK_REVISION is missing' 'a directory named FORK_REVISION'
ok 'a missing FORK_REVISION (or a directory) fails instead of giving the upstream name'

manifest 0.14.1; revision '1\n::set-output name=x::y\n::error::boom\n'
err=$(tag 2>&1 >/dev/null) || true
grep -q '^::' <<<"$err" && fail "a workflow command reached the start of a line: $err"
[ "$(wc -l <<<"$err" | tr -d ' ')" = 1 ] || fail "the message spans several lines: $err"
manifest 0.14.1; revision "$(printf 'x%.0s' $(seq 500))"
[ "$(tag 2>&1 >/dev/null | wc -c | tr -d ' ')" -lt 400 ] || fail 'the message repeats a long file'
ok 'the error message does not echo file content as it is'

for v in 0.14.1-rc1 0.14 0.14.1.2 1234567.0.0 01.2.3 ''; do
  manifest "$v"; rejects 'stable workspace version' "version '$v'"
done
rm -rf "$work/repo"; mkdir "$work/repo"; echo '[package]' > "$work/repo/Cargo.toml"; echo 1 > "$work/repo/FORK_REVISION"
rejects 'stable workspace version' 'a manifest without a workspace version'
ok 'only a stable X.Y.Z workspace version is accepted'

manifest 0.14.1
sed 's/$/\r/' "$work/repo/Cargo.toml" > "$work/crlf" && mv "$work/crlf" "$work/repo/Cargo.toml"
[ "$(tag)" = v0.14.1.1 ] || fail "Cargo.toml with CRLF line ends: $(tag)"
manifest 0.14.1
sed 's/^\[workspace.package\]$/[workspace.package]   # the version of every crate/' "$work/repo/Cargo.toml" > "$work/c" && mv "$work/c" "$work/repo/Cargo.toml"
[ "$(tag)" = v0.14.1.1 ] || fail "a comment after the section header: $(tag)"
ok 'CRLF line ends and a comment after the header are fine'

manifest 0.14.1
rejects 'usage' 'an unknown option' --bogus
rejects 'usage' 'an extra argument' --version extra
rejects 'usage' 'two arguments' extra --version
ok 'unknown options and extra arguments fail'

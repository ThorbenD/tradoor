#!/usr/bin/env bash
# Prints the release tag of the checked-out commit: bash scripts/release-tag.sh [--version]
#
# The tag is v<workspace version> from Cargo.toml plus ".<n>", where n is the positive whole
# number in the file FORK_REVISION. That fourth field is the fork's own counter on top of the
# upstream version (v0.14.1.1 follows upstream's v0.14.1), so a fork release never takes a name
# that upstream could publish. The file is required: without it the tag would be exactly such
# a name. With --version the script prints the workspace version alone (it still needs the file,
# so that a broken checkout is noticed early).
# Reads Cargo.toml and FORK_REVISION in the current directory. Numbers have at most six digits,
# which keeps the comparisons in bash and jq exact.
set -euo pipefail

die() { echo "release-tag: $*" >&2; exit 1; }
# Text from a file, safe to print: no control characters (a workflow reads "::command::" at the
# start of a line), and not longer than a line of a log should be.
shown() { printf '%s' "${1:0:40}" | tr -c '[:alnum:]._ -' '?'; }

[[ $# -le 1 ]] || die 'usage: release-tag.sh [--version]'
case "${1:-}" in ''|--version) ;; *) die 'usage: release-tag.sh [--version]' ;; esac

[[ -f Cargo.toml ]] || die 'Cargo.toml is missing.'
# CRLF line ends are tolerated; "[workspace.package]  # comment" is the same header.
version=$(tr -d '\r' < Cargo.toml | awk '
  /^\[/ { header = $0; sub(/[ \t]*#.*$/, "", header); sub(/[ \t]+$/, "", header)
          in_section = (header == "[workspace.package]"); next }
  in_section && /^version[ \t]*=/ { gsub(/^[^"]*"|".*$/, ""); print; exit }')
number='(0|[1-9][0-9]{0,5})'
[[ $version =~ ^$number\.$number\.$number$ ]] \
  || die "Expected a stable workspace version in Cargo.toml, got '$(shown "$version")'."

[[ -f FORK_REVISION ]] || die 'FORK_REVISION is missing or is not a file. This fork names its releases v<version>.<revision>; without the file the tag would be one that upstream can publish.'
revision=$(<FORK_REVISION)
[[ $revision =~ ^[1-9][0-9]{0,5}$ ]] \
  || die "FORK_REVISION must hold one positive whole number of at most six digits, got '$(shown "$revision")'."

if [[ ${1:-} == --version ]]; then echo "$version"; else echo "v$version.$revision"; fi

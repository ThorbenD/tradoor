#!/usr/bin/env bash
# Prints the release tag of the checked-out commit: bash scripts/release-tag.sh [--version]
#
# The tag is v<workspace version> from Cargo.toml, plus ".<n>" when a FORK_REVISION file holds
# a positive whole number n. That fourth field is the fork's own counter on top of the upstream
# version (v0.14.1.1 follows upstream's v0.14.1), so a fork release never takes a name that
# upstream could publish. With --version it prints the workspace version alone.
# Reads Cargo.toml and FORK_REVISION in the current directory.
set -euo pipefail

die() { echo "release-tag: $*" >&2; exit 1; }

case "${1:-}" in ''|--version) ;; *) die 'usage: release-tag.sh [--version]' ;; esac

version=$(awk '/^\[/ { in_section = ($0 == "[workspace.package]"); next }
               in_section && /^version[ \t]*=/ { gsub(/^[^"]*"|".*$/, ""); print; exit }' Cargo.toml)
[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] \
  || die "Expected a stable workspace version in Cargo.toml, got '$version'."

if [[ ${1:-} == --version ]]; then echo "$version"; exit 0; fi

tag=v$version
if [[ -f FORK_REVISION ]]; then
  revision=$(<FORK_REVISION)
  [[ $revision =~ ^[1-9][0-9]*$ ]] || die "FORK_REVISION must hold one positive whole number, got '$revision'."
  tag=$tag.$revision
fi
echo "$tag"

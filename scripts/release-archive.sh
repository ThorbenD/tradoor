#!/usr/bin/env bash
# Prints the name of the Pi's release archive for a tag: bash scripts/release-archive.sh <tag>
#
# The name carries the archive generation from deploy/pi/tradoor-update (ARCHIVE_GEN). A release that
# needs a newer updater raises it, so an older updater on the Pi does not find the archive and leaves
# the release alone until the new updater is installed.
set -euo pipefail

tag=${1:?usage: release-archive.sh <tag>}
updater="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/deploy/pi/tradoor-update"
gen=$(sed -n 's/^ARCHIVE_GEN=\([1-9][0-9]*\)$/\1/p' "$updater")
[[ $gen =~ ^[1-9][0-9]*$ ]] || { echo "release-archive: no ARCHIVE_GEN in $updater" >&2; exit 1; }
echo "tradoor-$tag-linux-aarch64-gen$gen.tar.gz"

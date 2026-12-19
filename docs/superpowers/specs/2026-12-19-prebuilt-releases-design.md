# The Pi installs prebuilt releases instead of compiling them

## Why

The Pi (`pi-trading`, Debian 13, aarch64, 4 cores, 8 GB) runs tradoor natively under
systemd. Its updater, `tradoor-update`, already does the hard parts: nightly check with a
24 h cooldown, a database snapshot, an atomic switch of `/var/www/tradoor/current`, a health
check, automatic rollback, `hold`, `rollback --with-db`, Telegram messages. What it also does
is compile every release on the Pi: Rust, WASM and the web app, with a toolchain it reads out
of the release's `Dockerfile`. That is slow, loads the Pi, and breaks: the Dockerfile no longer
has a Go stage (PR #8), so the installed `ensure_toolchain` stops with "Toolchain-Version 'go'
nicht im Dockerfile gefunden" on every release from 0.14 on. The Pi also looks at the upstream
repo (`REPO=tradoor-terminal/tradoor`) and skips this fork's `v0.12.106` as "liegt nicht auf main".

The owner wants a FOSS setup with no Docker: the release is built once in CI, and the Pi
downloads, verifies and installs it, with everything it does today around that unchanged.

## Goals

- A published GitHub release of this fork carries a ready `aarch64` build of the three
  binaries and the web app, in the layout the Pi already uses (`releases/<tag>/{bin,web,RELEASE}`).
- `tradoor-update` installs that build: no compiler, no toolchain download, no git clone on the Pi.
- The Pi follows this fork's releases.
- The updater is in this repository, so changes to it are reviewed and installed on purpose.
- A release without a complete, verified build is never installed, and never half-installed.

## Non-goals

- No containers, no `.deb` packages, no Podman. (Later options, not needed here.)
- No change to snapshot, health check, settle check, rollback, hold or Telegram behaviour.
- No change to how releases are cut (`release/<major>.<minor>` branches, `release.yml` checks).
- No signing key. See Verification for why, and the later step.
- No x86 builds; the Docker/VPS path of the upstream project is not touched by this change.
- Migrations stay as they are. A rollback to an older binary on a newer schema remains a
  risk the DB snapshot covers (`rollback --with-db`), not something this change solves.

## Approaches

- **A. Build in CI, install on the Pi (chosen).** The Pi's work shrinks to download, check,
  copy. One build for everyone, the same bytes the CI tested.
- **B. Keep building on the Pi, fix the toolchain parsing.** The smallest change, but the
  slow build and the Dockerfile coupling stay; the next Dockerfile change breaks it again.
- **C. Packages (`.deb`) or containers.** More moving parts (package scripts, a registry)
  for what is a symlink switch today.

## Design

**The artifact.** Per release `v<version>`, three assets on the GitHub release:
- `tradoor-v<version>-linux-aarch64.tar.gz`: top-level directories `bin/` (`tradoor-server`,
  `tradoor-recorder`, `tradoor-backfill`) and `web/` (the built `web/dist`), and a file
  `RELEASE` with `tag=`, `sha=` (the tagged commit), `built=`, `rust=` lines, exactly the
  keys `tradoor-update` reads today.
- `SHA256SUMS` with the archive's sum.
- Nothing else; the archive is what `releases/<tag>/` holds.

**Building (`release.yml`).** A new job `package` on `ubuntu-24.04-arm`, after the checks pass
and before the release is published, builds with the same steps and pins as `test.yml` and
the Pi script: `cargo build --release --locked -p tradoor-server -p tradoor-recorder -p
tradoor-backfill`, `scripts/build-wasm.sh`, `deno task build` with `SITE_URL` from the
repository variable (empty if unset; the Pi's conf value is the live site address, so the
variable must carry it, see Calls). The `aarch64` builds of wasm-bindgen and binaryen get
their own pinned sums next to the x86 ones. The job uploads the three files as a workflow
artifact. The `release` job then creates the release with those files attached, so a release
never exists without its build. A manual run of `release.yml` can be started for an existing
tag to attach a build to a release that has none (v0.14.1 is a draft today).

**Choosing a release (`tradoor-update`).** `list_releases` stays (stable, non-draft, newest
first, 24 h cooldown, skip list). Per candidate: the release must have both assets, else it
is waited for like a cooldown, not an error. "Newer than installed" is a comparison of
`vX.Y.Z` tags (`sort -V`); `deploy <tag> --force` still allows a downgrade. The git clone,
`sync_source`, the "on main" check and `ensure_toolchain` are removed.

**Fetching (`tradoor-update`, replaces `_build`).** Download both assets with `curl` as the
unprivileged build user into `$OUT/<tag>`, check `sha256sum -c`, extract, then verify:
`RELEASE` has `tag=<tag>` and `sha=` equal to the commit the GitHub API gives for the tag
(`repos/$REPO/commits/<tag>` → `.sha`); the three binaries are executable files for aarch64
and `ldd` reports nothing "not found"; `web/index.html` exists. Only then it is copied
root-owned and read-only to `releases/<tag>` as today. Failure counts like a failed build
today: Telegram message, fail counter, skip list after two failures.

**Which repo.** `/etc/tradoor-update.conf` gets `REPO=ThorbenD/tradoor`; the script already
lets the conf override it. Upstream's releases are then not followed; the fork carries them in
through its merges.

**The updater in the repo.** `deploy/pi/` gets `tradoor-update` (starting from the installed
`/usr/local/sbin/tradoor-update`, not the older `~/ops` copy), `tradoor-update.conf` (without
the Telegram token), the `.service` and `.timer`, and `install.sh`. The README's operations
section says how the Pi updates and how to roll back (`sudo tradoor-update rollback`, `hold`).

**Rollout.** 1) CI and the repo files merge; nothing on the Pi changes. 2) A build is attached
to a release. 3) With the owner's go-ahead, install the new updater on the Pi, set `REPO`,
and run it with `MODE=stage`: it fetches, verifies and messages, installs nothing. 4) Check
`tradoor-update check` and one `build` by hand. 5) Switch to `MODE=auto`. The first install
jumps from v0.12.105 to a 0.14.x release, so the migrations V65 to V67 run; the updater
takes its snapshot first as always.

## Verification of what is downloaded

The release assets come over HTTPS from the repository the Pi is configured for, and the
`RELEASE` file is tied to the tag's commit through the API. That matches what the Pi trusts
today (GitHub's tags and releases) but is not independent of GitHub. A signature would only
add protection if the signing key lives offline; a key in an Actions secret falls with the
repository. So: no signing now. If wanted later, `minisign` with an offline key signs
`SHA256SUMS` and the Pi verifies it (not installed on the Pi today).

## Constraints and calls

- `ubuntu-24.04-arm` (glibc 2.39) builds run on the Pi (glibc 2.41); the current binary
  already needs 2.38. The repository is public, so the arm64 runner is free.
- `SITE_URL` is baked into the web build (canonical URL, sitemap). The Pi's value is
  `https://trading.dreier.world`; I set it as the repository variable `SITE_URL` (my call,
  to be created by the owner). Unset means a build without it.
- Dropping the git-ancestry checks relies on releases only ever being cut from commits on
  `main` by `release.yml`. That is my call.
- A `package` step after the tests builds the release on the same commit the checks ran on.
- `rollback` and `hold` need no change: they act on `releases/` and the symlink.

## Later, in theory only: Podman with Quadlet

The owner likes this option and wants it kept as a thought, not built. It would replace the
release directory by one container image per release, run as systemd units (Quadlet), updated
by `podman auto-update`, which also rolls back when a start fails. Before it is more than a
thought, the infrastructure needs a look:

- Which registry holds the images: GHCR (not FOSS, but only hosting), Codeberg/Forgejo, or one on the Pi.
- An arm64 image build in CI, and what it adds over the archive of this design.
- Rootless Podman on Debian 13 (Podman 5 has Quadlet): users, ports (8080), the systemd user session.
- Postgres: stays native, or moves into a container; where `/var/www/tradoor/data` and the `.env` live.
- What replaces the DB snapshot, the settle check and `hold` of `tradoor-update`, or whether both run side by side.
- Memory and start-up cost on a Pi 4 next to Postgres and the recorder.

Nothing in this design blocks it: the archive's `RELEASE` file and the release layout are
independent of how the files reach the Pi.

## Left to the builder

Exact job wording and caching, the aarch64 pins, how the assets are attached in the single
`gh release create` call (and that a failed upload leaves a draft, not a published release),
and tests for the Pi script's new functions with a stub `curl`. No change on the Pi without
the owner's explicit go-ahead.

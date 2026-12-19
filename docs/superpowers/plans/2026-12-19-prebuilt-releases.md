# Prebuilt Releases for the Pi Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** CI builds an `aarch64` release archive; the Pi's `tradoor-update` downloads, verifies and installs it instead of compiling.

**Architecture:** `scripts/package-release.sh` assembles the archive and `SHA256SUMS`; `release.yml` builds it on an arm64 runner and attaches it to the release in the same step that publishes it. The Pi's updater (moved into `deploy/pi/`) loses its git and toolchain code and gains a verified download; snapshot, switch, health check, rollback and hold stay as they are.

**Tech Stack:** bash, GitHub Actions (`ubuntu-24.04-arm`), `gh`, `curl`, `jq`, `sha256sum`, systemd.

**Spec:** `docs/superpowers/specs/2026-12-19-prebuilt-releases-design.md`

## Global Constraints

- Asset names: `tradoor-<tag>-linux-aarch64.tar.gz` (tag like `v0.14.2`) and `SHA256SUMS`. Archive top level: `bin/` (`tradoor-server`, `tradoor-recorder`, `tradoor-backfill`), `web/`, `RELEASE` with the lines `tag=`, `sha=`, `built=`, `rust=`.
- Tags match `^v[0-9]+\.[0-9]+\.[0-9]+$`. The Pi follows `REPO=ThorbenD/tradoor`, 24 h cooldown unchanged.
- The updater's messages stay German. Snapshot, health, settle, rollback, hold and Telegram behaviour do not change.
- No Docker, no Podman, no signing key, no `.deb`. Tools: bash, curl, jq, tar, sha256sum only.
- **Nothing on the Pi is changed without the owner's explicit go-ahead.** Reading over `ssh pi-trading` is fine.
- No Claude or Claude Code mention in commits, files or the PR. Every `run` block and script passes `bash -n`; there is no shellcheck.

## Review Focus

- A release whose upload failed (no assets): the Pi waits, never installs (Task 4 `decide` test).
- Archive whose sum does not match, or whose `RELEASE` sha differs from the tag's commit: rejected, counted as a failed build (Task 4 tests).
- Archive with `..` or absolute paths: rejected before anything is extracted (Task 4 test).
- An x86 or truncated binary: rejected by the ELF check (Task 4 test).
- A candidate not newer than the installed tag, or an installed name like `main-<sha>`: no downgrade, any release is newer than a non-tag (Task 4 `ver_gt` tests).

---

### Task 1: `scripts/package-release.sh`

**Files:**
- Create: `scripts/package-release.sh`
- Test: `scripts/package-release.test.sh`

**Interfaces:**
- Produces: `bash scripts/package-release.sh <tag> <sha> <out-dir>`. Reads the binaries from `${BIN_DIR:-target/release}` and the web app from `${WEB_DIR:-web/dist}`. Writes `<out-dir>/tradoor-<tag>-linux-aarch64.tar.gz` and `<out-dir>/SHA256SUMS` (one line, the archive's base name). `rust=` is `rustc --version`. Exit non-zero with a message on a bad tag, a bad sha (not 40 hex), a missing binary or a missing `web/index.html`.

- [ ] **Step 1: Write the test** (`mktemp` dir with fake `BIN_DIR` and `WEB_DIR`, a stub `rustc` on `PATH`). Cases: archive lists exactly `RELEASE`, `bin/…` (three files), `web/index.html`; `RELEASE` contains `tag=v0.14.2` and the given `sha=`; `sha256sum -c SHA256SUMS` passes in the out dir; each of bad tag, short sha, missing `tradoor-recorder`, missing `index.html` exits non-zero and leaves no archive.
- [ ] **Step 2: Run** `bash scripts/package-release.test.sh`; expected: fails, script missing.
- [ ] **Step 3: Implement** the script. Build into a temp dir, then `tar --sort=name --owner=0 --group=0 --numeric-owner -czf`, so the archive is reproducible for the same inputs.
- [ ] **Step 4: Run** the test; expected: every case prints `ok`.
- [ ] **Step 5: Commit** `ci: a script that packs a release for the Pi`.

### Task 2: build and attach in `release.yml`

**Files:**
- Modify: `.github/workflows/release.yml`, `scripts/github-release.sh`
- Test: `scripts/github-release.test.sh`

**Interfaces:**
- Consumes: `package-release.sh`.
- Produces: job `package` (`runs-on: ubuntu-24.04-arm`, `needs: test`, same `if` as the test's); the `release` job `needs: [prepare, test, package]`, downloads the artifact `release-assets` into `release-assets/` and passes `RELEASE_ASSETS_DIR=release-assets` to `github-release.sh`. In `publish` and `draft` mode the script attaches `$RELEASE_ASSETS_DIR/*`: a new release through `gh release create … <files>`; an existing draft through `gh release upload "$tag" <files> --clobber` before the edit. With the variable unset the script behaves as today.

- [ ] **Step 1: Write the test** with a stub `gh` (canned JSON for `api`, logging for `release create|edit|upload`) for the cases: publish of a new release passes the asset files to `create`; publish of an existing draft calls `upload --clobber` before `edit --draft=false`; draft mode uploads too; without `RELEASE_ASSETS_DIR` no file is passed; an empty or missing directory with the variable set exits non-zero.
- [ ] **Step 2: Run** it; expected: the attach cases fail.
- [ ] **Step 3: Implement** the attach in `github-release.sh`. Read the script first: it creates the tag ref before the release in `publish`, keep that order.
- [ ] **Step 4: Add the `package` job**: checkout at the commit the checks ran on, Rust, `wasm32` target, wasm-bindgen, binaryen and Deno with the same versions as `test.yml`. For wasm-bindgen and binaryen use the `aarch64` release tarballs and pin their sha256 next to the x86 sums (download each once and run `sha256sum`). Then `cargo build --release --locked -p tradoor-server -p tradoor-recorder -p tradoor-backfill`, `scripts/build-wasm.sh`, `deno task build` in `web/` with `SITE_URL: ${{ vars.SITE_URL }}`, then `package-release.sh "v$VERSION" "$GITHUB_SHA" release-assets` (version from `Cargo.toml` as the existing script reads it), then `actions/upload-artifact` of `release-assets/`. Pin actions to commits like the other workflows.
- [ ] **Step 5: Verify**: the test passes, YAML loads with `ruby -ryaml`, `bash -n` on every run block.
- [ ] **Step 6: Commit** `ci: build the aarch64 release and attach it`.

### Task 3: the updater into the repo

**Files:**
- Create: `deploy/pi/tradoor-update`, `deploy/pi/tradoor-update.conf`, `deploy/pi/tradoor-update.service`, `deploy/pi/tradoor-update.timer`, `deploy/pi/install.sh`

**Interfaces:**
- Produces: the five files as a baseline, changed only as listed.

- [ ] **Step 1:** Copy the installed `/usr/local/sbin/tradoor-update` over `ssh pi-trading cat …` (read-only). The `.conf`, `.service`, `.timer` and `install.sh` come from `~/ops/` on the Pi. Remove the Telegram token from the conf: `TG_BOT_TOKEN=""`.
- [ ] **Step 2: Verify** `diff <(ssh pi-trading cat /usr/local/sbin/tradoor-update) deploy/pi/tradoor-update` is empty, the conf holds no token, `bash -n` on both scripts.
- [ ] **Step 3: Commit** `deploy: the Pi's updater, as installed`. A separate commit, so the later changes show as a diff.

### Task 4: the updater installs prebuilt releases

**Files:**
- Modify: `deploy/pi/tradoor-update`
- Test: `deploy/pi/tradoor-update.test.sh`

**Interfaces:**
- Produces (all in `tradoor-update`): `CONF=${CONF:-/etc/tradoor-update.conf}`; the program part moved into `main "$@"`, called only when the file is run, not when sourced. `ver_gt A B` returns 0 if tag A is a newer `vX.Y.Z` than B; a B that is not a tag counts as older. `list_releases` prints `tag epoch complete`, `complete` being 1 when both assets exist. `tag_sha TAG` prints the 40-hex commit from `repos/$REPO/commits/TAG` or fails. `check_artifact DIR TAG SHA` returns non-zero with a message unless `DIR/RELEASE` has the tag and sha, the three binaries are aarch64 ELF files, `ldd` shows no `not found`, and `web/index.html` exists. `cmd__fetch TAG SHA` (runs as `$BUILD_USER` in the sandbox of `build_release`): download both assets into `$OUT/TAG`, `sha256sum -c`, list the archive and refuse names that start with `/` or contain `..`, extract with `--no-same-owner`, run `check_artifact`.
- Removed: `sync_source`, `bgit`, `ensure_toolchain`, `cmd__build`, `fetch_verified`, `sha_from`, `SRC`, `TOOLS`, `BUILD_JOBS`, `TARGET_MAX_GB`, and the git use in `decide`, `deploy_release` and the `check`/`build` commands.

- [ ] **Step 1: Write the test** sourcing the script with a stub `curl`/`ldd` on `PATH` and temp `STATE`, `RELEASES`, `OUT`. Cases: `ver_gt` (`v0.14.2` vs `v0.14.1` yes, equal no, `v0.9.0` vs `v0.12.0` no, `main-abc` as B yes); `list_releases` from a JSON fixture marks a release without the archive as `0`; `decide` skips a release with no assets, skips one inside the cooldown, skips one on the skip list, returns 1 when the newest equals the installed tag, returns 1 for an older tag, sets `CAND` for a newer complete one; `cmd__fetch` rejects a wrong sum, a `RELEASE` with another sha, a member `../x`, a member `/etc/x`; `check_artifact` rejects an x86 ELF header, a text file as binary, a missing `index.html`, and passes a fake aarch64 ELF (header bytes with `e_machine` 0xB7).
- [ ] **Step 2: Run** it; expected: fails (functions missing).
- [ ] **Step 3: Implement** the functions above and rewire `decide`, `build_release` (keeps the sandbox, fail counter, skip list, Telegram text; now calls `cmd__fetch` instead of `_build`), `deploy_release` (downgrade guard uses `ver_gt "$tag" "$cur"` unless `--force`), and the commands: `check` and `run` no longer call `sync_source`; `build <tag>` takes `tag_sha`. The header comment and `help` text describe the new flow.
- [ ] **Step 4: Run** the test and `bash -n deploy/pi/tradoor-update`; expected: all `ok`.
- [ ] **Step 5: Commit** `deploy: install prebuilt releases instead of compiling them`.

### Task 5: installation files and README

**Files:**
- Modify: `deploy/pi/install.sh`, `deploy/pi/tradoor-update.conf`, `README.md`

- [ ] **Step 1:** `install.sh`: install only `curl ca-certificates jq binutils`, drop the rustup block and the compiler packages, keep the build user and the unit installation. `tradoor-update.conf`: add `REPO=ThorbenD/tradoor` and `MODE=stage`, remove `BUILD_JOBS`; comments say what each value does.
- [ ] **Step 2:** README: in the section that mentions `deploy/systemd`, describe how the Pi updates (release with a build, 24 h cooldown, snapshot, health check, automatic rollback) and the commands `sudo tradoor-update status | rollback [--with-db] | hold | unhold | deploy <tag>`, and the repository variable `SITE_URL`.
- [ ] **Step 3: Verify** `bash -n deploy/pi/install.sh`, all three test scripts pass.
- [ ] **Step 4: Commit** `docs: how the Pi updates and rolls back`.

### Task 6: rollout (with the owner, step by step)

**Files:** none; this is a checklist the owner approves one step at a time.

- [ ] **Step 1:** Push the branch, open the PR, owner merges it. Nothing on the Pi changes.
- [ ] **Step 2:** Owner creates the repository variable `SITE_URL=https://trading.dreier.world`. Run `release.yml` for `release/0.14` in `draft` mode; the draft `v0.14.1` gets its archive. Check the assets on the release page.
- [ ] **Step 3:** With go-ahead: on the Pi, keep a copy of `/usr/local/sbin/tradoor-update`, install the new script, set `REPO=ThorbenD/tradoor` and `MODE=stage` in `/etc/tradoor-update.conf`. Run `sudo tradoor-update status` and `check`; expected: no error, the draft is not listed until published.
- [ ] **Step 4:** With go-ahead: publish `v0.14.1`; after the cooldown or by hand run `sudo tradoor-update build v0.14.1`; expected: it fetches and verifies, `releases/v0.14.1` exists, nothing is installed.
- [ ] **Step 5:** With go-ahead: `sudo tradoor-update deploy v0.14.1` (first install, the snapshot is taken); watch the health check. Afterwards set `MODE=auto`.

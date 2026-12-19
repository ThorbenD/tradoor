# One deploy path and a holding rollback: Implementation Plan

> **Status:** not in use. The hold and the deploy workflows described here were removed again: production is a Raspberry Pi that updates itself with `tradoor-update` (see `docs/superpowers/specs/2026-12-19-prebuilt-releases-design.md`).

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every server switch goes through one reusable workflow, and a rollback holds the server until a Resume workflow lifts it.

**Architecture:** The hold is the lightweight tag `production-hold`, read and written by one small script. `deploy.yml` (reusable) checks the hold, the image and the public health around the existing `tradoor-deploy` SSH call. `ci.yml`, `rollback.yml` and the new `resume.yml` call it.

**Tech Stack:** GitHub Actions, bash, `gh`, Docker CLI on the runner.

**Spec:** `docs/superpowers/specs/2026-12-19-rollback-hold-design.md`

## Global Constraints

- Hold tag name: `production-hold`, lightweight, pointing at the held commit.
- Actions are pinned to commits as in `ci.yml`; checkout is `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7`.
- Every `run` block passes `bash -n`; `deploy/tradoor-deploy` and its SSH key are unchanged.
- A hold lookup answering anything but 200 or 404 fails; it is never read as "no hold".
- No Claude or Claude Code mention in commits, files or the PR.

## Review Focus

- The tag exists but a later lookup gets a 5xx: the deploy fails, it does not proceed (Task 1 test).
- The rollback fails after the tag was moved: the hold returns to its previous state, absent or the old commit (Task 3 `restore` job).
- Resume with no image for the head of `main`: `deploy.yml` fails on the image check, the hold is already lifted (Task 2 step).
- A second rollback while a hold exists moves the tag instead of failing on create (Task 1 test).
- `SITE_URL` unset: the health step is skipped with a notice, not failed (Task 2).

---

### Task 1: `scripts/production-hold.sh`

**Files:**
- Create: `scripts/production-hold.sh`
- Test: `scripts/production-hold.test.sh`

**Interfaces:**
- Produces: `production-hold.sh get` prints the held sha or nothing, exit 1 on any error but 404; `set <sha>` creates or force-moves the tag; `clear` deletes it, a missing tag is fine. Needs `GITHUB_REPOSITORY` and `gh` with `GH_TOKEN`.

- [ ] **Step 1: Write the test** with a stub `gh` on `PATH` that logs its arguments and answers from env `STUB_GET` (`sha:<40 hex>`, `404`, `500`). Tests: `get` with a tag prints the sha; `get` with 404 prints nothing and exits 0; `get` with 500 exits non-zero; `set` with no tag calls `POST .../git/refs` with `ref=refs/tags/production-hold`; `set` with a tag calls `PATCH .../git/refs/tags/production-hold` with `force=true`; `clear` with a tag calls `DELETE`; `clear` with 404 makes no `DELETE`.
- [ ] **Step 2: Run** `bash scripts/production-hold.test.sh`; expected: fails, script missing.
- [ ] **Step 3: Implement** the script as above. A 404 is recognised by `HTTP 404` in `gh`'s error text.
- [ ] **Step 4: Run** the test; expected: all cases print `ok`, exit 0.
- [ ] **Step 5: Commit** `ci: a script that reads and moves the production hold`.

### Task 2: `deploy.yml` and the `ci.yml` deploy job

**Files:**
- Create: `.github/workflows/deploy.yml`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: `production-hold.sh get`.
- Produces: reusable workflow `./.github/workflows/deploy.yml` with inputs `sha: string` (required) and `respect_hold: boolean` (default `false`); callers pass `secrets: inherit` and need `contents: read`, `packages: read`.

- [ ] **Step 1: Create `deploy.yml`**: one job `switch`, `environment: production`, `permissions: contents: read, packages: read`. Steps in order: checkout; hold check (only if `respect_hold`; held → `::warning::` naming the sha, output `held=true`); every later step `if: steps.hold.outputs.held != 'true'`; image check (`docker login ghcr.io` with the job token, `docker manifest inspect ghcr.io/${GITHUB_REPOSITORY,,}:$SHA`, fail with "No image … Only commits pushed to main have one."); SSH key and known hosts; the `tradoor-deploy $SHA $GHCR_USER $SITE_URL` call copied from `ci.yml`; health (`if: vars.SITE_URL != ''`, up to 30 tries 2 s apart, `curl -fsS $SITE_URL/api/health | jq -e '.ok == true and .db == true'`); a notice when `SITE_URL` is unset.
- [ ] **Step 2: Edit `ci.yml`**: rename the current job `deploy` to `image` (name "Build image", no `environment`, keep checkout, buildx, login, build and push), drop its two SSH steps, and add job `deploy` (`needs: image`, same `if`, `permissions: contents: read, packages: read`, `uses: ./.github/workflows/deploy.yml`, `with: sha: ${{ github.sha }}, respect_hold: true`, `secrets: inherit`).
- [ ] **Step 3: Verify**: `ruby -ryaml` loads both files; every `run` block extracted from `deploy.yml` passes `bash -n`.
- [ ] **Step 4: Commit** `ci: one reusable workflow switches the server`.

### Task 3: `rollback.yml` and `resume.yml`

**Files:**
- Modify: `.github/workflows/rollback.yml`
- Create: `.github/workflows/resume.yml`

**Interfaces:**
- Consumes: `deploy.yml`, `production-hold.sh`.

- [ ] **Step 1: Rewrite `rollback.yml`** into three jobs. `prepare` (`contents: write`): validate the version and the published release and resolve the sha as today; read `previous=$(production-hold.sh get)`; `production-hold.sh set $sha`; outputs `sha`, `previous`. `deploy` (`needs: prepare`): calls `deploy.yml` with `sha`, `respect_hold: false`, `secrets: inherit`. `restore` (`needs: [prepare, deploy]`, `if: always() && needs.prepare.result == 'success' && needs.deploy.result != 'success'`, `contents: write`): `previous` empty → `production-hold.sh clear`, else `production-hold.sh set $previous`. The image check step moves to `deploy.yml`; concurrency group `rollback-production` stays.
- [ ] **Step 2: Create `resume.yml`**: input `deploy` (boolean, default `true`). Job `lift` (`contents: write`): `production-hold.sh clear`; outputs `sha` = head of `main` (`gh api repos/$GITHUB_REPOSITORY/commits/main --jq .sha`). Job `deploy` (`needs: lift`, `if: inputs.deploy`): `deploy.yml` with that `sha`, `respect_hold: false`.
- [ ] **Step 3: Verify**: YAML loads, `bash -n` on every `run` block.
- [ ] **Step 4: Commit** `ci: a rollback holds until Resume lifts it`.

### Task 4: README

**Files:**
- Modify: `README.md`

- [ ] **Step 1:** In the CI and deploy section replace the rollback paragraph: a rollback holds, pushes to `main` still build the image but leave the server alone, **Actions → Resume** lifts it and can deploy `main`; keep the manual `TRADOOR_IMAGE` way. Add a short pipeline overview (test and image and deploy on `main`, releases on `release/<major>.<minor>`, rollback and resume by hand).
- [ ] **Step 2: Verify** with `git diff --stat`; run `bash scripts/production-hold.test.sh` once more.
- [ ] **Step 3: Commit** `docs: describe the pipeline and the hold`.

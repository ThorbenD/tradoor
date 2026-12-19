# One deploy path, and a rollback that holds until it is lifted

> **Status:** not in use. The hold and the deploy workflows described here were removed again: production is a Raspberry Pi that updates itself with `tradoor-update` (see `docs/superpowers/specs/2026-12-19-prebuilt-releases-design.md`).

## Why

The server follows `main`: every push builds an image and deploys it. The rollback
workflow (PR #10) puts the server back on a published release, but the next push to
`main` deploys over it. A rollback that is meant to stay must hold until the owner lifts
it. Today `ci.yml` and `rollback.yml` also repeat the same SSH block, so a hold would have
to be checked in two places, and a failed rollback would leave the hold state unclear.

## Goals

- After a rollback, deploys from `main` leave the server alone until someone lifts the hold.
- Every way of switching the server (push to `main`, rollback, resume) goes through one
  reusable workflow, so the hold check, the SSH call and the health check exist once.
- A rollback that fails leaves the hold as it was before.
- After a switch, the public site is asked for `/api/health`.
- The hold is visible in the repository and needs nothing on the server.

## Non-goals

- No change to `deploy/tradoor-deploy` or the SSH key's permissions. A deploy started by
  hand on the server is not blocked, and the script does not revert a failed deploy by
  itself. Both are the later step below.
- The public check cannot tell which commit runs: `/api/health` answers `{ok, db}` only.
- No shared concurrency group between deploy and rollback (see Constraints).
- No change to how releases are published (`release.yml`) or to image building.

## Approaches

Where the "held" state lives:

- **A. Repository variable.** `GITHUB_TOKEN` cannot write variables; it needs an extra PAT or
  GitHub App secret to maintain.
- **B. Lock file on the server.** Most robust, also blocks manual deploys and closes the
  race with a `flock`, but needs the root-owned `tradoor-deploy` reinstalled by hand and the
  restricted key widened. This is the long-term home of the lock; see Later.
- **C. Marker tag `production-hold`.** Only `GITHUB_TOKEN` with `contents: write`, visible
  in the tag list, nothing on the server. Chosen by the owner for now.

How the switch is shared: a reusable workflow `deploy.yml` (chosen) against copying the
check into each workflow. The copy is smaller today and wrong the first time one copy changes.

## Design

**The hold** is a lightweight tag `production-hold` pointing at the commit the server was
rolled back to. The release tag `v<version>` at the same commit says which version it is.

**`deploy.yml`** (new, `workflow_call`, environment `production`): inputs `sha` and
`respect_hold` (boolean). Secrets are passed by the caller. Steps:
1. If `respect_hold`: `gh api repos/$GITHUB_REPOSITORY/git/ref/tags/production-hold`. Tag
   found: print a warning naming the held commit, skip all later steps, succeed. Not found
   (404): go on. Any other answer (5xx, rate limit): fail, so a hold is never ignored by
   accident.
2. Write the SSH key and known hosts, call `tradoor-deploy <sha> <user> <site>` with the
   job's token on stdin, exactly as `ci.yml` does today.
3. If the repository variable `SITE_URL` is set, ask `$SITE_URL/api/health` up to a minute
   for `{"ok":true,"db":true}`; fail if it does not answer. Unset: skip, with a notice.

**`ci.yml`** (change): the deploy job keeps the test and the image build and push, then
calls `deploy.yml` with `sha: ${{ github.sha }}` and `respect_hold: true`. The SSH step moves out.

**`rollback.yml`** (change): after it has resolved the tag and found the image, it
- remembers the hold's previous state (absent, or the commit it pointed at),
- creates the tag or moves it to the release commit (force-update of the ref),
- calls `deploy.yml` with `respect_hold: false`,
- if that fails, puts the hold back to the remembered state (deletes it, or moves it back).
The hold is set before the switch so a deploy cannot slip in between. Needs `contents: write`.
The run summary says the server is held and how to lift it.

**`resume.yml`** (new, manual, environment `production`): deletes the tag (a missing tag is
fine). Input `deploy` (boolean, default true): if set, it calls `deploy.yml` with the head of
`main` and `respect_hold: false`, after the image for that commit exists; if not, it says so
and stops. Permissions: `contents: write`, `packages: read`.

**README** (change): the rollback paragraph says a rollback holds, names the Resume
workflow, and has a short "Pipeline" overview: test, image and deploy on `main`, releases on
`release/<major>.<minor>`, rollback and resume by hand.

## Constraints and calls

- Reusable workflows cannot read the caller's environment secrets implicitly; `deploy.yml`
  declares its secrets and the callers pass `secrets: inherit` (my call; the environment
  `production` is set on the called job).
- Race: a deploy that checked the tag just before the rollback created it can still switch
  the server once. The window is seconds. A shared concurrency group would close it, but a
  queued run replaces a pending one in the same group, so a push to `main` could cancel a
  waiting rollback. Rejected; Resume or running the rollback again repairs it.
- Restoring the hold after a failed rollback is the owner's decision on resilience. The
  server itself may still be on a broken image then; only the later `tradoor-deploy` change
  makes that safe by itself.
- Resume deploys only a commit that has an image; it does not build one.

## Later (not in this change)

`tradoor-deploy` reverts to the previous healthy image when the health check fails, and
takes the lock (`flock` plus a hold file), so every path is covered and the race is gone.
Migrations that run at server start should be backward-compatible, or a rollback to an older
binary on a newer schema can fail. The tag then only displays the state.

## Left to the builder

Step wording, the text of warnings and summaries, and checking every YAML file and shell
block with `bash -n`. The real run on GitHub is the only full test.

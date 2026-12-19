# A rollback holds until it is lifted

## Why

The server follows `main`: every push builds an image and deploys it. The rollback
workflow (PR #10) puts the server back on a published release, but the next push to
`main` deploys over it. For a rollback that is meant to stay, that is wrong. The owner
wants the server to stay on the rolled-back release until they lift it themselves.

## Goals

- After a rollback, deploys from `main` leave the server alone until someone lifts the hold.
- The hold is visible in the repository and needs nothing on the server.
- Lifting is one manual action and can deploy the current `main` in the same step.

## Non-goals

- No change to `deploy/tradoor-deploy` or the SSH key's permissions. A deploy started by
  hand on the server is not blocked.
- No check of the server's health from outside after a rollback (a possible later step).
- No shared concurrency group between deploy and rollback (see Approaches).

## Approaches

Where the "held" state lives:

- **A. Repository variable.** `GITHUB_TOKEN` cannot write variables; it needs an extra PAT or
  GitHub App secret to maintain.
- **B. Lock file on the server.** Most robust, also blocks manual deploys, but needs the
  root-owned `tradoor-deploy` reinstalled by hand and the restricted key widened.
- **C. Marker tag `production-hold`.** Only `GITHUB_TOKEN` with `contents: write`, visible
  in the tag list, nothing on the server. Chosen by the owner.

## Design

**The hold** is a lightweight tag `production-hold` pointing at the commit the server was
rolled back to. The release tag `v<version>` at the same commit says which version it is.

**`rollback.yml`** (change): before it switches the server it creates the tag, or moves it
if one exists (force-update of the ref). It then switches the server as before. If the
switch fails the hold stays: the server is in an unknown state, and the owner decides
between running the rollback again and lifting. The job needs `contents: write`. The
summary of the run says the server is held and how to lift it.

**`ci.yml`** (change, deploy job): the image is still built and pushed. Before the SSH
step, a step asks `gh api repos/$GITHUB_REPOSITORY/git/ref/tags/production-hold`. If the tag
exists, it prints a warning with the held commit and the SSH step is skipped; the job
succeeds. Any other answer than "not found" (a 5xx, rate limit) fails the job, so a
hold is never ignored by accident.

**`resume.yml`** (new, manual, environment `production`): deletes the tag (a missing tag
is fine). Input `deploy` (boolean, default true): if set, it starts `ci.yml` on `main`
with `gh workflow run`, which deploys the current head. Permissions: `contents: write`,
`actions: write`.

**README** (change): the rollback paragraph says a rollback holds and names the Resume
workflow.

## Constraints and calls

- `workflow_dispatch` runs started with `GITHUB_TOKEN` are allowed to start workflows;
  push-style events are not, which is why Resume uses `gh workflow run`.
- Race: a deploy that checked the tag just before the rollback created it can still switch
  the server once. The window is seconds. A shared concurrency group would close it, but
  a queued run replaces a pending one in the same group, so a push to `main` could cancel a
  waiting rollback. Rejected; the owner can run Resume or the rollback again.
- Keeping the hold after a failed rollback is my call; the alternative is removing it so the
  next `main` deploy repairs the server.

## Left to the builder

Exact step wording and the text of warnings and summaries, and checking the YAML and
shell blocks with `bash -n`. The real run on GitHub is the only full test.

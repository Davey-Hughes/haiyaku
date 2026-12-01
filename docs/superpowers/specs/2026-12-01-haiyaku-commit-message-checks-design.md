# Commit-message checks

## Why

`main` was rewritten on 2026-12-01 so that every subject fits in 72 columns
with ` (#N)` kept and every body is wrapped. Nothing yet keeps the next
squash merge that way. redextape, taiyaku and subcheck carry a check that
does: a pull request whose title would make a subject over 72 columns fails
before the merge, and each squash commit on `main` is compared with the pull
request it came from. haiyaku takes the same check, with every fix the three
have merged since taiyaku's port (#333), so the four repositories run one
script.

## Goals

- A pull request whose squash subject, title and ` (#N)`, is over 72 columns
  fails a required check, re-run when the title is edited.
- A push to `main` checks the squash commit against its pull request: the
  subject is the title and ` (#N)`, and the body is the description as the
  forge's wrapper wraps it.
- The script's tests run in CI and in `scripts/check-all.sh`.
- Where the rules live is written down for whoever opens the next pull
  request.

## Non-goals

- No change to the script's behaviour beyond what the three repositories have
  merged. One known issue stays open there and here: a repository name or
  forge address set to an empty string is used as it is, not replaced by the
  default (the fallbacks use `??`).
- No rewrite of existing history, no tag, no release.
- No pre-commit hook (redextape's local mirror); `scripts/check-all.sh` is
  haiyaku's.

## Approaches

- **A, chosen by the owner (2026-12-01): subcheck's shape.** `pr-title.yml`,
  `merge-message.yml` and a new `scripts` job in `ci.yml` run on one exact
  image, `node:26.14.0-trixie`. One version to move, in three places that
  move together; no download, no checksum. The job runs beside `check` and
  waits for nothing.
- **B, taiyaku's shape.** The Rust job downloads Node 26.7.0 from nodejs.org
  and checks its sha256; the workflows run on the floating `node:26-trixie`;
  `.node-version` says `26`. Three Node versions to keep in step and a
  checksum to update with each.

## Design

Sources, at the last fetched `origin/main` of each: taiyaku `c1f9babf`,
subcheck `0ddb96d`, redextape `4eac011`.

1. `scripts/forge-commit-message.mjs`: taiyaku's, which has the rebuilt
   subject's width, the `FORGE_URL` override, exit 1 for a failed check and
   2 for one that could not run, and `?? ''` on the diff output. The default
   repository becomes `davey/haiyaku`; it reads `FORGEJO_REPOSITORY`.
2. `scripts/forge-commit-message.test.mjs`: taiyaku's, with the `GIT_*`
   isolation of #334, plus from subcheck the `run()` helper that drops an
   env key passed as `undefined` and the test that the script asks about
   `davey/haiyaku` when `FORGEJO_REPOSITORY` is unset. Subcheck's
   daveyutils-era test is subcheck's own and stays out.
3. `.forgejo/workflows/pr-title.yml` and `merge-message.yml`: taiyaku's
   triggers, concurrency, plain-git checkout with `secrets.FORGEJO_TOKEN`
   (ci.yml's top comment gives the reason), `BEFORE`/`AFTER` env vars and
   `timeout-minutes: 10`, with redextape #229's comments on why each is its
   own workflow and what the sha-keyed concurrency group does. Comments that
   describe taiyaku's jobs are rewritten for haiyaku's: ci.yml lists no
   `types:`, so it never runs on `edited`.
4. `ci.yml`: a `scripts` job on the same image, `node --version`, then
   `node --test scripts/forge-commit-message.test.mjs`. The header's comment
   on what `check-all.sh` mirrors names it.
5. `scripts/check-all.sh`: runs the same test before `cargo deny`, which
   stops the gate on a machine without it (O5), and
   prints a note and goes on when `node` is missing. The header comment is
   updated.
6. `docs/pull-requests.md` (new): the title rule (with ` (#N)` it fits in 72
   columns, so at most 65 characters up to #999), the description one line
   per paragraph and wrapped by the merge, what each check does and its
   status name, and merging with `forge-merge`. Not in `README.md`, which is
   the crate's page on crates.io. `docs/status.md` points at it.
7. After the pull request merges, by the owner's approval: add
   `pr-title / check (pull_request)` and `CI / scripts (pull_request)` to
   `main`'s required contexts, saving the rule before and after and
   comparing them.

## Checks

- `node --test scripts/forge-commit-message.test.mjs` passes locally, and
  `scripts/check-all.sh` is green.
- Each ported file differs from its source only where this design says so
  (diffed against the source repository's file).
- On the pull request, `pr-title` and `CI / scripts` run and pass; after the
  merge, `merge-message` runs on `main` and passes.

## Left to the builder

The wording of comments and of `docs/pull-requests.md`; whether the image tag
moves to a newer exact 26.x if one is out, provided all three places move
together.

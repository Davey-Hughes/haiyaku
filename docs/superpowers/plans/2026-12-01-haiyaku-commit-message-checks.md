# Commit-message checks Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port the squash commit-message checks (`pr-title`, `merge-message`, the script and its tests) into haiyaku with every fix redextape, taiyaku and subcheck have merged.

**Architecture:** One Node script, `scripts/forge-commit-message.mjs`, run by two Forgejo workflows on `node:26.14.0-trixie`; its tests run in a new `scripts` job in `ci.yml` and in `scripts/check-all.sh`. Every file starts from subcheck's (the most fixed copy) with paths and the repository name changed.

**Tech Stack:** Node 26 (`node --test`, no packages), Forgejo Actions, bash.

**Spec:** `docs/superpowers/specs/2026-12-01-haiyaku-commit-message-checks-design.md`

## Global Constraints

- Image `node:26.14.0-trixie`, exact, the same in `pr-title.yml`, `merge-message.yml` and `ci.yml`'s `scripts` job.
- Default repository `davey/haiyaku`, read from `FORGEJO_REPOSITORY`.
- Paths are `scripts/`, never `dev/`.
- No behaviour change to the script beyond the sources: the `??` empty-string fallback stays as it is.
- Comments say why (CLAUDE.md "Comments"); no history, no PR stories.
- Workflows check out with plain git and `secrets.FORGEJO_TOKEN`, no actions (`ci.yml`'s top comment).

## Sources

Read with `git -C ~/projects/<repo> show <sha>:<path>`; copies are also in `/tmp/opencode/fcm/` (`s_` subcheck, `t_` taiyaku, `r_` redextape), which a reboot wipes.

- subcheck `0ddb96d`: `dev/forge-commit-message.mjs`, `dev/forge-commit-message.test.mjs`, `.forgejo/workflows/pr-title.yml`, `.forgejo/workflows/merge-message.yml`, `ci.yml` lines 273–302 (`scripts` job), `dev/check-all.sh` lines 80–87.
- taiyaku `c1f9babf`: the same script and test; differs from subcheck only in paths, the repository name and the two subcheck test additions below.

## Review Focus

1. `scripts/check-all.sh` on the desktop stops at `cargo deny` (O5, not installed): a node step after it never runs locally. It goes before `cargo deny`.
2. Run from a git hook (`GIT_DIR` set), the tests must not touch the real repository: the test file's `git()` helper drops inherited `GIT_*` (taiyaku #334, subcheck #63). Checked by running the tests with `GIT_DIR` pointing at a scratch repo.
3. A comment copied from subcheck that names subcheck's jobs, daveyutils, `dev/` or its exact Rust image would be false here; haiyaku's Rust image is the floating `rust:1-trixie`.
4. `node` missing locally: the gate prints a note and carries on; it does not fail.
5. The fallback test must assert `/api/v1/repos/davey/haiyaku/pulls/7`, matching the script's default.

---

### Task 1: The script, its tests, the `scripts` CI job and the local gate

**Files:**
- Create: `scripts/forge-commit-message.test.mjs` (from subcheck's `dev/forge-commit-message.test.mjs`)
- Create: `scripts/forge-commit-message.mjs` (from subcheck's `dev/forge-commit-message.mjs`)
- Modify: `.forgejo/workflows/ci.yml` (header's `check-all.sh` paragraph; new `scripts` job after `check`)
- Modify: `scripts/check-all.sh` (header comment; node step before `cargo deny`)

**Interfaces:**
- Produces: `node scripts/forge-commit-message.mjs title` (env `PR_TITLE`, `PR_NUMBER`) and `node scripts/forge-commit-message.mjs commits <before> <after>`; exit 0 pass, 1 failed check, 2 could not run. Task 2's workflows call these.

- [ ] **Step 1: Write the test file.** Subcheck's, with `dev/` → `scripts/`, `davey/subcheck` → `davey/haiyaku` (the `REPO` constant and the fallback test's name and asserted path), and the test `fails a daveyutils-era subject as having no (#N), without asking the forge` deleted. Keep the `GIT_*`-dropping `git()` helper and the `merged` env filter in `run()`.
- [ ] **Step 2: Run it and see it fail.** `node --test scripts/forge-commit-message.test.mjs` → fails, the script does not exist.
- [ ] **Step 3: Add the script.** Subcheck's, with `dev/` → `scripts/` in the usage comment and the default `REPO` `'davey/haiyaku'`.
- [ ] **Step 4: Run the tests.** Same command → all pass (subcheck's count minus one). Then prove Review Focus 2: `d=$(mktemp -d) && git init -q "$d" && GIT_DIR="$d/.git" node --test scripts/forge-commit-message.test.mjs` passes and `git -C "$d" log` still has no commits and `git -C "$d" config core.bare` is unset or `false`.
- [ ] **Step 5: Prove the port is exact.** `diff <(sed 's#dev/#scripts/#g; s#davey/subcheck#davey/haiyaku#g' /tmp/opencode/fcm/s_forge-commit-message.mjs) scripts/forge-commit-message.mjs` → no output; the same for the test file shows only the deleted daveyutils test.
- [ ] **Step 6: Add the `scripts` job to `ci.yml`.** Subcheck's job (Sources) with `dev/` → `scripts/`. Its comment: the script's tests run nowhere else in CI; a job of its own because `check`'s image has no node; node and git only, no network; waits for no job; `scripts/check-all.sh` runs the same step. The image comment says the tag is exact so the runner cannot keep a stale copy of a floating tag, and that it moves together with `pr-title.yml`'s and `merge-message.yml`'s. Update the header's last paragraph so it also names this job's step as mirrored in `check-all.sh`.
- [ ] **Step 7: Add the step to `scripts/check-all.sh`.** Subcheck's `if command -v node … else echo note … fi` block (Sources), calling `node --test scripts/forge-commit-message.test.mjs` directly (haiyaku's gate has no `run` helper; `set -e` stops on failure), placed before `cargo deny`. Update the header: the commands are `ci.yml`'s two jobs then `advisories.yml`'s check, and node's step is skipped with a note when node is missing.
- [ ] **Step 8: Verify.** `bash -n scripts/check-all.sh`; `python3 -c 'import yaml,sys; yaml.safe_load(open(".forgejo/workflows/ci.yml"))'`; `PATH=/usr/bin:/bin bash -c 'command -v node'` shows whether a node-less run is testable here, and if so the note path prints and the script continues (run only the node block, e.g. by extracting it, not the whole cargo gate).
- [ ] **Step 9: Commit.** `git add scripts/forge-commit-message.mjs scripts/forge-commit-message.test.mjs .forgejo/workflows/ci.yml scripts/check-all.sh && git commit -m "Port the commit-message script, its tests and CI job"`

### Task 2: The workflows and the docs

**Files:**
- Create: `.forgejo/workflows/pr-title.yml`, `.forgejo/workflows/merge-message.yml` (from subcheck's)
- Create: `docs/pull-requests.md`
- Modify: `docs/status.md` (the "Updated" date and one pointer to `docs/pull-requests.md` where it describes how work lands)

**Interfaces:**
- Consumes: Task 1's two script commands.

- [ ] **Step 1: Add `pr-title.yml`.** Subcheck's, with `dev/` → `scripts/`, and the image comment rewritten as in Task 1 Step 6 (exact so it cannot go stale; moves with `merge-message.yml`'s and `ci.yml`'s `scripts` job's), not pointing at a Rust image reason `ci.yml` does not give.
- [ ] **Step 2: Add `merge-message.yml`.** Subcheck's, with `dev/` → `scripts/`, the sentence about `(daveyutils#N)` subjects deleted, and the image comment as in Step 1.
- [ ] **Step 3: Write `docs/pull-requests.md`.** Short, in the voice of `docs/releasing.md`: a title fits in 72 columns with ` (#N)`, so at most 65 characters up to #999, and the merge never shortens it; the description is one line per paragraph and the merge wraps it at 72 with the wrapper the forge serves (`/assets/js/wrap-commit.js`); a squash merge's message is the title and description, so a pull request makes one claim; `pr-title / check (pull_request)` checks the title on open, edit and push, `merge-message` checks each squash commit on `main` against its pull request after the merge and cannot block one; merge with `forge-merge --dry-run <N>` then `forge-merge --yes <N>`, never the plain button; the script is `scripts/forge-commit-message.mjs`, its tests `node --test scripts/forge-commit-message.test.mjs`.
- [ ] **Step 4: Point `docs/status.md` at it** and set "Updated 2026-12-01".
- [ ] **Step 5: Verify.** Both workflows parse (`yaml.safe_load`); `grep -rn 'dev/\|subcheck\|daveyutils\|taiyaku' .forgejo/workflows/pr-title.yml .forgejo/workflows/merge-message.yml scripts/forge-commit-message*.mjs` → nothing; `diff` each workflow against subcheck's after `sed 's#dev/#scripts/#g'` shows only the comment edits above; the three `image:` lines are identical (`grep -rn 'image: node' .forgejo/workflows`).
- [ ] **Step 6: Commit.** `git add .forgejo/workflows/pr-title.yml .forgejo/workflows/merge-message.yml docs/pull-requests.md docs/status.md && git commit -m "Check PR titles and squash messages; document the rules"`

## After the tasks (controller, with the owner)

1. Full gate `scripts/check-all.sh` into a log (stops at `cargo deny`, O5); whole-branch code review.
2. Squash the branch to one commit; PR titled `Check squash commit messages against their PRs` (≤ 65), body one line per paragraph. Needs the forge back up.
3. On the PR: `pr-title / check` and `CI / scripts` pass; also edit the title to one over 65 characters and back, to see `pr-title` fail then pass.
4. Merge on the owner's yes: `forge-merge --dry-run <N>`, then `forge-merge --yes <N>`. `merge-message` runs on `main` and passes.
5. On the owner's yes: save `GET /branch_protections/main`, add `pr-title / check (pull_request)` and `CI / scripts (pull_request)` to the required contexts, save it again and diff (only the contexts and timestamps change).
6. Remove the worktree and branch; fast-forward local `main` with `git branch -f main origin/main`; update `NOTES.md` and the handoff.

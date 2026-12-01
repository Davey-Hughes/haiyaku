# Pull requests

Every change reaches `main` through a pull request on Forgejo, which lands as
one squash commit: its message is the pull request's title and description.
Forgejo writes the description into the commit unwrapped, so the merge goes
through the wrapper the forge serves at `/assets/js/wrap-commit.js`. It
hard-wraps the body at 72 columns and leaves the subject, the title and
` (#N)`, as it is. So:

- **A title is at most 65 Unicode code points** (64 from #1000). The wrapper
  counts one column per code point. The subject must fit in 72 columns, and
  65 is what ` (#N)` leaves up to #999. Nothing wraps or shortens the
  subject, so a longer title can only be fixed by editing it before the merge.
- **A description is ordinary Markdown, one line per paragraph, never wrapped
  by hand.** Forgejo shows every newline in a description as a line break, so
  a hand-wrapped description reads badly on the pull request's page; the
  wrapper wraps it when the commit is written.
- **A pull request makes one claim.** The squash commit is the only record of
  it in `git log`, so write the description for someone reading that: what
  changes and why, and the decisions and limits worth keeping. Review notes
  and lists of the branch's commits belong in comments.

## Merging

Merge with `forge-merge`, never the plain merge button, which writes the
description unwrapped:

1. `forge-merge --dry-run <N>` shows the message it would write.
2. `forge-merge --yes <N>` merges with it.

## The checks

Both run `scripts/forge-commit-message.mjs`, on `node:26.14.0-trixie`; its
tests are `node --test scripts/forge-commit-message.test.mjs`, run by CI's
`scripts` job and by `scripts/check-all.sh`. `CI / scripts (pull_request)`
is required on `main`.

- `pr-title` (`.forgejo/workflows/pr-title.yml`) fails a pull request whose
  subject would be over 72 columns, once a draft's `WIP:` or `[WIP]` is taken
  off. It runs when a pull request is opened, edited, reopened or pushed to,
  and its status `pr-title / check (pull_request)` is required on `main`.
- `merge-message` (`.forgejo/workflows/merge-message.yml`) runs on each push
  to `main` and checks that every new commit is the message its pull
  request's title and description build. It cannot block a merge: a red run
  on `main` means a merge went around the wrapper, and the fix goes forward.

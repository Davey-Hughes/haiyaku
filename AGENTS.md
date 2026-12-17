# haiyaku

A Rust crate (a library and the `haiyaku` binary) that records a story's
cast chapter by chapter so a reader can see it without spoilers. Read
`docs/status.md` before starting work.

# Build, test and the gate

- `scripts/check-all.sh` is the local mirror of CI: run it before pushing,
  since nothing runs it for you. It ends with `cargo deny --locked check
  advisories`, so it stops there where cargo-deny is not installed (O5).
- CI is in `.forgejo/workflows/`; when a step of `ci.yml` changes, change
  `check-all.sh` with it.
- `.github/workflows/publish.yml` runs only on the GitHub mirror and
  publishes the crate to crates.io when a `v<version>` tag arrives;
  `docs/releasing.md` has the steps.
- The golden files in `crates/haiyaku/tests/golden/` are the model prompts,
  compared exactly: a prompt change updates them in the same commit.
- A test written for a defect should fail with that defect applied by hand;
  check it, then revert.

# Layout

- The workspace has one crate, `crates/haiyaku`. `spike/` is a throwaway
  crate outside it, with its own lockfile and none of the gates. Code moves
  from the spike into `crates/` only through a design doc and a plan.
- taiyaku, the manga and book reader, depends on the published crate with
  `default-features = false`, so without `extract` and `cli`. Code outside
  `extract` must not reach a module behind it; the clippy and test runs
  with `--no-default-features --features bundled` catch it.
- `rust-version` in `Cargo.toml` must not exceed taiyaku's, since taiyaku
  builds this crate; `rust-toolchain.toml` keeps taiyaku's pin.

# The corpus is copyrighted

- The test books are the owner's own editions, kept outside the repository.
  Never commit their text.
- Extraction output quotes the book: every event carries an evidence quote.
  Never commit a database, sidecar or run made from the corpus; keep spike
  runs in the gitignored `spike/out/`.
- Fixtures are invented text. `.gitignore` refuses book and subtitle files;
  re-admit a generated fixture by name with a `!` line.

# README and docs

- `README.md` is the crate's page on crates.io (`readme` in
  `crates/haiyaku/Cargo.toml`) as well as the repository's: what haiyaku
  does, its commands and its license, for someone deciding to use it.
  Contributor process (PRs, CI, releasing) stays out of it.
- `docs/status.md`: where the project stands, Decided, Next, and Open items
  numbered O1, O2, ... . `docs/notes.md`: findings and measurements not
  worth a design doc, newest section first. `docs/pull-requests.md` and
  `docs/releasing.md`: how a change lands and how a version ships.
- Designs go in `docs/superpowers/specs/YYYY-MM-DD-haiyaku-<topic>-design.md`,
  plans in `docs/superpowers/plans/YYYY-MM-DD-haiyaku-<topic>.md`; both are
  committed.
- Why a workflow or config is set up as it is lives in that file's header
  (`advisories.yml` holds how to accept an advisory); docs point at it.
- `.superpowers/` and `.claude/` are gitignored because they can name local
  paths and the corpus; don't link to them from committed files.
- The issue number a code comment cites is an O-number in `docs/status.md`.
- A change that alters behaviour, a command, a flag or the layout updates
  the README or doc that describes it in the same PR, `docs/status.md`
  included. A new doc goes where this list puts it, not in a new top-level
  file; a new kind of doc is added to this list by the PR that creates it.

# Pull requests

- Every change lands on `main` as a squash-merged Forgejo PR;
  `docs/pull-requests.md` has the rules.
- A version PR's title starts with `haiyaku <version>`.
- Keep a branch current by rebasing it onto `main`, never by merging
  `main` into it.

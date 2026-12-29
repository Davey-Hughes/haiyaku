# EPUB collections and library editing implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let a Rust caller or the CLI review and correct proposed stories in an EPUB, extract them independently and look up the right cast at a tap.

**Architecture:** An opened EPUB supplies a block index and an editable draft. Only a checked selection can feed collection extraction. Store each story as an independent log with a mapping back to the physical file and its chapter ranges, so existing series logic can operate on stories.

**Tech Stack:** Rust 2024, MSRV 1.91, `zip`, `html-escape`, `toml`, `rusqlite`, `sha2`, `clap`, existing replay backend.

**Spec:** [Several stories in one EPUB, including the library editing amendment](../specs/2026-12-28-haiyaku-collections-design.md)

## Global Constraints

- Read `docs/status.md` and the spec first. Keep the toolchain pin and `unsafe_code = "forbid"`.
- `default-features = false` plus `collections` must support the entire editor without `extract` or `cli`. Neither is required for storage, sidecars or lookup.
- Editing is local. No model calls, automatic links, file rewrites or database mutations while reviewing. Keep ordinary book commands and public entry points working.
- Use invented fixtures and replay replies. Keep all real text, outlines, caches and databases outside git. No paid runs or changes in taiyaku.
- Preserve zero-based document and block coordinates, one-based story-local chapters and the last-finished-chapter spoiler rule. Keep existing golden prompts exact.

## Review Focus

- A fragment after one letter must never resolve to the first block of the file (1).
- An edit to one of two identically titled scenes must survive a save and reopen without changing its neighbour (3–4).
- Two individually valid selections prepared concurrently must never commit overlapping stories (6).
- A tap in a gap between stories sharing a document must never inherit the previous cast (7).
- A bad second story in an imported series must leave the first story and its previous links intact (10).

---

## Files and execution order

Paths below are relative to `crates/haiyaku/` except paths beginning at the
repository root with `docs/`, `scripts/`, `.forgejo/` or `README.md`. Run
commands from the root. Each task names the files to stage by path and a
commit subject. Include `docs/status.md` with each new capability and
`README.md` with each new command or public workflow.

1. **Editor (1–5):** `src/book/` indexes the EPUB, `src/collections/`
   owns the Rust workflow, `src/bin/haiyaku/collection.rs` handles files
   and terminal output. This can land as a usable editor on its own.
2. **Storage and reading (6–7):** `src/store/` owns ranges and identity;
   `src/cast.rs` resolves reader positions. Task 6 can begin after 1.
3. **Extraction and transport (8–10):** `src/extract/` consumes the
   editor's selection, the CLI selects stories, and `src/store/sidecar.rs`
   carries their layouts. Start after both earlier groups.

In each task run the named check first with the new test alone, confirm
the missing API or failing assertion, then repeat after implementation.
Use the same test name in the command and the test. For a regression,
restore the defect by hand, verify failure, then undo that edit. Keep
each task green before moving on. The snippets specify assertions in
their fixture contexts; use `haiyaku::Result` in library signatures.
Gate integration binaries and their helpers by the features they exercise:
`collections` for editor tests, `cli` for CLI tests, both `collections`
and `extract` for collection extraction, no feature gate for store tests.

### Task 1: Index nested navigation without changing ordinary books

**Files:** Modify `Cargo.toml` (crate), `src/{lib,error}.rs`,
`src/book/{mod,epub,xhtml}.rs`; create `src/book/index.rs`,
`tests/common/collection.rs`, `tests/collections.rs`; modify
`tests/common/mod.rs`, `.forgejo/workflows/ci.yml`, `scripts/check-all.sh`.

**Interfaces:** Consume `Book::open(&Path) -> Result<Book>` and `log::Position`.
Produce `book::IndexedBook::open(&Path) -> Result<IndexedBook>`,
`book(&self) -> &Book`, `entries(&self) -> &[NavEntry]`,
`resolve(&self, target: &str) -> Result<Position>`. `NavEntry` holds
`label`, archive-relative `target` and optional parent index.

- [ ] Write `navigation_keeps_fragments` in `tests/collections.rs` using a
  new `common::collection::plays(dir: &Path) -> PathBuf` built with `zip`
  alone. One `plays.xhtml` has ten nonempty blocks: intro 0, Island
  scenes `[1,3)` and `[3,5)`, gap 5, Port `[6,9)`, notes 9. Both scenes
  are titled “Dawn”; put an unrelated Ada in each play. Nest acts and
  scenes, include a shared parent/child start, absent id and inline
  marker after one letter. Exercise both NCX and EPUB 3 navigation.
  `assert_eq!(index.resolve("plays.xhtml#second")?.block, 3);`
  `assert!(index.resolve("plays.xhtml#inline").is_err());`
  `assert_eq!(index.book(), &Book::open(&path)?);` Keep invalid targets
  in a separate fixture variant so the normal play is selectable.
- [ ] Run `cargo test --no-default-features --features collections --test collections navigation_keeps_fragments`; initially the feature is absent.
- [ ] Add `collections = ["dep:zip", "dep:html-escape", "dep:toml"]`;
  `cli` enables `collections`, `extract` keeps its existing dependencies.
  Gate `book` on either feature. Keep `common::epub` behind `extract`.
  Share the archive walk and block emitter; retain anchors at block
  openings or before the next nonempty block, diagnose duplicate,
  missing, mid-text and dangling anchors. Decode paths and fragments
  separately. Keep the first usable NCX/nav in `Package::tables_of_contents`
  order and its parent indexes before flattening. Allow a collection
  with no usable TOC to proceed to manual review without weakening
  `Book::open`. Leave public `Book` struct literals compatible.
- [ ] Repeat the check; expect PASS. Run `cargo test --test epub --test blocks`
  and `cargo check --no-default-features --features extract`; expect exit 0.
  Add `cargo test --workspace --no-default-features --features bundled,collections`
  to both gates and sync their comments. Check `cargo tree -e normal --no-default-features --features collections`
  has no `clap` or `ureq`.
- [ ] Commit `Index EPUB navigation at block boundaries for collections`.

### Task 2: Suggest stories and expose inspection in Rust

**Files:** Modify `src/lib.rs`, `tests/{collections,common/collection}.rs`;
create `src/collections/{mod,detect}.rs`.

**Interfaces:** Consume `IndexedBook::open` and `entries` (1). Produce
`collections::Editor::open(&Path) -> Result<Editor>`,
`propose(&self) -> Draft`, `blocks(&self, path: &str) -> Result<&[Block]>`.
Expose inspectable `Draft { format, block_version, sha256, stories, excluded, issues }`,
`Story { id, title, start, end, chapters, decision }` and
`ChapterDraft { id, title, start, decision }`. Use `Target` for anchor,
explicit path/block or book end; `Decision` is pending, kept or excluded.
Issues carry a typed kind, severity, optional entry id and optional target.

- [ ] Write `proposals_need_review` on (1), plus flat titles, numbered
  chapters under a work, mixed volumes, unknown-language headings and a
  lone “Start”. `assert_eq!(draft.stories[0].chapters.len(), 2);`
  `assert_ne!(first.id, second.id);`
  `assert_eq!(editor.blocks("plays.xhtml")?.len(), 10);`
  `assert!(sparse.issues.iter().any(|i| i.kind == IssueKind::NeedsDivision));`
- [ ] Run `cargo test --no-default-features --features collections --test collections proposals_need_review`; expect missing `Editor`.
- [ ] Build the above API in `mod.rs`, heuristics in `detect.rs`. Set both
  versions to 1. Generate unique ids in source order, independent of title;
  retain assigned ids on edit. Prefer a play over acts, scenes over acts
  with children. Collapse coincident group starts. Keep introductory
  text visible for assignment. Suggest exclusions for recognisable
  apparatus and pending groups for ambiguous peers, broken targets,
  mixed volumes and sparse contents. Offer `BlockKind::Heading` candidates
  when navigation fails. Never infer a series.
- [ ] Repeat the check; expect PASS, including stable ids on two proposals.
- [ ] Commit `Propose editable stories from navigation and headings`.

### Task 3: Edit and validate selections in memory

**Files:** Create `src/collections/{edit,check}.rs`; modify
`src/collections/mod.rs`, `tests/collections.rs`.

**Interfaces:** Consume `Editor`, `Draft`, `Target` (2) and `resolve` (1).
Produce `Draft::apply(&mut self, edit: Edit) -> Result<()>`,
`Editor::check(&self, draft: &Draft) -> Report` and
`Editor::select<'a>(&'a self, draft: &Draft, choice: Choice) -> Result<Selection<'a>>`.
`Choice` is `One(String)` or `All`. Keep `Selection` construction private;
borrow the editor and own the resolved draft snapshot. Expose read-only
selected stories and all proposed extents for later storage checks.

- [ ] Write `edits_are_atomic` and `selection_checks_the_whole_batch`.
  Target the second Dawn by id, try a missing id, split then join,
  insert/remove, reorder, move a boundary, accept and exclude. Assert
  `assert_eq!(draft, before_rejected_edit);` and
  `assert_eq!(joined.id, original_id);`. For a valid Island and pending
  Port of known extent assert
  `assert!(editor.select(&draft, Choice::One(island_id)).is_ok());`
  `assert!(editor.select(&draft, Choice::All).is_err());`. Reject
  unknown extents that could overlap, duplicate ids, reversed, empty,
  overlapping or gapped chapters, out-of-bounds blocks and missing ids.
- [ ] Run `cargo test --no-default-features --features collections --test collections`; expect missing `Edit`/`Choice`.
- [ ] Implement typed `Edit` variants for the operations above on stories
  and chapters, including rename and correction of unresolved targets.
  Check references before publishing an edit. Preserve the first id on
  split/join, require adjacent joins, retain untouched decisions and allow
  temporary invalid ranges. Resolve in spine order using half-open ranges;
  canonicalise book end to `(document_count, 0)`. Derive chapter ends,
  require first start equal to story start and nonempty text per chapter.
  `Report` returns outline, gaps, issues, per-chapter character counts and
  two calls per eligible chapter. Recompute issues from decisions and targets;
  never trust a saved all-clear. Compare file hash and both versions.
- [ ] Repeat; expect PASS. Verify the two-scene selection estimates four
  calls and a later edit cannot mutate an existing selection.
- [ ] Commit `Edit drafts by id and validate collection selections`.

### Task 4: Persist drafts without a temporary file

**Files:** Modify crate `Cargo.toml`, `src/collections/mod.rs`,
`tests/collections.rs`; create `src/collections/toml.rs`.

**Interfaces:** Consume `Editor::check` (3). Produce
`Draft::to_toml(&self) -> Result<String>` and
`Editor::resume(&self, text: &str) -> Result<Draft>`.

- [ ] Write `unfinished_draft_round_trips` using only public Rust calls.
  Fix the second Dawn, leave Port pending, include quotes, non-ASCII
  titles and a broken target. `assert_eq!(restored, edited);`
  `assert_eq!(editor.check(&restored), editor.check(&edited));`
  `assert!(other_epub.resume(&text).is_err());` Reject future format or
  block versions, unknown fields and malformed target shapes.
- [ ] Run `cargo test --no-default-features --features collections --test collections unfinished_draft_round_trips`; expect missing `resume`.
- [ ] Enable `toml`'s `display` feature and use `toml::Table` for reading
  and writing. Use the spec's `[[story]]` and `chapters` format with
  explicit ids, decisions and diagnostics. Encode path/block as an inline
  table and book end as `{ end = true }`. Round-trip exclusions and
  pending edits. Keep previous issue explanations for review, discard
  stale active diagnostics and recheck against the open index without
  calling `propose`. Refresh the lockfile only if the feature change
  requires it.
- [ ] Repeat; expect PASS. Run `cargo test --no-default-features --features bundled,collections`; expect editor and core tests green.
- [ ] Commit `Save and resume reviewed and unfinished collection drafts`.

### Task 5: Use the public editor from the CLI

**Files:** Create `src/bin/haiyaku/collection.rs`, `tests/collection_cli.rs`;
modify `src/bin/haiyaku/main.rs`, `README.md`, `docs/status.md`.

**Interfaces:** Consume the public APIs from 2–4. Produce
`collection::run(args: &Args) -> Result<(), Failure>` for `Command::Collection`.

- [ ] Write `cli_and_library_exchange_drafts`: generate via `--out`, reopen
  via `resume`, correct one scene, leave another pending, save, then
  `--check` through the binary. Reload those bytes in the editor and
  assert `assert_eq!(editor.resume(&saved_text)?, partially_reviewed);`.
  Resolve the remaining issue and repeat for a successful check. Compare
  labels, ranges, gaps, issue kinds, sizes and estimates with `Report`.
  `assert_eq!(std::fs::read(&path)?, saved);` after a second refused
  `--out`. A check with outstanding errors prints them and exits nonzero;
  `--blocks plays.xhtml` prints block numbers, kinds and text.
- [ ] Run `cargo test --test collection_cli`; expect unknown `collection` command.
- [ ] Make `--out`, `--check`, `--blocks` mutually exclusive and required
  with the EPUB argument. Use create-new writes, no database setup and
  no implicit extraction. Document the feature, in-memory example and
  commands. Exercise `--check` without a writable database.
- [ ] Repeat; expect PASS. Run `cargo test --test cli`; expect existing behaviour.
- [ ] Commit `Expose the Rust collection editor through the CLI`.

### Task 6: Persist completed stories and guard layout changes

**Files:** Create `src/store/{collection.rs,schema/003_collections.sql}`,
`tests/{collection_store,common/stories}.rs`; modify `src/log.rs`,
`src/store/{mod,migrate,book,sidecar}.rs`, `tests/{common/mod,migrate}.rs`.

**Interfaces:** Consume `BookLog`, `Position`, `store::write_log` and
`check_reading_order` in `book.rs`. Produce
`store::story_key(file: &str, id: &str) -> Result<String>`,
`read_layout(conn: &Connection, file: &str) -> Result<Vec<StoryLayout>>`,
`write_story(conn: &mut Connection, layout: &StoryLayout, log: &BookLog, replace: bool) -> Result<()>`.
`StoryLayout` carries file hash, id, block version, ordered document
paths and block counts, ordered chapter starts and story end. Use the
first chapter start as story start. No `collections` dependency here.

- [ ] Write `story_layout_is_exclusive` using invented logs with the ten
  blocks from 1, independent of EPUB features. On two connections precheck
  overlapping ranges, commit one, refuse the other. Verify disjoint additions,
  same id in another file, unchanged writes, title replacement, chapter
  movement, both directions of whole-book conflict and events at a chapter's
  exclusive end. `assert_eq!(read_layout(&db, &file)?.len(), 2);`
  `assert_eq!(schema_version(&db)?, Some(3));`. Extend migration coverage
  for v2 data, v1, rollback and the next unsupported version.
- [ ] Run `cargo test --no-default-features --features bundled --test migrate --test collection_store`; expect missing layout API.
- [ ] Register migration 003 and schema version 3. Add mapping from unique
  `(file, id)` to log key, shared per-file spine/count rows and per-story
  boundaries. Key a story log by the lowercase SHA-256 digest of
  `b"haiyaku-story-v1\0"`, the validated 64-byte lowercase file hash,
  then nonempty UTF-8 id bytes. Keep physical hashes for standalone logs;
  reject key collisions. Document the distinction on `BookRecord` and
  `BookLog`. Retain original document ordinals, with `Document.chapter`
  unset on story rows. Store boundaries independently of replaceable
  chapter rows. Keep foreign keys enabled.
- [ ] Separate common log checks from standalone layout checks. Add
  `pub(super) fn write_story_in(conn: &Connection, layout: &StoryLayout, log: &BookLog, replace: bool) -> Result<()>`
  for imports and normal writes. Recheck key, sources, ordered extents,
  chapter numbering, matching spine, event positions and overlap under an
  immediate transaction. Reuse `write_log` for link invalidation and
  identical-write preservation. Guard every standalone write path,
  including series import, against physical-file and story-key conflicts.
- [ ] Repeat; expect PASS. Run `cargo test --no-default-features --features bundled`;
  retain existing standalone, migration and sidecar invariants.
- [ ] Commit `Store independently replaceable story logs and block ranges`.

### Task 7: Resolve a tap and cut the cast at the preceding chapter

**Files:** Modify `src/{lib,cast}.rs`, `src/store/{collection,series,mod}.rs`,
`tests/{collection_store,snapshot}.rs`.

**Interfaces:** Consume `StoryLayout`, `story_key` (6), `Scope` and
`cast_in_snapshot`. Produce `Tap<'a> { file: &'a str, document: &'a str, block: u32, version: u32 }`,
`story_at(conn: &Connection, tap: &Tap<'_>) -> Result<Option<StoryAt>>`,
`cast_at_block(conn: &Connection, tap: &Tap<'_>, scope: &Scope) -> Result<Option<Cast>>`.
`StoryAt` returns local id, log key for `series_holding`/`read_book`,
title and finished chapter count.

- [ ] Write `no_cast_crosses_a_gap`: on blocks `0..10` assert finished
  counts `assert_eq!(cuts, [None, Some(0), Some(0), Some(1), Some(1), None, Some(0), Some(0), Some(0), None]);`
  Check Ada's identity, unextracted Port, one-chapter Port, invalid
  version, past-end tap, empty document, ambiguous and uniform documents.
  Exercise a concurrent replacement under the existing snapshot harness.
- [ ] Run `cargo test --no-default-features --features bundled --test collection_store --test snapshot`; expect missing `Tap`.
- [ ] Resolve file, path and block, then fold by resolved log key and
  count inside one `in_snapshot`. Reject bad versions/coordinates.
  Return `Ok(None)` in gaps. For `cast_at` and `finished_chapters` on
  collections, require one story and count over the entire nonempty
  document, else `Error::NotFound`. Never let a direct story key bypass
  that condition. Keep the existing standalone path and series cutoffs.
- [ ] Repeat; expect PASS with no EPUB, CLI or extraction modules enabled.
- [ ] Commit `Resolve story casts at precise and document-only positions`.

### Task 8: Preflight and extract a validated selection

**Files:** Create `src/collections/preflight.rs`, `src/extract/collection.rs`,
`tests/collection_extract.rs`; modify `src/collections/mod.rs`,
`src/extract/{mod,run}.rs`, `src/store/{collection,mod}.rs`,
`src/bin/haiyaku/extract.rs`, `tests/{collections,collection_cli}.rs`.

**Interfaces:** Consume `Selection` (3), `read_layout`, `story_key`,
`write_story` (6), `extract_book`'s chapter loop and `llm::Backend`.
Produce `Selection::preflight(&self, conn: &Connection, replace: bool) -> Result<BatchReport>`
under `collections` alone. `BatchReport` lists ready, skipped, conflicts
and unselected title changes by id. With both features expose
`extract_selection(conn: &mut Connection, selection: &Selection<'_>, backend: &dyn Backend, options: &BatchOptions<'_>, progress: &mut dyn FnMut(Progress)) -> Result<BatchReport>`.
`BatchOptions` takes `cache`, `extracted_at` as in `extract::Options`
and `replace: bool`; `Progress` reports chapter and completed story by id.

- [ ] Write `preflight_is_read_only` under `collections` alone and
  `selection_resumes_after_port_fails` with both features. Check all
  stored extents including omitted ids, renamed chapters and stories,
  completed-range moves and an invalid final story before the first call.
  `assert_eq!(calls.len(), 0);` on conflict. Record actual requests;
  verify no other story's text or roster, two calls per nonempty chapter,
  original evidence offsets and local numbering. Interrupt Port, assert
  only Island committed, resume with a fresh backend, and prove cache
  and rejected files are separated by story key. In a separate test
  insert a conflicting story via a second connection during a replay
  call. `assert!(result.is_err());` Verify the concurrent log survives
  unchanged and the overlapping selection never commits.
- [ ] Run `cargo test --no-default-features --features bundled,collections --test collections preflight_is_read_only`
  and `cargo test --test collection_extract`; expect missing APIs.
- [ ] Compare the entire draft to stored ranges in a read snapshot. Reject
  incompatible changes, overlapping additions and conversions before
  backend calls, skip unchanged completed stories unless replacing, require
  replacement for selected title edits. Recheck the full draft against
  current layouts inside each immediate transaction before `write_story_in`.
  Expose that transaction through a crate-private store helper taking
  `&Selection<'_>`, `&StoryLayout`, `&BookLog` and `replace` alongside
  `&mut Connection`. Avoid nesting transactions or holding a lock during calls.
  Guard ordinary `--chapters` before calls even with `--replace`.
- [ ] Share the existing two-call loop, supplying clipped `ChapterText`
  blocks with physical positions, story-local `number` and `toc_entry`,
  fresh roster and story cache per log. Keep the original book path and
  prompts unchanged. Commit one completed story at a time, outside model
  calls. Report completed ids before a later failure. Reject implicit
  selection and mixing `--chapters` with `--collection`; require exactly
  one of `--story ID` and `--all-stories` with `--collection FILE`.
  Update clap requirements on cache/backend options for both modes.
- [ ] Repeat both checks; expect PASS. Run `cargo test --test extract --test cli --test collection_cli`
  with CLI replay cases for both selections and conflicts; expect PASS.
- [ ] Commit `Extract reviewed stories independently and resume partial batches`.

### Task 9: Select stories in show and series orders

**Files:** Modify `src/bin/haiyaku/{show,series,link}.rs`,
`tests/{collection_cli,collection_store}.rs`, `README.md`, `docs/status.md`.

**Interfaces:** Consume `story_key` (6), `cast_at_block` (7),
`series::read(&Path) -> Result<SeriesFile, Failure>` and `link_order`.
Produce `show --story ID` and `[books]` values of either a path string
or `{ path = "book.epub", story = "island" }`.

- [ ] Write `stories_follow_the_selected_order` with Island and Port in
  one file, a third work in another and two orders. Check `show --at 2`,
  HTML, local-only view, default and named orders, replay links before
  and after the evidence chapter, missing story, ambiguous bare path
  and replacement. `assert_eq!(cast.books, vec![island_key, port_key]);`
  `assert_eq!(reversed.books, vec![port_key]);` when Port comes first.
- [ ] Run `cargo test --test collection_cli --test collection_store`; expect CLI refusal of the new syntax.
- [ ] Resolve paths relative to the series file as today; use log keys
  for uniqueness, ordering, lookup, cache and display selection. Include
  story ids in errors. Reuse existing link checks, chronological folds
  and page generation. Reject bare collection references, unknown ids
  and duplicate members. Confirm only links touching a replaced log drop.
- [ ] Repeat; expect PASS. Run `cargo test --test series --test link --test cli`; expect PASS.
- [ ] Commit `Select collection stories in cast views and series orders`.

### Task 10: Transport layouts and run acceptance checks

**Files:** Modify `src/store/{mod,sidecar,collection}.rs`,
`src/bin/haiyaku/export.rs`, `tests/{sidecar,collection_cli}.rs`,
`README.md`, `docs/status.md`; record measurements in `docs/notes.md`.

**Interfaces:** Consume `read_layout`, `write_story_in` (6) and existing
`export`, `migrated_copy`, `read_whole_series`. Produce
`export_collection(conn: &Connection, file: &str, path: &Path) -> Result<()>`,
`import_collection(conn: &mut Connection, path: &Path, expected_sha256: &str) -> Result<()>`.
Keep `export_series` and `import_series` signatures.

- [ ] Write `collection_sidecars_are_atomic` and `series_exports_only_members`.
  Round-trip partial and complete layouts into a compatible database.
  Corrupt the second member's range; after refusal
  `assert_eq!(read_book(&db, &first_key)?, original);`
  `assert_eq!(read_links(&db, &series, &order)?, old_links);`.
  Check wrong file, forged mapping, missing member, mixed ordinary and
  story logs, repeated import, preserved unrelated stories and v1/v2 input.
- [ ] Run `cargo test --no-default-features --features bundled --test sidecar`; expect missing collection exports.
- [ ] Read layouts and logs in one snapshot. Dispatch `export book.epub`
  by physical hash. For a collection include every completed story; for
  series include just ordered members, relevant mappings, spines and
  links. Refuse standalone export/import of a detached story. Validate
  source membership, keys, ranges, versions and destination compatibility
  before applying logs and links in one transaction. Reuse sidecar
  migration and atomic file publication.
- [ ] Repeat; expect PASS. Run `cargo test --test collection_cli` and
  `cargo test --no-default-features --features bundled,collections,extract`;
  expect successful CLI export and direct draft-to-replay tests.
- [ ] With a scratch directory outside git, run `haiyaku collection <epub> --out <draft>`
  and `haiyaku collection <epub> --check <draft>` on the editions in
  the spec. Verify 37 play starts, 20 Hamlet scenes, the missing Romeo
  and Juliet target, 284 fable starts or diagnostics and the Borges
  warning. Record counts, unexpected divisions and warnings only.
  Unresolved drafts must explain the nonzero exit. Never run extraction
  on those books as part of this check.
- [ ] Run `scripts/check-all.sh` with output redirected to a scratch log;
  inspect its exit status and summary. Expect exit 0; report a missing
  `cargo-deny` as an incomplete gate. Run `git diff --check`; expect no output.
- [ ] Commit `Carry collection ranges through collection and series sidecars`.
- [ ] Review the full committed branch against `main` before proposing a PR.

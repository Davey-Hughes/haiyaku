# Single-chapter cast lookups implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give a reader the cast through the last complete group of ten blocks when tapping inside a single-chapter collection story.

**Architecture:** Keep one ordinary story log and an independent stream of provisional events in the same SQLite transaction. Only precise taps can see a prefix of that stream. Separate extraction rosters, ids and caches prevent a finished chapter from supplying a provisional answer.

**Tech Stack:** Rust 2024, MSRV 1.91, `rusqlite`, existing collection editor, model backends, replay fixtures and CLI.

**Spec:** [A cast while reading a single-chapter story (O37)](../specs/2026-12-29-haiyaku-single-chapter-cast-design.md)

## Global Constraints

- Read `AGENTS.md`, `docs/status.md` and the approved spec. Keep the toolchain pin, dependency set and `unsafe_code = "forbid"`.
- Schema version 4, unchanged block numbering version 1. Use SQLite `main` explicitly. Storage, sidecars and lookups work without `extract`, `cli` and `collections`.
- Apply the new default only to a resolved collection story with one kept chapter. No new switch, standalone change, reader integration, release or live model calls.
- Preserve `Tap`, `StoryAt`, `Cast`, `BookLog`, `Progress`, ordinary prompt goldens, cache keys and chapter statistics. Keep provisional data out of ordinary log reads, linking, HTML and `show`.
- Invent all text, EPUBs and replies. Keep corpus data, databases, logs and build output out of commits.

## Review Focus

- An excluded prefix and a zero-block document must not move the tenth block (1, 4).
- A group with no events must be distinguishable from a truncated sidecar (2, 3).
- A concurrent refresh between position and event reads must yield a single version of the cast (4).
- A local provisional id that resembles a linked character must not reveal a future identity or suppress earlier aliases (2, 4).
- Warm caches, repeated titles and late failures must never substitute a full-chapter reply for a group or overwrite its rejection report (5, 6).

---

## Files and execution order

Paths below are relative to `crates/haiyaku/` except `README.md`, `docs/` and `scripts/`. Run commands from the repository root. Each task lists its commit scope; stage and commit those paths only. Check `git diff --cached --check` before each commit. The test snippets give the assertions to put in the named tests; construct the inputs in those tests or the indicated shared fixture. Run each red command again after implementation. For a new private interface, get through compilation with the smallest declaration needed to observe the failing assertion.

1. `src/provisional.rs` owns the group arithmetic and physical positions.
2. `src/store/` owns validation, storage and transport. Build the store before the sidecar and reader paths.
3. `src/cast.rs` applies the visible prefix. Keep the existing fold and name matching rules.
4. `src/extract/` produces independent groups. `src/collections/` supplies estimates without requiring a backend. `src/bin/haiyaku/` reports the cost and progress.

### Task 1: Count complete groups and physical offsets

**Files:** Create `src/provisional.rs` with unit tests. Modify `src/lib.rs`.

**Interfaces:** Consume `store::{StoryLayout, SpineLayout}` and `log::Position`. Provide crate-private `GROUP_SIZE: usize = 10`, `group_count(blocks: usize) -> usize` and `offset(layout: &StoryLayout, at: &Position) -> Result<usize>` in the private `provisional` module.

- [ ] **1. Write `groups_stop_before_completion` and `offset_counts_only_story_blocks`.** Use three documents of 14, 0 and 12 blocks, starting at `(0, 5)` and ending at `(2, 11)`. Allow the exclusive end for measuring length. Also test an end at `(spine.len(), 0)`.

```rust
assert_eq!([0, 1, 9, 10, 11, 19, 20, 21, 264].map(group_count), [0, 0, 0, 0, 1, 1, 1, 2, 26]);
assert_eq!(offset(&layout, &Position { document: 2, block: 1 })?, 10);
assert_eq!(offset(&layout, &layout.end)?, 20);
assert!(offset(&layout, &Position { document: 0, block: 4 }).is_err());
assert!(offset(&layout, &Position { document: 1, block: 0 }).is_err());
```

- [ ] **2. Run red:** `cargo test -p haiyaku --lib --no-default-features --features bundled provisional` must expose the missing cutoff or offset.
- [ ] **3. Implement the arithmetic.** Use `blocks.saturating_sub(1) / GROUP_SIZE` for extraction. For a real tap use `offset / GROUP_SIZE`. Check document and block bounds, subtract the first document's excluded prefix and use checked sums. A zero-block document contributes zero. Accept the end sentinel only as the layout's exact end; event and tap callers require positions strictly before it.
- [ ] **4. Verify** the focused tests pass, including a same-document range and invalid end coordinates.
- [ ] **5. Commit:** `Count visible groups from the start of a collection story`.

### Task 2: Store an optional stream and validate every group

**Files:** Create `src/store/schema/004_provisional.sql`, `src/store/provisional.rs` and `tests/common/provisional.rs`. Modify `src/provisional.rs`, `src/store/{mod,migrate,book,collection,sidecar}.rs`, `tests/common/mod.rs`, `tests/{migrate,collection_store}.rs`.

**Interfaces:** Use Task 1's `offset` and `group_count`. Add crate-private `Provisional { counts: Vec<u32>, events: Vec<Event> }` in `src/provisional.rs` with `Debug, Clone, PartialEq`. Inside this type only, `Event.chapter` is the one-based group, `seq` is contiguous across groups and ids are the provisional roster's original `c1`, `c2`, … . Provide `provisional::scope_ids(body: &mut EventBody)` to prefix **all** entity references with `p:` on the way into a public fold. Expose `store::read_provisional_in(conn: &Connection, layout: &StoryLayout) -> Result<Option<Provisional>>` internally.

- [ ] **1. Pin migration behaviour.** In `tests/migrate.rs` extend sorted `TABLES` and `every_table_takes_a_row_with_foreign_keys_on` with a single-chapter story and the three new row types. Add `v3_migrates_without_inventing_groups`. Build a v3 database with immutable 001–003 and `main.haiyaku_schema` set to 3, following `filled_v2`. Populate a story before migration and compare layout/log before and after. Update current-version checks including `collection_store.rs` and the too-new case to 5/4. Preserve historical and synthetic migration assertions.

```rust
assert_eq!(schema_version(&conn)?, Some(4));
assert_eq!(count(&conn, "haiyaku_provisional"), 0);
assert_eq!(read_book(&conn, &key)?, original);
assert!(dangling(&conn).is_empty());
```

- [ ] **2. Run red:** `cargo test -p haiyaku --test migrate --test collection_store` must show the current schema is 3.
- [ ] **3. Register migration 004 in `migrate.rs`.** Set `SCHEMA_VERSION` to 4. Add three tables with cascading foreign keys: `haiyaku_provisional(book PRIMARY KEY REFERENCES haiyaku_story(book), format, group_size)`, `haiyaku_provisional_group(book, number, event_count)` keyed by `(book,number)` under the header, and `haiyaku_provisional_event` keyed by `(book,seq)` under `(book,number)`. Use TEXT book keys, INTEGER counters, format 1 and size 10. Include `document, block, quote, type` and typed nullable columns with the same result names as `book::event_from_row`; select `number AS chapter`. Constrain required and forbidden fields by variant. Preserve `main` qualification and the caller's FK setting. Verify migration tests turn green.
- [ ] **4. Write store unit tests** `round_trips_all_seven_bodies`, `missing_is_not_empty`, `bad_group_is_rejected` and `replacement_follows_log_equality`. In `tests/common/provisional.rs` provide `island() -> (StoryLayout, BookLog)` extending `common::stories::story(FILE, "island", &[2], 26)` to a 30-block spine, and `seed(conn: &Connection, key: &str) -> Result<()>` for two groups in a previously written story: introduce provisional Ada at physical 2, introduce Bo and their friendship at 12. Use checked SQL fixtures, independent of extraction.

```rust
assert_eq!(read_provisional_in(&conn, &layout)?, Some(expected.clone()));
assert_eq!(expected.counts, [2, 0, 5]); // separate 31-block round-trip fixture
assert!(matches!(read_provisional_in(&damaged, &layout), Err(Error::Invalid(_))));
```

- [ ] **5. Run red:** `cargo test -p haiyaku --lib --no-default-features --features bundled store::provisional` must expose the missing read/write behaviour.
- [ ] **6. Implement `store/provisional.rs`.** Add `pub(super) fn replace_in(conn: &Connection, layout: &StoryLayout, data: Option<&Provisional>) -> Result<()>` and share validation between read and write. Reuse `book::{event_type,event_from_row,check_reading_order}` with sibling visibility. Read ordered rows including empty groups; avoid allocating from untrusted counts. Detect stray children without a header. A v3 read returns `None`; missing v4 tables are errors. Validate even if FKs or check constraints were disabled.

  Require one chapter, a positive expected group count, contiguous group numbers, exact counts including zero, matching event sequence, valid body fields and `offset(layout, &event.at)? / 10 + 1` equal to the recorded group. Reject the exclusive end, unknown format/size, missing or duplicate introductions, references before introduction, invalid merges, stray body fields and `p:`-prefixed output ids colliding with ordinary entity ids. Test each fault independently. Do not sort events by evidence position.
- [ ] **7. Integrate writes in `store/collection.rs`.** Add final parameter `groups: Option<&Provisional>` to internal `write_story_in`, initially passing `None` from existing callers. Evaluate `is_stored` before changing the log. On absent input preserve groups only for an identical log. On supplied input replace groups even if `write_log` short-circuits. Insert a new story before its header. Use the caller's immediate transaction; keep all old boundary, `replace` and link rules. Test identical public rewrites, changed logs, groups-only replacement retaining links, and rollback on invalid incoming data.
- [ ] **8. Verify:** rerun both focused commands and `cargo test -p haiyaku --no-default-features --features bundled --test collection_store`. All pass, with temporary tables of the same names left untouched.
- [ ] **9. Commit:** `Store validated provisional events alongside story logs`.

### Task 3: Carry the stream through collection and series sidecars

**Files:** Modify `src/store/sidecar.rs`, `tests/{collection_store,sidecar}.rs`, `tests/common/provisional.rs`. Reuse Task 2's `read_provisional_in`, `write_story_in` and fixtures.

**Interfaces:** Add `groups: Option<Provisional>` to internal `Member`. Keep `export_collection`, `import_collection`, `export_series`, `import_series`, `export_book` and `import_book` signatures.

- [ ] **1. Write `groups_travel_only_with_members`, `v3_import_preserves_groups_only_for_identical_logs` and `bad_second_member_rolls_back`.** Export two stories as a collection and just one as a series. Compare group counts and typed rows, ordinary logs and links through two imports. Verify imports of changed v3 logs, v3 input bytes unchanged, and the existing v2 standalone fixture.

```rust
assert_eq!(group_counts(&series_file, &included)?, [1, 2]);
assert!(group_counts(&series_file, &excluded)?.is_empty());
assert!(import_collection(&mut db, &damaged_path, FILE).is_err());
assert_eq!(read_book(&db, &first_key)?, before);
assert_eq!(read_links(&db, &series, &order)?, old_links);
```

  Define test helper `group_counts(conn: &Connection, key: &str) -> Result<Vec<u32>>` reading `event_count` ordered by `number`. Remove a final event, an empty group or a header with FKs off; add an unrelated orphan under each new table. Verify corrupt export leaves the old destination intact and corrupt collection, series and standalone imports leave the library intact.
- [ ] **2. Run red:** `cargo test -p haiyaku --no-default-features --features bundled --test collection_store --test sidecar` should show missing groups or an accepted bad sidecar.
- [ ] **3. Implement transfer.** Read groups in `read_member` in the source snapshot; pass `member.groups.as_ref()` in `write_members`. Validate membership in `check_membership` with exact counts for headers, groups and events and `PRAGMA main.foreign_key_check` on all three tables. Refuse extra provisional rows on standalone import too. Retain `open_sidecar` migration on a copy, series subset selection, atomic destination replacement and existing transactions.
- [ ] **4. Verify:** repeat the red command, expecting all green. Compare an ordinary standalone export against the zero-group expectation.
- [ ] **5. Commit:** `Transport provisional casts with their collection stories`.

### Task 4: Resolve an exact tap and fold only visible events

**Files:** Modify `src/store/{collection,mod}.rs`, `src/cast.rs`, `src/lib.rs`, `tests/{collection_store,snapshot}.rs`, `tests/common/provisional.rs`, `README.md`, `docs/status.md`.

**Interfaces:** Consume Tasks 1–3. Replace internal `story_in_snapshot`'s result with `Result<Option<(StoryAt, StoryLayout, Position)>>`; project the first item for public `story_at`. Add `local: Option<&[Event]>` to `cast_in_snapshot(conn: &Connection, book: &str, finished: u32, scope: &Scope, local: Option<&[Event]>) -> Result<Cast>`. Document-only calls pass `None`.

- [ ] **1. Write `a_tap_uses_only_prior_groups` and `provisional_cast_keeps_series_cutoff`.** Use `island` and `seed`; `tap(b)` constructs `Tap { file: FILE, document: "plays.xhtml", block: b, version: 1 }`. Put a later name and a revealing relation in the ordinary log. For a second fixture use Task 1's split spine. Assert gaps, version errors, no group record and all earlier document-only results are unchanged.

```rust
for (b, n) in [(2, 0), (11, 0), (12, 1), (21, 1), (22, 2), (25, 2), (12, 1)] {
    let cast = cast_at_block(&conn, &tap(b), &Scope::Book)?.unwrap();
    assert_eq!(cast.characters.len(), n);
    assert!(cast.characters.iter().all(|c| c.key.id.starts_with("p:") && c.last.chapter == 1));
    assert_eq!(story_at(&conn, &tap(b))?.unwrap().finished, 0);
}
assert!(cast_at_block(&conn, &tap(26), &Scope::Book)?.is_none());
```

- [ ] **2. Write `provisional_names_and_links_obey_the_cut` and `group_refresh_reads_one_snapshot`.** Check a rank-zero primary survives, local rank-zero aliases disappear, earlier members keep theirs, and a shared surname returns both characters in introduction order. Exercise a later name, `SameAs`, `Overturned`, a future current-member link and two reading orders. Assert all public chapter references are 1 locally. Use `snapshot.rs::interrupted_reader` on the first provisional query; commit a replacement, verify old then new results. Shadow the three new tables with temp objects. Repeat existing invalid-position, absent-story and `Scope::Series` error cases on a story with groups.
- [ ] **3. Run red:** `cargo test -p haiyaku --no-default-features --features bundled --test collection_store --test snapshot` should report zero characters at physical block 12.
- [ ] **4. Implement `cast_at_block` in its existing snapshot.** Reuse the resolved layout and position. With data present, validate the stream, take events with `chapter <= offset / GROUP_SIZE`, scope ids and set each chapter to 1 before `Folder::apply`. Factor the local fold out of the two scope arms: for provisional data start the actual book once with no current links; otherwise preserve `fold_in`. Fold earlier books normally. After `finish` remove only local aliases with `name.rank() == 0` on the provisional path. Never change `characters_named`, `StoryAt.finished`, earlier facts or the ordinary chapter log.
- [ ] **5. Verify:** repeat the focused command, then `cargo test -p haiyaku --no-default-features --features bundled --test lookup --test fold --test series`. Document the difference between tap and finished-chapter answers, provisional ids and the v3 fallback.
- [ ] **6. Commit:** `Show completed groups at precise single-chapter taps`.

### Task 5: Extract provisional groups with an independent roster

**Files:** Create `src/extract/provisional.rs` with unit tests. Modify `src/extract/{mod,run,roster}.rs`. Keep the new runner behind `collections` inside `extract`.

**Interfaces:** Use Task 1's arithmetic and Task 2's `Provisional`. Provide `extract::provisional::groups(key: &str, id: &str, chapter: &ChapterText, backend: &dyn Backend, cache: Option<&Path>, progress: &mut dyn FnMut(GroupProgress<'_>)) -> Result<Option<Provisional>>` within `extract`. Define `GroupProgress<'a>` with `id: &'a str`, `number: u32`, `blocks: Range<usize>` (story-local, half-open), `seconds: f64`, `cost_usd: Option<f64>`, `kept: u32`, `rejected: u32`. Derive `Debug, Clone`. Re-export the type publicly in Task 6.

- [ ] **1. Write `groups_have_no_later_context` and `all_survivors_reach_both_checks`.** Use 41 placed blocks over two documents, two different final blocks and chapter titles, and the same first four pairs of replies. Introduce a descriptive character in group 1, leave groups 2 and 3 empty, then name that character by referring to its original id in group 4. Include a relation in the second pass. Capture both prompts per group and verify the checker accepts every listed reference, including one just introduced. Include an ordinary roster control that drops an old unmentioned id.

```rust
assert_eq!(prompts_a.len(), 8);
assert_eq!(prompts_a, prompts_b);
assert!(prompts_a.iter().all(|p| !p.contains("Secret heir")));
assert_eq!(a, b);
assert_eq!(a.counts[1..3], [0, 0]);
assert_eq!(progress[3].blocks, 30..40);
assert!(matches!(&named.body, EventBody::Named { entity, .. } if entity == "c1"));
```

- [ ] **2. Write `cache_and_rejections_are_separate` and `a_failed_pass_resumes_at_that_pass`.** Repeat identical text in two groups and two story keys. Exercise each pass failing twice, then a successful retry run and a fully cached run. Check `assert_eq!(remaining_calls, 0)` on warm replay, the error contains story id, range and pass, and all earlier rejection files stay byte-identical. Compare the ordinary reply paths and stored chapter stats with a whole-chapter run alone.
- [ ] **3. Run red:** `cargo test -p haiyaku --all-features --lib extract::provisional` must expose the missing runner or the missing early character in group 4.
- [ ] **4. Factor the two passes out of `run.rs::extract_chapters`.** Share `run_passes(roster: &mut Roster, chapter: &ChapterText, backend: &dyn Backend, cache: Option<&Cache>, what: &str) -> Result<Chapter>` with the group runner. Preserve `answer` retries, schemas, `put_rejected` pass labels, cost summation and the empty chapter path. Retain the exact ordinary paths and prompt strings. For groups use `Cache::new` with the parent `<cache>/<key>/provisional/v1-10` and the group number as its final component. Use the existing request digest for the two distinct prompts/schemas. Label rejections by pass. Supply `what` with the story id, group number and block range; `answer` must receive the pass too.
- [ ] **5. Implement `Roster::for_groups() -> Self` and `groups`.** Add a private roster flag defaulting to false. In `listed` include all surviving ids when set; prompts and checkers already use that method. Keep `Roster::new` and the ordinary recency rule intact. Return `None` for zero groups. Otherwise process successive slices of ten, preserving each `PlacedBlock.at`, setting `number` and `toc_entry` to the checked one-based group number and title to empty. Derive the documents range from the slice. Use one fresh roster per story. Append the checked event-count delta (including zero) and report progress only after both passes succeed. Never pass the ordinary roster or log into this runner.
- [ ] **6. Verify:** rerun the unit tests and `cargo test -p haiyaku --all-features --test extract --test check`. Check ordinary extraction alone with `cargo test -p haiyaku --no-default-features --features bundled,extract --test extract`. Prompt goldens must be unchanged.
- [ ] **7. Commit:** `Extract groups from only their text and earlier characters`.

### Task 6: Enable the default and report its cost

**Files:** Modify `src/collections/check.rs`, `src/extract/{mod,collection}.rs`, `src/store/collection.rs`, `src/bin/haiyaku/{collection,extract}.rs`, `tests/common/collection.rs`, `tests/{collections,collection_extract,collection_cli}.rs`, `README.md` and `docs/status.md`.

**Interfaces:** Add `Selection::estimated_calls(&self, id: &str) -> Option<usize>` for selected stories and `Report::provisional_calls(&self) -> usize` for the extra calls included in the total. Keep `ResolvedStory::estimated_calls()` as a deprecated chapter-only method. Add the public entry point below alongside `extract_selection`; re-export it and `GroupProgress` behind the existing feature gates.

```rust
pub fn extract_selection_with_groups(
    conn: &mut Connection, selection: &Selection<'_>, backend: &dyn Backend,
    options: &BatchOptions<'_>, progress: &mut dyn FnMut(Progress<'_>),
    on_group: &mut dyn FnMut(GroupProgress<'_>),
) -> Result<BatchReport>
```

- [ ] **1. Write `estimates_count_kept_story_blocks` in `collections.rs`.** Build `tests/common/collection.rs::single_chapter(dir: &Path, blocks: usize) -> PathBuf` with `outlined_book`, counting any heading in the requested total. For each pair below check the selected story estimate and the eligible story total. Add the split-spine fixture, an excluded prefix, a pending story, and a long two-chapter story. Use the selection method in `selection_checks_the_whole_batch`.

```rust
// (blocks, total calls) for one eligible single-chapter story
let cases = [(1, 2), (9, 2), (10, 2), (11, 4), (19, 4), (20, 4), (21, 6), (264, 54)];
assert_eq!(selection.estimated_calls(&id), Some(total));
assert_eq!(selection.estimated_calls("missing"), None);
assert_eq!(report.estimated_calls, total);
assert_eq!(report.provisional_calls(), total - 2);
```

- [ ] **2. Run red:** `cargo test -p haiyaku --no-default-features --features bundled,collections --test collections` should expose the missing extra calls. In `check.rs` share one calculation using the kept chapter ranges and `Extent::blocks(editor.book()).count()` only for exactly one chapter. Compute the report total over independently eligible stories, derive extras by subtracting ordinary calls, and keep checked conversions. Run the command again; all pass.
- [ ] **3. Write `single_chapter_commits_both_streams` and `provisional_failure_leaves_story_intact` in `collection_extract.rs`.** Reuse `RecordingReplay::new` and `introduction`. For 21 blocks queue the ordinary pair first, then two pairs. Put an ending-only name and a misleading early quote in the ordinary result. Compare two endings, holding the early replies and physical text constant: compare requests after the ordinary pair and compare cast contents ignoring differing book hashes. Check every tap, chapter completion and a return to block 9. Assert six calls, one `Chapter`, two groups then `Completed`, and the same results with the old wrapper. Check ordinary chapter numbers, costs and `read_events` exclude groups.

```rust
assert_eq!(group_ranges, [0..10, 10..20]);
assert_eq!(story_at(&db, &tap(20))?.unwrap().finished, 0);
assert_eq!(read_book(&db, &key)?.chapters.len(), 1);
assert!(characters_named(&early_cast, "Secret heir").is_empty());
assert_eq!(read_book(&db, &key)?, before_failed_replace);
assert_eq!(cast_at_block(&db, &tap(20), &Scope::Book)?, old_cast);
```

  Fail each group pass on a second story; check the first is committed, no partial second story or replacement is visible and a rerun skips the first and resumes from cache. Adapt `batch_skips_a_story_committed_by_another_connection_during_a_call` to fire inside the last group. Verify a concurrent compatible writer wins without receiving the losing writer's groups and an incompatible write aborts. Check refreshing an old story requires `replace`.
- [ ] **4. Write `collection_reports_ready_groups_and_keeps_show_ordinary` in `collection_cli.rs`.** Use zero-padded replay filenames. Check `--check` stdout for the 21-block story alone. For `extract` add a second, already stored story to the draft; assert stderr estimates only the ready story. Check an unavailable backend on all-skipped rerun, and `show --at 0`, `--at 1` and `--html`. Assert the group cost is separate from chapter cost and an unknown cost stays unknown. Keep `assert_report` and short-fixture expectations in sync.

```rust
assert!(check_stdout.contains("Estimated model calls: 6"));
assert!(check_stdout.contains("Provisional calls: 4"));
assert!(extract_stderr.contains("Ready: 6 model calls (4 provisional"));
assert!(extract_stderr.contains("group 2, blocks 10..20"));
assert!(!html.contains("group 2"));
```

- [ ] **5. Run red:** `cargo test -p haiyaku --all-features --test collection_extract --test collection_cli` should expose missing group calls and reporting.
- [ ] **6. Integrate extraction.** Move the existing batch loop to `extract_selection_with_groups`; delegate from the old function with a no-op `on_group`. Match `chapters.as_slice()` after ordinary extraction. For `[chapter]` call Task 5's `groups`; otherwise pass `None`. Add `groups: Option<&Provisional>` to `write_selected_story`, forward it only after the transaction's full preflight succeeds and permits writing. Keep `Completed` after commit and `Skipped` on races. Retain ordinary `Progress::Chapter` timing.
- [ ] **7. Wire CLI estimates and progress.** Keep the existing total line, then print `Provisional calls: {extra}`. After successful preflight sum only `ready` ids. Preserve the all-skipped return before cache/backend setup. Print `Ready: {total} model calls ({extra} provisional; before retries and cache hits)` before setup. In the separate callback include story id, one-based group, zero-based half-open range, elapsed time, cost if known and both counts. Preserve first stderr failure across callbacks.
- [ ] **8. Verify** both focused commands and `cargo test -p haiyaku --all-features --test collections --test cli --test snapshot`. In `single_chapter_commits_both_streams`, compare all 21 precise taps after collection and series round trips with the source. Confirm no new ordinary calls or altered golden prompts in standalone and multi-chapter fixtures.
- [ ] **9. Update documentation.** Explain the default cost formula and 10/11/20/21 boundaries, provisional aliases and ids, skips, `--replace`, old sidecars and reader upgrade before sharing v4. Update `docs/status.md` including the Decided cutoff, the estimates and O37. Preserve the older collection measurement as historical. Mention that model interpretation can still be wrong.
- [ ] **10. Run `scripts/check-all.sh`** with output redirected to a scratch log. Require exit 0 through advisories and all three feature test configurations. Report a missing `cargo-deny` separately if O5 applies. Run `git diff --check main` and verify only intended paths before committing.
- [ ] **11. Commit:** `Extract and report provisional casts for single-chapter stories`. Review the whole branch against `main` before any PR, following `docs/pull-requests.md`.

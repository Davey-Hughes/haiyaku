# Provisional roster context implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Help the model distinguish people who share a description by showing who appeared beside it when it first entered the provisional roster.

**Architecture:** Derive companion IDs from accepted events in the story's existing group roster. Render a conditional section in the first prompt only. Leave ID resolution and the reader fold alone.

**Tech Stack:** Rust, Cargo, existing `Replay` backend, invented EPUB fixtures and prompt goldens.

**Spec:** [Remembering who appeared beside a description](../specs/2026-12-30-haiyaku-provisional-roster-context-design.md)

## Global Constraints

- Use only accepted events from earlier groups of this story. Keep the ten-block text window and both calls per group.
- Keep ordinary prompts and the reveal prompt byte-identical for identical inputs. Raise the shared `PROMPT_VERSION` from 5 to 6.
- Preserve current-group evidence checks, reply schemas, request-based cache keys, storage, reader cutoffs and lookup.
- Use invented data and recorded replies only. A fresh model run requires separate approval.

## Review Focus

- An alias can supply the only useful block; an alias in a later group must contribute nothing.
- Equal block numbers in two spine documents must stay separate.
- A merge can redirect both ends of a clue, introduce a self-reference or promote a description to a name.
- Roster order puts `c2` before `c10`, even when evidence arrives in the opposite order.
- A changed ending or completed log must leave a clue-bearing provisional request unchanged.

---

### Task 1: Carry earlier companions into the provisional first call

**Files:** Under `crates/haiyaku/`, modify `src/extract/roster.rs` (derive rows and unit-test them), `src/extract/prompt.rs` (render and version), `src/extract/provisional.rs` (tests only) and `tests/collection_extract.rs` (cutoff check). Add `tests/golden/provisional_first_call.txt`. Update `README.md` and `docs/status.md`.

**Interfaces:** Consume `Roster::listed(&self, chapter: &ChapterText) -> Vec<String>`, `Roster::events`, `survivor` and `shown_rank`. Add `pub(super) fn description_context<'a>(&'a self, listed: &'a [String]) -> Vec<(&'a str, Vec<&'a str>)>` on `Roster`. Its input is the first call's roster before `run_passes` accepts any event from this group. Return `(description ID, companion IDs)` rows. Keep public signatures unchanged.

- [ ] **1. Pin the missing distinction.** In `provisional.rs` use `chapter`, `character`, `check` and `Roster::for_groups()` for `description_context_changes_only_the_first_call`. Introduce `c1` Ada, `c2` her guide and `c3` Bea in that reply order. In one history the guide shares Ada's block; in the other the guide shares Bea's. Keep the other person in a separate block. Use identical names, no relations and identical ten-block group 2 texts. Set `ChapterText.number` to 2 explicitly. Capture `a` and `b` with `prompt` and compare `reveal_prompt` on the same respective rosters after empty first replies.

```rust
assert!(a.contains("\nc2 | c1\n"));
assert_eq!(a.replace("\nc2 | c1\n", "\nc2 | c3\n"), b);
assert_eq!(reveal_a, reveal_b);
assert!(!reveal_a.contains("Earlier descriptions"));
```

- [ ] **2. Verify red.** Run `cargo test --locked --all-features --lib description_context_changes_only_the_first_call`. Expect the first assertion to fail because the prompt lacks the row.
- [ ] **3. Pin row selection** in `roster.rs` tests with `collections` enabled. Use `Roster::push` and the existing `name` helper. In the assertions, `rows` denotes the result of `description_context` with the corresponding `listed` vector kept alive.

```rust
// description_context_alias_and_position: c2 introduced alone; its group-1
// alias shares (1, 4) with c1's appearance. Exclude c3 at (0, 4), a
// relation-only endpoint and a companion at a group-2 alias.
assert_eq!(rows, vec![("c2", vec!["c1"])]);
// description_context_merge_order: c4 absorbs c5, combining both origins;
// c5's companion c10 precedes c2 in evidence. Include duplicate routes
// to c2 via a merged companion and a c4/c5 overlap that becomes self.
assert_eq!(rows, vec![("c4", vec!["c2", "c10"])]);
// description_context_promotion: a title alone keeps the row. A Named
// event or merging in a given name removes it in separate cases.
assert!(rows.is_empty());
```

  Give other participants personal names unless testing a second description. Also check two surviving rows in roster order, a companion introduced after the description in the same block, an omitted companion outside `listed`, and an ordinary `Roster::new()` with the same events. Add the method returning an empty vector and run `cargo test --locked --all-features --lib description_context`; expect the positive rows to fail.
- [ ] **4. Derive the rows.** Return early unless `list_all_survivors` is set. Index `Introduced` and `Appeared` by `(document, block)` and track each original ID's introduction group and positions, including its `Alias` positions in that group only. Collect positions before looking up companions so reply order cannot hide a match. Resolve both sides through `survivor`, combine by current ID, drop self and traverse `listed` for both orders. Emit only nonempty rows with `shown_rank == 0`. Run `cargo test --locked --all-features --lib extract::roster`; expect all to pass.
- [ ] **5. Render the section.** In `prompt.rs` pass the same `listed` slice to `fn lists(roster: &Roster, listed: &[String]) -> String` and the new method. Keep the reveal path on `lists` alone. After the relations and before `Rules:`, use the spec's exact heading and `row` with comma-space joined IDs. Include the spec's continuity, fresh-ref and alias instructions only with nonempty rows. Set `PROMPT_VERSION` to 6. Repeat step 2; expect a pass.
- [ ] **6. Pin the bytes.** In the step 1 test compare `format!("{SYSTEM}\n---\n{a}---\n{}\n", schema())` with `include_str!("../../tests/golden/provisional_first_call.txt")`, importing `SYSTEM` and `schema` from `crate::extract`. Review the whole invented golden. For an isolated guide without companions, compare the entire first prompt with an ordinary roster that lists the same recent IDs. Verify `cargo test --locked --all-features --test extract byte_for_byte` passes with both existing goldens unchanged.
- [ ] **7. Check recorded choices.** Add `description_context_keeps_both_choices` beside `groups_have_no_later_context`. Use `Capture` and `groups` with 41 blocks, the Ada history in group 1, two empty groups, and two variants in group 4: Bea meets her own guide (`new1` becomes `c4`), or Ada lends Bea her guide (`c2` appears). Require eight requests per run, the clue in first calls at indices 2, 4 and 6 only, and the expected `Introduced` or `Appeared` event. Supply a relation quoting only group 1 in a later empty group; require rejection and no stored relation.
- [ ] **8. Exercise the cutoff with a clue.** In `tests/collection_extract.rs` add `description_context_ignores_completion` using `single_chapter_commits_both_streams` as the pattern for two endings and different ordinary replies. Use `common::collection::outlined_book` with one linked heading, “Ada met her guide.”, 18 identical filler paragraphs and the ending. Both group-1 introductions quote the same sentence. Assert `calls.len() == 6`, the section occurs only in `calls[4]`, and `calls[2..]` and the provisional casts at taps 9, 10 and 20 agree across endings after `omit_story_key`. Verify the finished logs name different people. Keep the existing two-stream test intact.
- [ ] **9. Verify the regression.** Run `cargo test --locked --all-features description_context` and `cargo check --locked --no-default-features --features bundled,extract`. Expect zero failures. Temporarily disable the new section; the two-history and cutoff tests must fail. Restore it and repeat. Check that only the new golden changed under `tests/golden/`.
- [ ] **10. Document the change** beside the provisional extraction and `--replace` discussion in `README.md` and the single-chapter extraction description in `docs/status.md`. Explain the limited clues, possible mistakes and duplicates, unchanged existing cards and potential billable cache misses on replacement.
- [ ] **11. Run `scripts/check-all.sh`** and inspect the exit status and log, including advisories. Report a missing `cargo-deny` separately. Check `git diff --check` and the staged diff including the new golden. Recorded choices verify mechanics only.
- [ ] **12. Commit** the task files by path with `Show earlier companions for provisional character descriptions`. Review the complete branch diff against `main`.

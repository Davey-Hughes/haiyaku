# Recent provisional descriptions implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Help the first provisional call recognize a person named just after a group boundary, including when two existing cards need a link.

**Architecture:** Derive recent refs from the accepted events behind the listed survivors. Give them their own conditional line and instructions in the first prompt, independent of the companion list. Reuse the existing name and `same_as` checks.

**Tech Stack:** Rust, Cargo, recorded `Replay` replies, invented EPUB fixtures and prompt goldens.

**Spec:** [Recognizing an unnamed character across a group boundary](../specs/2026-12-30-haiyaku-recent-provisional-descriptions-design.md)

## Global Constraints

- Use only the accepted history of this story before the first call for group `N`. Require earliest introduction `N - 1` and current shown rank 0.
- Keep the ten current blocks, two calls per group, evidence rules, reply schemas, storage and reader cutoffs unchanged.
- Keep ordinary and reveal requests byte-identical for identical inputs. Raise `PROMPT_VERSION` from 6 to 7. Keep request-based cache keys.
- Use invented text and recorded replies. No live comparison, corpus data or reader changes.

## Review Focus

- An empty group consumes the hint, even if the last accepted event is still the introduction.
- A recent description can lack companions; an older one can still have them.
- A recently merged ID can carry an older introduction or a better name from either side.
- A lone recent courier can be a different person from the next courier.
- A correct join at the new cutoff must leave the earlier cast intact, even when the ending changes.

---

### Task 1: Mark still-unnamed arrivals for one provisional group

**Files:** Under `crates/haiyaku/`, modify `src/extract/roster.rs` (selection and unit tests), `src/extract/prompt.rs` (wording and version), `src/extract/provisional.rs` (prompt tests), `tests/collection_extract.rs` (recorded choices and cutoffs) and `tests/golden/provisional_first_call.txt`. Update `README.md` and `docs/status.md` alongside the provisional companion discussion.

**Interfaces:** Consume `ChapterText.number: u32`, `Roster::listed(&self, chapter: &ChapterText) -> Vec<String>`, `events()`, `survivor` and `shown_rank`. Add `pub(super) fn recent_descriptions<'a>(&self, number: u32, listed: &'a [String]) -> Vec<&'a str>` to `Roster`, returning refs borrowed from the first call's listed slice. Keep public interfaces unchanged.

- [ ] **1. Pin the one-group difference.** In `provisional.rs` replace `description_context_omits_empty_section` with `recent_descriptions_expire_after_an_empty_group`. Use its isolated guide reply and `check` in two group rosters with the introduction in group 2 or group 1, respectively. Leave the other group empty. Use the same group 3 (`[REPEATED; 10]`) in both. Let `recent` and `older` be their first prompts, `ordinary` the ordinary prompt with the same guide listed, and `hint` the exact added paragraph in step 6 including its leading and trailing newlines. Compare reveals after empty first replies.

```rust
assert!(recent.contains(hint));
assert_eq!(recent.replacen(hint, "", 1), older);
assert_eq!(older, ordinary);
assert!(!recent.contains("Earlier descriptions"));
assert_eq!(recent_reveal, older_reveal);
assert!(!recent_reveal.contains("Unnamed characters first recorded"));
```

- [ ] **2. Verify red.** Run `cargo test --locked --all-features --lib recent_descriptions_expire_after_an_empty_group`. Expect the missing-hint assertion to fail.
- [ ] **3. Pin selection.** In `roster.rs` use `description_tests` helpers and a temporary empty-return method. In `recent_descriptions_order_and_rank`, introduce `c1` in group 1 and give it an appearance and alias in group 2. In group 2 introduce title-only `c2`, descriptions `c3` and `c4` promoted there by `Named` to a given name and surname respectively, named `c5` through `c9`, and isolated unnamed `c10`. Assert the following with `ids = listed(&roster, 3)` and `subset` containing only `c10`. Repeat with an ordinary roster expecting no refs.

```rust
assert_eq!(roster.recent_descriptions(3, &ids), ["c2", "c10"]);
assert_eq!(roster.recent_descriptions(3, &subset), ["c10"]);
assert!(roster.recent_descriptions(4, &ids).is_empty());
```

- [ ] **4. Pin merge history.** In `recent_descriptions_follow_merges`, push two descriptions and `merge(keep, other)` in group 2, varying the first introduction and survivor. With both introduced in group 2, assert `assert_eq!(refs, [keep])` for either direction. With the first introduced in group 1, assert `assert!(refs.is_empty())` in both directions. Repeat the same-group case with one named participant; expect no refs whichever survives. Run `cargo test --locked --all-features --lib recent_descriptions`; expect positive cases to fail with the stub.
- [ ] **5. Derive refs.** In `roster.rs` return early for ordinary rosters and `number <= 1`. Index the minimum `event.chapter` of `Introduced` events by current survivor. Filter `listed` in its existing order by that minimum and shown rank. Run `cargo test --locked --all-features --lib extract::roster`; expect all to pass.
- [ ] **6. Render the hint.** In `prompt.rs::prompt` use `chapter.number` and the existing `listed` slice. After any companion context and before the existing blank line preceding `Rules:`, append the following only for nonempty results. Substitute the refs joined by `, ` for `c1`. Start and end the addition with one newline. Set `PROMPT_VERSION` to 7.

```text
Unnamed characters first recorded in the preceding group: c1
The opening may continue a scene. If this chapter identifies a listed character by name, reuse that ref and give the name. If it shows that two listed refs are one person, use same_as with evidence from this chapter. Recency alone never establishes identity, even with a single ref. Keep distinct people separate.
```

- [ ] **7. Check both hints independently.** Repeat step 2 expecting a pass. In `description_context_keeps_both_choices` keep the existing companion assertions at request indices 2, 4 and 6. Add `assert_eq!(prompt.contains("Unnamed characters first recorded in the preceding group: c2\n"), index == 2)` and check the heading is absent at every other index. This covers both hints, companions alone and neither; step 1 covers recency alone. In `recent_descriptions_order_and_rank` also render group 3 and assert `assert!(request.contains("Unnamed characters first recorded in the preceding group: c2, c10\n"))`.
- [ ] **8. Pin the bytes.** Run `cargo test --locked --all-features --lib description_context_changes_only_the_first_call`. Inspect the expected golden mismatch. Update only `provisional_first_call.txt` with step 6 for `c2`; keep the two-history comparison and schema. Repeat and run `cargo test --locked --all-features --test extract byte_for_byte`; expect all to pass.
- [ ] **9. Check recorded decisions.** In `tests/collection_extract.rs` add `recent_descriptions_at_the_boundary` using `outlined_book`, `RecordingReplay` and `tap` as in `description_context_ignores_completion`. Use `extract_selection_with_groups` and collect `group.rejected` in its final callback. Use a linked heading at block 0, eight filler paragraphs, “The courier knocked twice.” at 9 (`c1`, name “The courier”), the next sentence at 10, nine fillers and an ending at 20. For the join cases replace filler 1 with “Nell left before sunrise.” and introduce named `c2` after `c1` in the reply. Keep their evidence in separate blocks. Use empty ordinary and reveal replies. Run these four group-2 first replies:

| Current text | Recorded choice | Expected `(key.id, name.text)` at tap 20 |
|---|---|---|
| “The courier gave her name as Nell.” | `c1`, given Nell | `[("p:c1", "Nell")]` |
| “A second courier named Nell arrived.” | `new1`, given Nell | `[("p:c1", "The courier"), ("p:c2", "Nell")]` |
| “The courier was Nell all along.” | `same_as` for `c2` and `c1`, current sentence | `[("p:c2", "Nell")]` |
| Same | Same pair, evidence “The courier knocked twice.” | Both original cards |

Use the full current sentence as character evidence. Assert `assert_eq!(calls.len(), 6)` and the `c1` hint only in `calls[4]`. Compare `(id, name)` slices in ID order with `assert_eq!(after, expected)`; at taps 10 and 19 require the group-1 cards with no merges, including when reread after tap 20. For the accepted join assert `assert_eq!(survivor.merged[0].id, "p:c1")` and exactly one merged key. Require one group-2 rejection only for the earlier quote and none for the other cases.

- [ ] **10. Check independence from completion.** In `description_context_ignores_completion` assert the `c2` hint only at request 4 across its two endings, retaining the full provisional request and cast comparisons. Keep the new merge fixture separate: `omit_story_key` requires empty merged lists.
- [ ] **11. Verify the regression.** Run `cargo test --locked --all-features recent_descriptions`, `cargo test --locked --all-features description_context` and `cargo check --locked --no-default-features --features bundled,extract`; expect success. Temporarily omit the new paragraph and verify the isolated-guide and boundary tests fail on the missing hint. Restore and rerun. Check that only the provisional golden changed.
- [ ] **12. Document the change.** In both docs explain the one-group clue, possible duplicates and wrong joins, unchanged stored cards and potential paid cache misses on replacement. Make no live accuracy claim.
- [ ] **13. Run the gate.** Run `scripts/check-all.sh` and inspect its exit status and log, reporting unavailable advisories separately. Stage only the seven paths above. Verify `git diff --cached --check` and read the staged diff including the golden.
- [ ] **14. Commit** those paths together as `Flag recent unnamed characters in provisional prompts`. Review the whole branch against `main`.

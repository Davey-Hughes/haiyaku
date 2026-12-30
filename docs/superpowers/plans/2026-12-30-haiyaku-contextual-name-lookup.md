# Contextual name lookup implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Recognize a known name from any of its words and give the reader all plausible characters when the match is ambiguous.

**Architecture:** Match against the supplied cast in one text block. Share the existing candidate and word rules with `characters_named`, keeping the new selection policy separate.

**Tech Stack:** Rust, standard library, Cargo integration tests.

**Spec:** [Looking up a name at a tapped word](../specs/2026-12-30-haiyaku-contextual-name-lookup-design.md)

## Global Constraints

- Keep this Rust API available without default features.
- No new dependencies, schema change, model calls, prompt changes or changes to `characters_named`.
- Use only the supplied cast. Keep all corpus material and run artifacts outside the repository.

## Review Focus

- A surname-only alias can win as `Whole` and must still yield possibilities.
- A longer description must not hide a shorter eligible name.
- A punctuation boundary must stop the matcher from joining separate names.
- A multibyte prefix and a trailing Korean particle must leave the byte range exact.
- Two equally long overlapping matches can start at different words; keep both characters.

---

### Task 1: Match names covering a tapped word

**Files:** Add `crates/haiyaku/src/lookup/at.rs`. Modify `crates/haiyaku/src/lookup/mod.rs`, `crates/haiyaku/src/lib.rs`, `crates/haiyaku/tests/lookup.rs`, `README.md` and `docs/status.md`.

**Interfaces:** Consume `Cast`, `Mention`, `NamePart`, `word_spans`, `candidates` and `Candidate::length_in`. Export through `lookup` and the crate root:

```rust
pub struct LocatedMention<'a> {
    pub start: usize,
    pub mention: Mention<'a>,
}
pub enum TapMatches<'a> {
    None,
    Direct(LocatedMention<'a>),
    Possible(Vec<LocatedMention<'a>>),
}
pub fn characters_named_at<'a>(cast: &'a Cast, text: &str, offset: usize) -> TapMatches<'a>;
```

`start..start + mention.len` is the range in `text`. Preserve public type conventions and document byte units. A nonempty `Possible` list has no preferred answer.

- [ ] **1. Write the reader tests** in `tests/lookup.rs`, using the existing `english`, `korean` and `cast_of` helpers. For the assertions below, `direct` checks the variant and returns `(id, range)`, `choices` requires `Possible` and returns the ordered IDs; both call the new API.

```rust
// full_name_from_either_word
for offset in [4, 8] {
    assert_eq!(direct(&english(), "… Ned Marsh", offset), ("ned", 4..13));
}
// surname_choices
assert_eq!(choices(&english(), "Marsh", 0), ["ada", "ned"]);
assert_eq!(choices(&english(), "Ned. Marsh", 5), ["ada", "ned"]);
assert_eq!(choices(&english(), "Marshes", 0), ["ada", "ned"]);
// particle_and_offset
assert_eq!(direct(&korean(), "에이다 모건은", 10), ("ada", 0..16));
for offset in [1, 3, 9, 16, 19, usize::MAX] {
    assert!(matches!(characters_named_at(&korean(), "에이다 모건은", offset), TapMatches::None));
}
```

- [ ] **2. Pin ambiguity and filtering** in the same suite. Use these invented casts and assertions:
  - `before_full_name`: Ada Marsh with a surname-only alias Marsh. `choices("Ned Marsh", 4) == ["ada"]` and `choices("Marsh", 0) == ["ada"]`. Adding Ned Marsh makes the first result direct for Ned.
  - `description_before_selection`: an unlabelled primary “the keeper” and an unlabelled alias “Ned Marsh arrived” yield no description hits; `direct("Ned Marsh arrived", 4)` still returns Ned at `0..9`. Pin the old lookup's longer alias match.
  - `equal_spans`: two characters called Lee Kim and one called Kim Sun. Tap byte 4 in “Lee Kim Sun”; expect all three once, ranges `0..7`, `0..7`, `4..11` in cast order for equal recency. Add a repeated alias to exercise deduplication.
- [ ] **3. Verify red.** Run `cargo test --locked --test lookup --no-default-features --features bundled`. After the expected missing exports, add the interface with an empty result and confirm failing behavioral assertions.
- [ ] **4. Implement the lookup.** In `lookup/mod.rs` share word preparation and recency ordering. In `lookup/at.rs` find the exact word start, bound candidate starts by the longest eligible name, and measure each candidate relative to its own start. Exclude rank-zero names before comparing. Keep only matches spanning the tap. Use `Length` and retain each tied character once, choosing its earliest span then existing candidate order. A surname part or a whole name consisting of just its surname words counts as bare, including family plurals. Preserve tied candidates in stable recency order. Do not index text with an unchecked caller offset.
- [ ] **5. Verify green.** Repeat step 3 and `cargo test --locked --all-features --test lookup`. Expect zero failures. Temporarily restrict starting positions to the tapped word, verify `full_name_from_either_word` fails for the surname, restore and rerun.
- [ ] **6. Document the API** next to `cast_at_block` in `README.md` and in `docs/status.md` beside O33. Explain the choice list, singleton surnames, descriptions, caller-supplied cutoff and the remaining limits of matching every mention.
- [ ] **7. Replay privately** against the saved eight-story run, keeping the same per-block casts and 68,296 word offsets. Compare the 158 selected taps, 72 previous local-only hits and independent sample by direct, possible (right person present or absent) and missing. Inspect new incorrect direct hits and lost correct hits. Verify known full names resolve from both words, ambiguous surnames retain every tied character and no description alone yields a card. Record the results privately.
- [ ] **8. Run `scripts/check-all.sh`** and check the exit status and log, including the advisory check. Review `git diff --check` and the complete branch diff.
- [ ] **9. Commit** the task files by path with `Look up a character from any word of a known name`.

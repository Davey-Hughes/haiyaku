# A hyphen for a name's space, and one middle dot (O34): Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The look-up reads one unspaced hyphen as a space the name holds, and treats U+00B7, U+30FB, U+FF65 and U+2022 as one mark.

**Architecture:** Both changes sit in `crates/haiyaku/src/lookup/mod.rs`. `marks` folds the four dot forms into one. Each text `Word` also records whether the gap before it is a lone hyphen, and `Candidate::length_in` lets that gap pass where the name's own gap holds no mark. The API and every other rule stay as they are.

**Tech Stack:** Rust (toolchain 1.100.0), no new dependencies.

**Spec:** `docs/superpowers/specs/2026-11-29-haiyaku-hyphen-and-dot-design.md` (read it first). Its rule extends `2026-11-28-haiyaku-stop-at-marks-design.md`.

## Global Constraints

- One hyphen (`-`, U+2010 or U+2011) with no white space on either side counts as a space the name holds between two words. A line break is white space. Default-ignorable characters next to the hyphen are ignored.
- The hyphen passes only where the name's gap holds white space and no mark. Where the name holds marks there, the 0.2.1 rule stands.
- U+2022 BULLET joins U+00B7, U+30FB and U+FF65 as one mark. No other dot form joins it.
- A middle dot does not stand for a space the name holds. The en dash, ´ and ＇ are unchanged.
- The public API does not change. The version raise to 0.2.2 is a separate PR, not this plan.
- Tests use invented names, in `tests/lookup.rs`'s style. No corpus or library text goes in the repository.
- Comments say why, never history (CLAUDE.md).

## Review Focus

1. A word hyphenated across a line ("Ned-\nMarsh") must not pass. Task 1's `a_dash_or_a_spaced_hyphen_still_parts_a_name` covers it.
2. A dash written as hyphens ("Ned--Marsh", "Ned - Marsh", "Ned -Marsh", "Ned- Marsh") must not pass. Same test.
3. A hyphen where the name holds a mark ("Mr-Marsh" against "Mr. Marsh") must not pass. Same test.
4. A given name of two words, matched as a label ("Mary-Jane" against given "Mary Jane"), must pass. Task 1's `a_hyphen_alone_stands_for_the_space_a_name_holds` covers it.
5. A Korean list "에이다·모건" must stay parted, as must a dotted text against a spaced name. Task 1's `the_middle_dots_are_one_mark_and_never_a_space` covers both.

---

### Task 1: The hyphen rule and the middle dot fold

**Files:**
- Modify: `crates/haiyaku/src/lookup/mod.rs`
  - `characters_named`'s doc comment, the paragraph "Between two words of a match…" (~69-79)
  - the `Word` construction in `characters_named` (~99-105) and `struct Word` (~120-130)
  - `Candidate::length_in`'s marks check and its comment (~250-255)
  - `marks` (~317-332), plus a new `fn hyphen_alone` beside it
- Test: `crates/haiyaku/tests/lookup.rs`, three new tests after `a_korean_name_stops_at_a_mark_between_its_words` (~532)

**Interfaces:**
- Produces: `fn hyphen_alone(between: &str) -> bool`, private to `lookup`. It is true when `between`, less its default-ignorable characters (`default_ignorable`), is exactly one of `-`, U+2010 or U+2011. `struct Word` gains `hyphen_alone: bool`, set from the same `between` that feeds `marks`.
- The pass rule in `length_in` becomes: a word passes when `some_of(&word.marks, marks)`, or when `marks.is_empty() && word.hyphen_alone`.
- `marks` maps `'\u{30FB}' | '\u{FF65}' | '\u{2022}'` to `'\u{B7}'`.

- [ ] **Step 1: Write the failing tests** in `tests/lookup.rs`, using its existing `english()`, `korean()`, `cast_of`, `introduced`, `name` and `found`:

```rust
#[test]
fn a_hyphen_alone_stands_for_the_space_a_name_holds() {
    let e = english();
    assert_eq!(found(&e, "Ned-Marsh rowed"), [("ned", Whole, "Ned Marsh", 9)]);
    assert_eq!(found(&e, "Ned\u{2010}Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned\u{2011}Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned\u{ad}-Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned-\u{200b}Marsh"), [("ned", Whole, "Ned Marsh", 12)]);
    let mary = cast_of(vec![(1, introduced("mary", name("Mary Jane Holt", Some("Mary Jane"), Some("Holt"))))]);
    assert_eq!(found(&mary, "Mary-Jane came"), [("mary", Given, "Mary Jane Holt", 9)]);
    assert_eq!(found(&mary, "Mary-Jane Holt came"), [("mary", Whole, "Mary Jane Holt", 14)]);
    assert_eq!(found(&korean(), "에이다-모건"), [("ada", Whole, "에이다 모건", 16)]);
}

#[test]
fn a_dash_or_a_spaced_hyphen_still_parts_a_name() {
    let e = english();
    let every_ned = [("ned", Given, "Ned Marsh", 3), ("neddy", Given, "Ned Hale", 3)];
    for text in [
        "Ned--Marsh",
        "Ned - Marsh",
        "Ned -Marsh",
        "Ned- Marsh",
        "Ned-\nMarsh",
        "Ned-\u{2010}Marsh",
        "Ned\u{2013}Marsh",
    ] {
        assert_eq!(found(&e, text), every_ned, "{text:?}");
    }
    assert_eq!(found(&e, "Mr-Marsh"), []);
}

#[test]
fn the_middle_dots_are_one_mark_and_never_a_space() {
    let dotted = cast_of(vec![(1, introduced("mina", name("ミナ・ソラ", Some("ミナ"), Some("ソラ"))))]);
    for (dot, len) in [('\u{30fb}', 15), ('\u{b7}', 14), ('\u{ff65}', 15), ('\u{2022}', 15)] {
        // A letter would join the two words as one and test nothing about the gap.
        assert!(!dot.is_alphanumeric(), "{dot:?}");
        let text = format!("ミナ{dot}ソラ");
        assert_eq!(found(&dotted, &text), [("mina", Whole, "ミナ・ソラ", len)], "{dot:?}");
    }
    assert_eq!(found(&dotted, "ミナ ソラ"), [("mina", Whole, "ミナ・ソラ", 13)]);
    let han = cast_of(vec![(1, introduced("lin", name("林·小雨", Some("小雨"), Some("林"))))]);
    assert_eq!(found(&han, "林\u{2022}小雨"), [("lin", Whole, "林·小雨", 12)]);
    let spaced = cast_of(vec![(1, introduced("mina", name("ミナ ソラ", Some("ミナ"), Some("ソラ"))))]);
    assert_eq!(found(&spaced, "ミナ・ソラ"), [("mina", Given, "ミナ ソラ", 6)]);
    assert_eq!(found(&spaced, "ミナ\u{2022}ソラ"), [("mina", Given, "ミナ ソラ", 6)]);
    assert_eq!(found(&korean(), "에이다·모건"), [("ada", Given, "에이다 모건", 9)]);
}
```

If an expected value turns out wrong for a reason in the fixture rather than in the rule (for example, a fallback answers with a different part), do not change it silently. Report the actual value and why.

- [ ] **Step 2: Run them and see them fail**

Run: `cargo test -p haiyaku --test lookup -- a_hyphen_alone a_dash_or the_middle_dots`
Expected: `a_hyphen_alone_stands_for_the_space_a_name_holds` and `the_middle_dots_are_one_mark_and_never_a_space` FAIL. `a_dash_or_a_spaced_hyphen_still_parts_a_name` already passes, since it holds what 0.2.1 does; say so in the report.

- [ ] **Step 3: Implement** `hyphen_alone`, the `Word.hyphen_alone` field, the pass rule in `length_in` and the dot fold in `marks`, as the Interfaces block says. Rewrite `characters_named`'s doc paragraph and the comment in `length_in` to state the whole rule as it now is: the lone unspaced hyphen and where it passes, the four dot forms as one mark, and that a middle dot never stands for a space (a Korean list writes one between two names). `marks`'s doc names the dot forms.

- [ ] **Step 4: Run the crate's tests**

Run: `cargo test -p haiyaku --all-features`
Expected: all pass. Any other test that changes outcome is a finding: stop and report it, and don't edit its assertions.

- [ ] **Step 5: Prove the tests against their defect.** Revert each half of Step 3 by hand in turn (the `hyphen_alone` pass in `length_in`, then the dot fold in `marks`). Each time, run the three tests and record which assertion fails. Restore the code, then check that `git status --porcelain` shows only the two intended files.

- [ ] **Step 6: Commit**

```bash
git add crates/haiyaku/src/lookup/mod.rs crates/haiyaku/tests/lookup.rs
git commit -m "Read one unspaced hyphen as the space a name holds, and the four middle dot forms as one mark (O34)"
```

### Task 2: Close O34 and record the scan

**Files:**
- Modify: `docs/status.md`: O34's bullet under Open (~389), the Decided list (after the stop at marks bullet, ~146-148), and Next (~165-170)
- Modify: `docs/notes.md`: a new section at the top, under `# Notes` (sections are newest first)

**Interfaces:**
- Consumes: the rule as Task 1's doc comment states it, and the figures in the scan's local summary files (never cite their path in a committed file).

- [ ] **Step 1: status.md.**
  - O34 becomes "Closed: …", in the shape of O25's closed bullet. It says what the look-up now does, and that a middle dot does not stand for a space: Korean writes one between list items, and no book in the library writes a dotted name with a space too. Reopen it when one does.
  - Add one Decided bullet linking the new design.
  - Replace Next item 1 (the stale "Tag v0.2.1") with: release 0.2.2 (a version PR, then the owner tags, as releasing.md says). Then taiyaku takes it in its own lane, and its stutter test's two marks go back to the whole name.
  - Grep the bare "O34" across docs/ and crates/, and read every hit.

- [ ] **Step 2: notes.md.** Add a section "## Library scan for O34, 2026-11-29: 627 EPUBs". Give each signal's books affected out of 627, read off the summary files and not from this plan:
  - hyphen beside space
  - dot beside space
  - Korean list dots
  - "--" and " - " as dashes
  - en dash between capitalised words
  - ´ and ＇
  - the language mix
  - the Harry Potter cast counts (EN 181 and KO 180 multi-word names)

  Name only public-domain works and real people, in these forms: Monte Cristo/Monte-Cristo, Andre-Louis, Louis-Philippe, Scott-Moncrieff, Fitz-Jarndyce, New-York, Jean-Paul (Marat, Sartre) beside Jean Paul (the writer), Boswell–Malone, June–July. Describe the Chinese Harry Potter's dots by code point and book number only, with no Chinese text. Say the scan read the books only and that its outputs stay local.

- [ ] **Step 3: Gate**

Run, from the worktree: `scripts/check-all.sh >| <log> 2>&1; echo "exit=$?" >> <log>`
Expected: `exit=0`. Quote the log's last lines.

- [ ] **Step 4: Commit**

```bash
git add docs/status.md docs/notes.md
git commit -m "Close O34: a lone hyphen stands for a name's space, the dot forms are one mark, a middle dot never a space; the library scan behind it"
```

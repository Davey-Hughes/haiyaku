# A look-up that stops at a mark between a name's words: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `characters_named` reads a name of two words or more across white
space and the marks the name itself holds between those words, and stops at
any other mark (O25).

**Architecture:** the look-up already splits the text and each candidate
name into words and compares them word by word in `Candidate::length_in`.
Each text word and each candidate gap gains its marks, normalised by one
function, and `length_in` refuses a match whose text holds marks between
two of its words that are not the name's. Nothing outside
`crates/haiyaku/src/lookup/mod.rs` changes in code.

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), no new
dependency.

**Spec:** `docs/superpowers/specs/2026-11-28-haiyaku-stop-at-marks-design.md`

**After review:** the review fixes replaced Step 3's comparison (the text's
marks may be some of the name's, in the name's order) and its list of the
characters dropped (every default-ignorable character), and Step 5's
wording, so that the design states the rule as built. The steps below are as
planned.

## Global Constraints

- The public API keeps its shape: `characters_named(cast: &Cast, text: &str) -> Vec<Mention>`, `Mention` and `NamePart` as they are.
- `rust-version` is 1.91: use no std API newer than that (CI checks it).
- rustfmt's width is 120 (`rustfmt.toml`).
- A comment says why, never the defect's history (`CLAUDE.md`, "Comments").
- Fixtures are invented names. No corpus text, no model run.
- Run cargo in the worktree with its own `target/`: if `CARGO_TARGET_DIR` is set in the environment, unset it for these commands.
- Do not push or open a PR; the controller does both.

## Review Focus

1. A no-break space, a line break or a zero-width space between a name's words: the name matches (Task 1, `white_space_of_any_kind_and_characters_that_print_nothing_are_no_mark`).
2. A name of three words with a mark in one gap only ("J, R. Reed"): no match by that name (Task 1, `initials_keep_their_full_stops`).
3. The name's own mark in another typographic form (curly against straight apostrophe, U+2011 against `-`, curly against straight double quotes): the name matches (Task 1, the existing `a_name_with_an_apostrophe_is_two_words` and the new `a_hyphen_or_a_quotation_mark_the_name_holds_matches_in_any_of_its_forms`).
4. A mark after a name's last word or before its first ("Ned Marsh. Then", "“Ada,” she said"): unchanged, since the rule is about the gaps inside a match (Task 1, the guard in `a_name_stops_at_a_mark_between_its_words`, and the existing `punctuation_before_the_name_is_passed_over`).
5. A multi-byte mark or space inside a match ("Mr.\u{a0}Marsh"): `Mention::len` covers the whole match and ends on a character boundary (Task 1, the length asserted in the white-space test).

---

### Task 1: The stop at a mark

**Files:**
- Modify: `crates/haiyaku/src/lookup/mod.rs` (`characters_named` :83 and its doc comment above it; `struct Word`; `struct Candidate`; `candidates`; `words_of`; `too_common_alone`; `Candidate::length_in`)
- Modify: `docs/status.md` (O25 under Open; Next; Decided)
- Test: `crates/haiyaku/tests/lookup.rs` (new tests after `a_family_by_the_plural_of_a_surname_of_two_words`)

**Interfaces:**
- Consumes: `crate::words::word_spans`, unchanged.
- Produces: nothing public. Private to `lookup/mod.rs`: `fn marks(between: &str) -> String`; `Word::marks: String`; `Candidate::marks: Vec<String>`.

- [ ] **Step 1: Write the failing tests** in `crates/haiyaku/tests/lookup.rs`, using its `english()`, `korean()`, `cast_of`, `found`, `name`, `titled` and `introduced`:

```rust
#[test]
fn a_name_stops_at_a_mark_between_its_words() {
    let e = english();
    let every_ned = [("ned", Given, "Ned Marsh", 3), ("neddy", Given, "Ned Hale", 3)];
    for text in [
        "Ned. Marsh is waiting",
        "Ned, Marsh",
        "Ned; Marsh",
        "Ned: Marsh",
        "Ned! Marsh",
        "Ned? Marsh",
        "Ned,\u{201d} Marsh",
        "Ned\u{2019} Marsh",
        "Ned' Marsh",
        "Ned\u{2014}Marsh",
        "Ned\u{2026} Marsh",
        "Ned) Marsh",
        "Ned (Marsh",
        "Ned.\nMarsh",
    ] {
        assert_eq!(found(&e, text), every_ned, "{text:?}");
    }
    assert_eq!(found(&e, "Ned Marsh. Then"), [("ned", Whole, "Ned Marsh", 9)]);
}

#[test]
fn white_space_of_any_kind_and_characters_that_print_nothing_are_no_mark() {
    let e = english();
    assert_eq!(found(&e, "Ned\nMarsh"), [("ned", Whole, "Ned Marsh", 9)]);
    assert_eq!(found(&e, "Ned\u{a0}Marsh"), [("ned", Whole, "Ned Marsh", 10)]);
    assert_eq!(found(&e, "Ned\u{200b} Marsh"), [("ned", Whole, "Ned Marsh", 12)]);
    assert_eq!(found(&e, "Mr.\u{a0}Marsh"), [("ned", Whole, "Mr. Marsh", 10)]);
}

#[test]
fn a_title_keeps_its_full_stop_and_may_go_without_it() {
    let e = english();
    assert_eq!(found(&e, "Mr Marsh rowed out."), [("ned", Whole, "Mr. Marsh", 8)]);
    assert_eq!(found(&e, "Mr, Marsh"), []);
    let without = cast_of(vec![(1, introduced("ned", titled("Mr", Some(Sex::Male), name("Mr Marsh", None, Some("Marsh")))))]);
    assert_eq!(found(&without, "Mr Marsh"), [("ned", Whole, "Mr Marsh", 8)]);
    assert_eq!(found(&without, "Mr. Marsh"), []);
}

#[test]
fn initials_keep_their_full_stops() {
    let cast = cast_of(vec![(1, introduced("reed", name("J. R. Reed", None, Some("Reed"))))]);
    assert_eq!(found(&cast, "J. R. Reed came"), [("reed", Whole, "J. R. Reed", 10)]);
    assert_eq!(found(&cast, "J.R. Reed came"), [("reed", Whole, "J. R. Reed", 9)]);
    assert_eq!(found(&cast, "J R Reed came"), [("reed", Whole, "J. R. Reed", 8)]);
    assert_eq!(found(&cast, "J, R. Reed"), []);
}

#[test]
fn a_hyphen_or_a_quotation_mark_the_name_holds_matches_in_any_of_its_forms() {
    let mary = cast_of(vec![(1, introduced("mary", name("Mary-Jane Holt", Some("Mary-Jane"), Some("Holt"))))]);
    assert_eq!(found(&mary, "Mary\u{2011}Jane came"), [("mary", Given, "Mary-Jane Holt", 11)]);
    assert_eq!(found(&mary, "Mary Jane came"), [("mary", Given, "Mary-Jane Holt", 9)]);
    assert_eq!(found(&mary, "Mary\u{2014}Jane came"), []);
    let hook = cast_of(vec![(1, introduced("hook", name("Ned \u{201c}Hook\u{201d} Hale", Some("Ned"), Some("Hale"))))]);
    assert_eq!(found(&hook, "Ned \"Hook\" Hale"), [("hook", Whole, "Ned \u{201c}Hook\u{201d} Hale", 15)]);
}

#[test]
fn a_surname_of_two_words_stops_at_a_mark_between_them() {
    let cast = cast_of(vec![(1, introduced("fay", name("Morgan Le Fay", Some("Morgan"), Some("Le Fay"))))]);
    assert_eq!(found(&cast, "Le Fay sang"), [("fay", Surname, "Morgan Le Fay", 6)]);
    assert_eq!(found(&cast, "Le. Fay sang"), []);
}

#[test]
fn a_korean_name_stops_at_a_mark_between_its_words() {
    let k = korean();
    assert_eq!(found(&k, "네드. 모건이 왔다"), [("ned", Given, "네드 모건", 6)]);
    assert_eq!(found(&k, "에이다, 모건"), [("ada", Given, "에이다 모건", 9)]);
}
```

rustfmt may rewrap these; run `cargo fmt --all` before committing.

- [ ] **Step 2: Run them and see the right ones fail**

Run: `cargo test -p haiyaku --all-features --test lookup`
Expected: six of the new tests FAIL, each on a text that today reads across a mark (it returns the longer name):
`a_name_stops_at_a_mark_between_its_words`, `a_title_keeps_its_full_stop_and_may_go_without_it` (at "Mr, Marsh"),
`initials_keep_their_full_stops` (at "J, R. Reed"), `a_hyphen_or_a_quotation_mark_the_name_holds_matches_in_any_of_its_forms`
(at the em dash), `a_surname_of_two_words_stops_at_a_mark_between_them`, `a_korean_name_stops_at_a_mark_between_its_words`.
`white_space_of_any_kind_and_characters_that_print_nothing_are_no_mark` PASSES already; it holds what must not change.
Every older test passes.

- [ ] **Step 3: Implement the stop in `crates/haiyaku/src/lookup/mod.rs`**

- `fn marks(between: &str) -> String`: the characters of `between` that are marks, each in one form. Drop every character for which `char::is_whitespace` holds and the characters that print nothing: U+00AD, U+200B, U+200C, U+200D, U+2060, U+FEFF. Map U+2018 and U+2019 to `'`, U+201C and U+201D to `"`, U+2010 and U+2011 to `-`. Keep every other character as it is.
- `Word::marks`: `marks` of the text between the end of the previous word and the start of this one; empty for the first word. Filled in `characters_named`, where the words come from `word_spans`.
- `Candidate::marks`: one entry per gap between the candidate's words (`written.len() - 1` entries), `marks` of the name's text between those words. `words_of` gives them with the words, from `word_spans(&name.text)` over the same run it already finds; a label matched as its own word (the run-on branch) is one word and has none. `too_common_alone`, the other caller of `words_of`, ignores them.
- `Candidate::length_in`: besides comparing the words before the last, refuse the match when any text word after the first, up to and including the last, has marks that are neither empty nor equal to the candidate's marks for that gap. The last word's rules in `ends_in` (run-on, particles, case, a family's plural) are untouched.

- [ ] **Step 4: Run the look-up tests and see them pass**

Run: `cargo test -p haiyaku --all-features --test lookup`
Expected: every test passes, `a_name_with_an_apostrophe_is_two_words` (curly against straight apostrophe) and `a_title_tapped_with_the_name_matches_as_a_whole` among them.

- [ ] **Step 5: State the rule in the doc comment of `characters_named`**

After the paragraph that begins "A name of n words matches when the text's first n - 1 words are its first n - 1", add one paragraph saying: between two words of a match the text may hold white space and nothing else, or the marks the name holds between those words; any other character there (a full stop, a comma, a closing quotation mark, a dash) ends the match before the next word, and the longest match that ends earlier is the answer. Name the forms counted as one mark and the characters that print nothing, as in the design's "How the marks are compared". Say why in a clause: a sentence's end must not join two names, while "Mr. Marsh" and "O'Dell" carry their own marks.

- [ ] **Step 6: Commit**

```bash
cargo fmt --all
git add crates/haiyaku/src/lookup/mod.rs crates/haiyaku/tests/lookup.rs
git commit -m "Stop a name look-up at a mark the name does not hold between its words (O25)"
```

- [ ] **Step 7: Update `docs/status.md`**

- O25 under Open: replace the entry with `- O25: Closed:` and two or three lines saying the look-up reads a name of two words or more across white space and the marks the name holds between those words, and stops at any other mark, linking [the design](superpowers/specs/2026-11-28-haiyaku-stop-at-marks-design.md); taiyaku's known-wrong test changes in taiyaku's own lane once it takes the release.
- Next: replace item 1 with the 0.2.1 release, the first from CI: a PR that raises the version, then the tag, as [releasing.md](releasing.md) says; then taiyaku takes it in its own lane (the bump, its known-wrong test turned into one of the right answer, and the comma case added).
- Decided: one line, after the line on the look-up's other rules if there is one, else at the end of the list: a look-up reads a name across white space and the name's own marks and stops at any other mark, with the design's link.
- Keep the file's wrapping (about 76 columns) and its plain style.

- [ ] **Step 8: Run the whole gate**

Run: `scripts/check-all.sh > "$LOG" 2>&1; echo "exit=$?" >> "$LOG"` with `LOG` in the session scratchpad, then read the last 30 lines of the log.
Expected: `exit=0`. `cargo deny` needs the network; if only that step fails for want of it, report it as such.

- [ ] **Step 9: Commit**

```bash
git add docs/status.md
git commit -m "Close O25 in the status page"
```

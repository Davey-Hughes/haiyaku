# First personal label implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Keep a given name or surname first supplied on a return under the same displayed text.

**Architecture:** Resolve the character before considering the upgrade. Let a qualifying duplicate reach the existing evidence, ownership and `Named` path. Use the existing fold and reader.

**Tech stack:** Rust, Cargo, SQLite and recorded replies.

**Spec:** [The first personal label on a displayed name](../specs/2027-01-01-haiyaku-first-personal-label-design.md)

## Global constraints

- Keep the prompts, reply format, lookup rules and storage unchanged.
- Use invented text. Earlier casts stay unchanged.

## Review focus

1. A reply may supply the displayed text as an alias.
2. A partial word, a case variant or an absent name must not trigger an upgrade.
3. An existing title must survive a missing title; a conflict must keep the old name.
4. A full name may already belong to another person.
5. A higher rank can change which ID survives a later merge.

---

### Task 1: Record the first personal label at the current cutoff

**Files:** `crates/haiyaku/src/extract/{check,roster}.rs`, `crates/haiyaku/tests/{check,collection_extract}.rs`, `docs/status.md`.

**Interfaces:** `Checker::character` uses `Roster::shown_name(&self, id: &str) -> Option<&Name>` to inspect the survivor's displayed name. Keep `Roster::carries` and the public API unchanged.

- [ ] In `tests/check.rs`, add `first_personal_label` cases beside `named_upgrades_a_description`. Introduce `Mrs Alder` without personal labels. Return with surname `Alder` as primary or alias. Check `Appeared` and one `Named` on `c1` with current evidence, retained title and title sex, no duplicate alias, and no further name event on repetition or omission. Cover a given name too.
- [ ] Check the same prefix with missing evidence for the name, `Tone` in `Stone`, changed case, conflicting title, an already labelled display and a stored alias different from the display. Keep independently grounded sightings. Test a claimed full name held elsewhere and a later merge where the upgraded card outranks an older description.
- [ ] In `tests/collection_extract.rs`, replay two groups of an invented `outlined_book`. Assert a surname tap misses at block 19 and gives `Possible` for the same card at 20. Check block 19 again after replacement from cache.
- [ ] Run `cargo test --locked --offline --no-fail-fast --test check --test collection_extract first_personal_label`. Confirm the missing `Named` and lookup failure on the old checker.
- [ ] Add the roster accessor using the existing root lookup. At the duplicate guard in `Checker::character`, admit only exact displayed text moving from rank zero to a positive rank after tidying. Check personal parts against word boundaries, retain compatible title fields and preserve ordinary duplicate handling otherwise.
- [ ] Run the focused tests again. Reapply the old unconditional skip by hand, verify the regressions fail, restore the change and verify they pass.
- [ ] Update `docs/status.md` with the cutoff and re-extraction limits. Run `cargo test --locked --offline` and `scripts/check-all.sh`; require both to exit zero.
- [ ] Commit the listed files with subject `Keep the first personal label on a repeated displayed name`.

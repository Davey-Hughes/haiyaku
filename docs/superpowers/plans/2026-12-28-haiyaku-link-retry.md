# Link retry implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give a character one extra chance to link on fresh evidence after the model chooses none.

**Architecture:** Visit a later character's events by chapter. Run the usual name calls first, then consider an evidence call only in a chapter with no ordinary call. Both paths use the same prompt, cache, validation, reporting and link construction.

**Tech Stack:** Rust, the existing replay backend and Cargo integration tests.

**Spec:** [One more chance to link a character](../specs/2026-12-28-haiyaku-link-retry-design.md)

## Global Constraints

- At most one extra call per later character, only after `Verdict::NoneChosen`.
- Keep the public API, schema, prompt format, `QUOTES` limit of 12 and `MIN_QUOTE_WEIGHT`.
- Use invented fixtures. No paid calls.

## Review Focus

1. Repeated, name-only or too-short quotes must leave the retry available.
2. No prompt or link can expose the next chapter.
3. A normal call in the same chapter preserves the retry for later evidence.
4. Newly conflicting names must exclude a previously offered candidate.
5. A cached retry must produce the same link and report without calling the backend.

---

### Task 1: Retry at the first qualifying chapter

**Files:** `crates/haiyaku/src/link/run.rs` (call scheduling and checks), `crates/haiyaku/tests/link.rs` (fixtures and assertions), `README.md` and `docs/status.md` (cost, scope and limitations).

**Interfaces:** Keep `link_order`, `link_character` and `Call` signatures. Extract the name removal and weight check from `verdict` for use in scheduling. Use `Later::quotes_to`, `names_it` and `weigh` to decide whether a fresh event and previously listed candidates qualify.

- [ ] In `tests/link.rs`, add `retry_on_fresh_evidence`: after an abstention in chapter 1, skip a repeat, a name and a short quote in chapter 2. Check `assert_eq!(chapters, [1, 3])`, the chapter 3 evidence position, absence of chapter 4 text and separate then joined keys in `fold_series`. Replay with an empty backend and assert identical results from cache.
- [ ] Test that two abstentions spend the retry, a later new candidate still gets its ordinary call, and a rejected choice alone earns no retry. Check that fresh evidence and a new candidate together in chapter 2 give `assert_eq!(chapters, [1, 2, 3])` after two abstentions, with the last call using only still eligible candidates. Cover the case when all candidates conflict.
- [ ] Run `cargo test --locked --test link` and verify the new retry assertions fail on the old scheduler.
- [ ] In `run.rs`, group events by chapter and track the last ordinary verdict and whether the extra call was spent per character. Skip empty candidate sets. Recheck listed candidates in cast order with names available by the chapter. Select the first fresh qualifying quote still in the bounded prompt. Use the last abstention's name and the evidence event's chapter and position for the retry. Stop at the first valid link.
- [ ] Update existing abstention and quote-window tests for the extra call, retaining the original first-call assertions. Run `cargo test --locked --test link` and expect all tests to pass. Disable the retry locally, verify the regression test fails, and restore it.
- [ ] Update the `link` instructions and O21, distinguishing tested behavior from any unmeasured change in model decisions. Run `scripts/check-all.sh` and `git diff --check`; record any unavailable tools (O5).
- [ ] Commit the code, tests and documentation by path. Review the full diff against `origin/main`.

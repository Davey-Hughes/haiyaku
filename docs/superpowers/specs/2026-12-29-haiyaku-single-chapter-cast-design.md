# A cast while reading a single-chapter story

O37, 2026-12-29. This changes the [collection design](2026-12-28-haiyaku-collections-design.md)
for precise taps in stories with one chapter. A reader should be able to
ask who someone is partway through a short story. In the
[collection check](../../notes.md#collection-extraction-chiangs-exhalation-2026-12-28),
eight of nine stories had no local cast at any tap.

## Approaches

1. Filter the finished chapter's events by evidence position. Cheap, but
   even a complete quote can support only part of the accompanying note.
   In one story a note based on block 114 gave away a development in block
   140. Waiting for the full name and the end of the quote still exposed it.
2. Show earlier passages containing the same words. This could help a
   reader remember a name, but gives no character or relationship data,
   and the same words can refer to different people.
3. **Extract successive groups of blocks, then use the ordinary log for
   the finished story.** We chose this for single-chapter collection
   stories. It keeps unread text out of the calls supplying the tap and
   leaves the completed cast and series linking on their present footing.
   The cost is extra calls and a wait of up to ten blocks for new facts.

The first trial used 23 blocks per group and the normal two-chapter
recency rule. One character got a second identity when named later. With
ten blocks and the entire story's roster so far, that character kept one
identity. The development in block 140 first appeared at block 150.
The model overstated the strength of that relationship. Controlling what
the model sees cannot guarantee correct interpretation or prevent a guess.

The ten-block trial on one 264-block story cost an estimated $0.86 for
52 extra calls, on top of $0.21 for the ordinary two. Across the reviewed
collection the eight single-chapter stories add 292 calls to the original
36, for 328 in all. Applying the same rule to every chapter would take
494 calls. This is the reason for limiting the change to stories with
one chapter. No opt-in flag, change to standalone extraction, reader UI
or release is part of O37.

## What a tap can show

Count blocks from zero at the start of the story, in the physical reading
order of its reviewed range. Keep counting across document boundaries.
At block `b`, `cast_at_block` can use the first `b / 10` complete groups
of ten, using integer division. A tap says nothing about how much of its
own block the reader has read. For example, in a 24-block story:

| Tap | Local information available |
| --- | --- |
| 0 through 9 | None |
| 10 through 19 | Blocks 0 through 9 |
| 20 through 23 | Blocks 0 through 19 |
| After finishing, e.g. `show --at 1` | Ordinary chapter log |

The last block is still a tap. A tap in a later story belongs to that
story. Returning to an earlier passage gives the earlier answer regardless
of reading history. Gaps, excluded text, invalid positions, mismatched block
versions and unextracted stories retain their existing behaviour.

Only a precise collection tap gains this information. `story_at` still
counts finished chapters, so `finished` remains zero here. Document-only
lookups and chapter-based APIs keep the finished-chapter rule. In series
scope, fold earlier members and the links already due in the chosen order
as today. Fold the local provisional events separately from the current
story's completed events. No link involving the current member takes effect
until its chapter is finished. An earlier member always contributes its
ordinary log. Keep the whole lookup in one SQLite read snapshot.

## Extracting a story

Use the number of kept chapters in the resolved selection. For a story
with one chapter of `N` blocks, run the existing whole-chapter extraction
once, then run a separate extraction for each group of ten with an
exclusive end **strictly less than** `N`. There is no tap that could use
the last group if it ends at the story boundary. Thus 10 blocks need two
calls in all, 11 and 20 need four, and 21 need six. Stories with several
chapters take the existing path. Use a common checked calculation based on
the actual indexed blocks in the range, independent of character count.

For each eligible story:

1. Start a fresh provisional roster. Give each group its own one-based
   number for the two extraction passes. Pass only those ten blocks, with
   their physical positions, an empty title and the roster built so far.
   No completed log, future heading, later text or other story enters a
   provisional prompt. Keep the existing prompts and reply checks.
2. List all surviving provisional characters and their known relations in
   both passes. Use the same listing when resolving references in the
   checker. The second pass sees the first pass's accepted changes. Keep
   the ordinary roster selection unchanged for ordinary calls.
3. Keep each group's accepted events in order, including introductions,
   aliases, changes of identity and overturned relations. A group's
   events become visible together at its exclusive end. Evidence positions
   still say where a quote starts. Never use an event's position to make
   it visible earlier.
4. Keep the existing retry and cache rules. Separate provisional cache and
   rejection records by story, extraction format, group size, group number
   and pass, retaining the existing request identity checks. Ordinary
   cache keys and rejection records stay usable. Report failures with
   story id, group range and pass. On failure keep the last committed
   version of this story and any earlier commits. A rerun may use the cache.

Keep the order deterministic for recorded replies: selection order, then
ordinary calls for the story, then the groups in order, two passes each.
Commit the story only when both extractions have succeeded. A group with
no accepted events counts as complete.

## What survives completion

The reader gets provisional characters, including their current names,
relations and supporting quotes. After folding the visible groups, omit
aliases with `Name::rank() == 0` from **local provisional characters**
before returning the cast. Leave their primary names and all earlier
members alone. Keep the aliases internally for extraction and merges.
This removes descriptions that referred to several people in the trial.
It also loses some useful matches: on the trial story the filtered result
matched 171 of 241 word starts at the same length as the completed cast,
down from 183. These are lookup comparisons, not graded identities.

At completion use the full chapter result as it stands. All 12 completed
characters matched entries among the 21 provisional ones in the trial.
The other nine were descriptions. Keeping all nine restored just one
lost lookup; several were bystanders or duplicates. Do not reconcile the
two sets of ids, carry descriptions forward or add provisional facts to
the finished story. A card or a relationship may change at completion.

## Library and storage decisions

These are proposed implementation choices. Keep the public `Tap`,
`StoryAt`, `Cast`, `BookLog` and `cast_at_block` signatures. Return
provisional events folded as chapter **1** of the real story, so internal
group numbers never appear as chapters on a card. Give provisional entity
ids a separate namespace within the story, including both ends of every
reference and merged ids. Reject collisions with the completed log.
Callers must resolve a fresh cast at each cutoff and cannot follow an id
from a provisional cast into a finished one.

Keep the existing `characters_named` ordering. If two local characters
match equally well, both were last seen in chapter 1, so cast order
breaks the tie. Someone mentioned in a more recent group gets no extra
priority. This keeps group numbers out of the public cast and gives the
same ordering rule to callers that do their own lookups.

Add schema version 4. Store optional provisional data under the existing
story key in separate SQLite tables in `main`. Keep the format version,
group size, ordered group records and their ordered typed events, including
physical evidence positions, names, relation notes and quotes. Derive the
cutoffs from the validated layout and group number. No extra book, chapter,
series member or block numbering version is created. `read_book`, ordinary
event reads, `show`, HTML output and linking continue to see the ordinary log.

An absent provisional record means the original chapter cutoff, including
for existing version 3 libraries and older imports. Never infer provisional
events from an old log. If a record is present, validate the format, single
chapter, expected number and order of groups, evidence inside each group,
event order, event bodies and previously introduced entity references.
Reject incomplete, inconsistent or orphaned data. Read and validate the
story layout and data together; malformed input must never widen a cutoff.
As with ordinary logs, the producer is trusted for the meaning of a quote.
Keep reads, validation and transport available with `extract`, `cli` and
`collections` disabled. No EPUB or model is needed for a lookup.

Write both results in the same immediate transaction as the existing
layout check. Preserve preflight skips and the concurrent writer recheck.
An existing compatible story without provisional data stays skipped until
explicitly refreshed with `--replace`. A new extraction supplies the entire
replacement. Public `write_story` without provisional data and imports
without it preserve existing groups for an identical ordinary log; a
changed ordinary log drops stale groups. Incoming groups replace the set
atomically, even when the ordinary log is identical. Preserve the existing
log equality rule for invalidating links: changing groups alone does not
invalidate a link.

Collection and series sidecars carry the provisional data for exactly the
story logs they include. Validate it on export and import. Keep existing
identity, range, membership, rollback and unrelated-story protections.
Migrate older sidecars on a copy as today. Older readers may refuse a new
schema, so document the reader upgrade requirement before distribution.

## Estimates and progress

Show the total estimated calls in `collection --check` and report the
extra calls separately. Before backend setup, `extract --collection`
reports the estimate for ready selections only, excluding preflight skips.
State that retries and cache hits can change it. Preserve the no-backend
path when all stories are skipped.

Use `Report::estimated_calls` for the total and provide a selection-level
estimate using the open EPUB for each resolved story. `ResolvedStory`
alone lacks the intervening documents' block counts. Retain its existing
method as a documented chapter-only estimate and deprecate it in favour
of the selection method. Keep the existing `Progress` enum and chapter
statistics for the ordinary log. Provide an additive callback for group
progress, used by the CLI, with story id, group number, block range,
elapsed time, cost when known and accepted/rejected counts. Keep
`extract_selection` as a wrapper. Do not label a story complete until
the transaction commits.

Exact SQL columns, Rust helper signatures, progress wording, cache paths
and indexing are left to the builder. Document the new default cost,
cutoff, compatibility and refresh behaviour in the README and update
`docs/status.md` with the implementation.

## How to check it

- Use invented fixtures and recorded replies. Check the call counts at
  1, 9, 10, 11, 19, 20 and 21 blocks, a partial first document, an empty
  document, and a group crossing into another document. Check skipped,
  multi-chapter and standalone extraction.
- Make two stories with identical early text and different endings. With
  the same early replies, compare provisional requests and casts up to
  the split. Include a late name, an alias, a reveal, a reversal, and a
  completed note that spoils an earlier quote. Check every tap, the last
  block, the finished cast and a return to an earlier block.
- Check a character named after more than two groups, rank-zero alias
  filtering, empty groups, id collisions and a series with a future
  link. Earlier members and their aliases must survive unchanged. For two
  local characters sharing a surname, check cast order even when the
  second character appeared in a more recent group.
- Exercise failure in each pass, cached resume, concurrent replacement,
  skip, refresh, unchanged-log link retention, migration, collection and
  series round trips, malformed groups, temporary table shadows and
  rollback. Check CLI estimates, progress and the ordinary chapter log.
- Run the repository gate, including the reader-only feature build.
  No fresh paid extraction or corpus fixture is required.

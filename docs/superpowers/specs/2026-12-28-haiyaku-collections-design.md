# Several stories in one EPUB

Design and library editing amendment approved 2026-12-28.

A reader can open any play in a collected edition first. A tap in *The
Tempest* must never bring up the Antonio from *The Merchant of Venice*.
But someone reading *Henry IV, Part 2* after Part 1 can choose to bring
Part 1's cast along, just as they can with a series in separate files.

The owner chose independent casts, continuity through series and automatic
suggestions with manual corrections. Library callers such as taiyaku must
be able to inspect and edit those suggestions through haiyaku's Rust API.

## Approaches

1. Infer the stories and extract them straight away. This saves a review,
   but a novel in three parts can look like three stories. A mistake costs
   model calls and can expose another story's cast.
2. Ask the owner to list every story and chapter. This gives control even
   with poor navigation, at the cost of entering hundreds of boundaries
   for a book of fables.
3. **Chosen: propose a division and let the owner edit it.** Use the EPUB
   to do the repetitive work. Show uncertainty before extraction and keep
   the reviewed division so a rerun makes the same choices.

## Editing through the library

The same draft serves a Rust application and the CLI. The application
owns the interface, storage and any HTTP endpoints. Haiyaku owns detection,
editing rules and validation. A caller can complete the following workflow
in memory, without launching a process, parsing command output, constructing
TOML or writing a temporary file.

1. Open the EPUB once and ask for a proposed draft. Inspect the nested
   outline, stable entry ids, proposed story and chapter ranges, excluded
   material and reasons for warnings. Ask for numbered blocks and headings
   around a target to help the reader choose a better boundary.
2. Apply edits by id: accept or exclude a suggestion, rename, insert,
   remove, split or join stories and chapters, move a boundary or correct
   their order. For example, taiyaku can show the broken scene link,
   let its user pick a paragraph and give haiyaku the new start position.
   No second detection pass is needed. Preserve unaffected ids and edits.
   Splitting retains the first id and assigns a new one to the second
   part; joining adjacent entries keeps the first id.
3. Recheck the draft against the opened EPUB. Return structured issues
   with a stable kind, severity, affected entry id and location where
   known, plus the outline, sizes and estimated calls. A rejected edit
   such as a reference to a missing entry leaves the draft untouched.
   Allow incomplete drafts between edits and report their outstanding
   problems. Only a validated selection can be passed to extraction.
4. Save an unfinished draft or a reviewed one with `Draft::to_toml`.
   The caller can keep the versioned TOML in its own database or write
   it to a file for the CLI. `Editor::resume` verifies the EPUB, versions
   and ids while reopening the saved choices. It keeps prior issue
   explanations; `Editor::check` recomputes the active diagnostics from
   the saved boundaries. Reopening a draft never redetects over a
   correction.

The proposed Cargo feature `collections` enables this workflow with
`default-features = false`. Share the EPUB reader between `collections`
and `extract`. Keep model backends behind `extract` and command parsing
behind `cli`. The CLI enables collection editing and adapts paths and
terminal output to these library operations. An application with `extract`
and `collections` can pass the validated selection directly to library
extraction. Database compatibility checks against completed stories must
also be callable before extraction, separately from draft checks that
need no database. Editing alone never modifies a stored log or calls a
model. Existing readers that enable neither feature keep their current
dependency footprint.

Taiyaku would opt into `collections` to use this API. Its editing screens,
server routes and draft storage are separate work in taiyaku.

## What the editions tell us

In the Arden *Complete Works*, all 37 plays have distinct starts. The
navigation has 1,012 entries; today's whole-document reader keeps 103.
*Hamlet* has five acts and twenty scenes, yet `extract` lists just
*Hamlet*, *ACT III* and *SCENE VI* for it. One scene link in *Romeo and
Juliet* points to a missing anchor. Even good navigation needs checking.

*Exhalation* lists the nine stories alongside front matter and notes.
The Heirloom *Sherlock Holmes* groups entries under four volumes, with
chapters and stories at the same depth. Aesop has 284 fables in one
document. Borges's *Collected Fictions* offers just “Start”. Neither a
fixed depth nor a file boundary reliably identifies a story.

## Preparing a collection

Keep `extract book.epub` and `extract book.epub --chapters A-B` unchanged
for ordinary books. Collection handling is explicit. For example:

```text
haiyaku collection book.epub --out works.toml
haiyaku collection book.epub --check works.toml
haiyaku extract book.epub --collection works.toml --story island
haiyaku extract book.epub --collection works.toml --all-stories
haiyaku show book.epub --story island --at 2
```

These commands are the CLI form of the library workflow. The first
command writes a new TOML draft, refusing to overwrite edits.
The second prints the effective outline, skipped ranges, unresolved
targets, chapter sizes and the number of extraction calls before retries
or cache hits. Both run locally, without a database or model. The owner
can split, join, rename, omit or reorder mistaken entries into spine
order by editing the file. Opening a book in a reader never runs this
process. The EPUB itself stays untouched.

The draft starts with `sha256`, `format = 1` and `block_version = 1`.
Each story has a unique stable local id, title, explicit start and
exclusive end, a decision and ordered chapters. Group headings such as volume and
act are context for labels. They need no model call. For example, here
is one invented story from a draft:

```toml
[[story]]
id = "island"
title = "The Island"
decision = "kept"
start = "text/plays.xhtml#island"
end = "text/plays.xhtml#next-play"
chapters = [
  { id = "arrival", title = "Act I, Scene 1", decision = "kept", start = "text/plays.xhtml#island" },
  { id = "harbour", title = "Act I, Scene 2", decision = "pending", start = { path = "text/plays.xhtml", block = 17 } },
]
```

Decisions are `pending`, `kept` or `excluded`. `[[excluded]]` records
material proposed for exclusion, with the same fields as a story except
`chapters`. `[[issue]]` saves a previous explanation with `kind`, `severity`,
`message` and, when known, `entry` (the id) and `target`. For example:

```toml
[[issue]]
kind = "broken-target"
severity = "error"
entry = "harbour"
target = "text/plays.xhtml#harbour"
message = "The scene link points to a missing anchor."
```

Each chapter ends at the next start or the story end. A story with no
subdivisions gets one chapter. The first chapter starts with the story.
Use `{ end = true }` for the end of the book and `{ missing = true }` for
an unresolved target with no original link. A block target uses the
exact archive path and a zero-based block number. The inspection command can
list numbered blocks and headings for a document so corrections need no
XML editing. Show gaps as excluded material. Keep introductions, notes
and cast lists that may reveal later events outside the proposed story
when identifiable. Flag doubtful boundaries for review.

### How suggestions work

- Keep the nested navigation and fragment targets before the existing
  reader flattens them. Use the existing NCX/navigation preference. Resolve
  targets relative to their source and compare positions in spine order.
- Suggest plays from groups of acts and scenes. Use scenes as chapters
  where present and acts where an act has no scenes. Keep a prologue or
  other substantive text before a first scene visible for assignment or
  exclusion. Group and child labels at the same position share one start.
- Offer peer titles as possible stories. Keep runs of numbered chapters
  together under their work where identifiable. Mark uncertain groupings,
  including mixed volumes and ambiguous part headings, for review.
  Common front and back matter can be suggested as exclusions. Rules
  based on language-specific labels must tolerate unrecognised languages.
- With sparse navigation, list candidate headings from the text and let
  the owner supply missing boundaries. A lone “Start” gives no reliable
  division. Report that explicitly. Do not infer continuity from shared
  names, a common author or neighbouring entries.

Include diagnostics in the draft alongside the entries they affect.
Uncertain suggestions need an explicit keep, correction or exclusion;
an invalid target must be fixed or omitted. Validate the saved choices
again before extraction, independent of the original heuristic. Never
regenerate over the edits. Require an explicit story or all stories.
Reject a mismatched EPUB or version, duplicate ids, missing targets,
backwards, empty or overlapping ranges and gaps inside a story before
calling a backend. An unresolved entry in another story need not block
a valid selection if its extent is known and disjoint. For a batch,
validate the entire selection first. A story with an unknown extent must
be bounded or explicitly excluded before extracting any overlapping
candidate. Draft diagnostics travel with the draft; completed logs do
not need them.

## Reader position and spoilers

Use the existing `(spine document, block)` coordinates for evidence and
for boundaries. Resolve a document start to its first block. Index XHTML
ids and named anchors while producing the same blocks as today. A marker
between blocks belongs to the following block. If an anchor splits a
block's text, report it for manual correction; the first version does
not split a paragraph. Two Aesop targets occur one character into their
paragraphs: the owner can choose the paragraph start after inspecting it.
A missing id must never mean the top of its file.

Store resolved positions with the story. Given the file hash, document
path and block at the tap, find the one containing story and count only
its chapters whose exclusive ends have been reached. In scene 2 the
reader knows scene 1. At the first block of the next story the local
cast is empty. Gaps and unextracted stories yield no cast. A one-chapter
story has no local facts available during that chapter; its completed
cast is available through `show` and to subsequent linked stories.
Owners can add finer divisions where useful.

Expose a position-aware library lookup and a way to resolve the current
story for series selection and title lookup. Reuse the stored boundary
map without reopening the EPUB. For precise lookup the caller supplies
the tap's actual block with the matching numbering version. A preceding
anchor alone cannot prove which story contains the tap. Reject unknown
versions and out-of-range positions. For document-only calls, answer
only if every block in the document gives the same story and completed
chapter count; otherwise return no collection cast. An old caller must
never see a stale whole-book cast for an active collection. Ordinary
book lookups retain their current behaviour. Wiring precise taps into
taiyaku is a separate change there.

## Logs, linking and transport

- Identify a story by the physical EPUB's SHA-256 and the owner's local
  id. Keep that id stable across title edits; changing it creates a new
  identity. Keep the physical hash available everywhere a reader needs
  to locate the source. A standalone book retains its current identity.
- Add a numbered schema migration. Persist the resolved ranges of completed
  stories alongside their logs. Treat all other positions as uncovered,
  including pending stories. Allow several chapters and stories in a
  document. Check evidence against its chapter range, preserving original document and
  block coordinates. Number chapters, events and entities locally. Keep
  storage, lookup and sidecar reads usable without `extract`.
- Start extraction with an empty roster for each story. Only its selected
  text reaches the prompts. Keep caches and rejection records separate by
  story. Commit a completed story atomically. A failed batch reports what
  finished; rerunning can reuse cached replies and skip unchanged completed
  stories. Replacing one log requires `--replace` and invalidates its links
  when changed. Preserve other stories and their links.
- Keep one active layout per file. The first successful extraction fixes
  only that story's id, extent and chapter boundaries. The owner can
  correct pending stories and add disjoint ones in the same database.
  Check the draft against all completed ranges before calls and recheck
  on commit. Reject removal, reassignment or movement of a completed
  range, a chapter boundary change there, or conversion from an existing
  whole-book log. For now those changes require a fresh database. Never
  silently discard logs or fall back to the whole file.
- A title edit keeps the id and boundaries. Chapter titles enter extraction
  prompts and story titles enter linking prompts. Require `--replace` for
  a selected story with changed titles, refreshing its log and invalidating
  its links. Retain stored titles for unselected stories and report
  pending differences. A sidecar carrying a changed log for the same
  id and boundaries follows the existing import replacement rules.
- Extend a series file's `[books]` values to accept
  `{ path = "book.epub", story = "island" }` alongside ordinary paths.
  Reuse existing reading orders, evidence checks and chapter cutoffs,
  including across files. Only the chosen series order contributes prior
  stories; the story-only view remains available. Never assume everything
  earlier in the volume was read.
- A collection export carries the layout and all its extracted logs.
  A series export carries the layouts needed to resolve its members and
  just the member logs and links. Validate identities, layouts and ranges
  before importing atomically. Preserve unrelated logs on compatible
  imports and reject conflicting layouts. Continue to read old sidecars.

Exact SQL keys, Rust signatures, TOML spelling, CLI diagnostics and detection
heuristics are left to the builder. Preserve existing public entry points
for standalone books. No model-assisted classification, automatic series
creation, EPUB rewriting or paid corpus extraction is required.

## How to check it

Use invented EPUBs and replay replies in the repository. Keep real books,
generated outlines and extraction output outside it.

1. A nested play, a flat anthology, mixed volumes, a broken link and a
   single-entry contents page demonstrate the suggestions, diagnostics
   and corrections. An edited draft survives a second check unchanged.
2. Two scenes and two unrelated stories sharing a document and a name
   prove that neither prompts nor cards cross a boundary. Check the
   blocks on both sides, the first and last blocks, gaps, a missing
   position and a story not yet extracted.
3. Link two stories within one file and a third in another. Check the
   standalone view, two reading orders, link timing, replacement,
   interrupted extraction and sidecar round trips including old books.
   Complete a draft after one extraction, then try a rename, a conflicting
   range and a mismatched block version.
4. Recheck the real editions locally without a model. The Arden outline
   should expose the 37 play starts, all twenty *Hamlet* scenes and the
   broken *Romeo and Juliet* target. Account for every Aesop entry as a
   distinct start or an explicit diagnostic. Show where Borges needs
   manual input. Report any other uncertain divisions.
5. Exercise the public API as a downstream Rust caller with only
   `collections` enabled. Detect, split, join, fix a broken anchor,
   save an incomplete draft in memory, reload and validate it. Check
   that a rejected edit preserves prior work. Read that draft with the
   CLI and read a CLI draft through the API; compare ranges, issues and
   call estimates. With `extract` enabled too, feed the validated result
   to replay extraction without a draft file. Check that a stored range
   conflict is reported before any backend call.
6. Run the project gate, including the build and tests without `extract`.
   Update the command documentation and status as behaviour ships.

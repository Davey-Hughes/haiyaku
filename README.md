# haiyaku

haiyaku (配役, "the cast") reads a story one unit at a time (a novel's
chapter, a manga chapter, a show's episode) and records who the characters are
and how they relate. A reader can step through that record up to the chapter
they have reached and no further, so it reminds them how things stand without
spoiling what comes next.

It is meant to work as a Rust library and as a program of its own. taiyaku,
the manga and book reader, will use the library; the program will also cover
shows through their subtitles.

**Status:** the core crate exists: the schema, the store, the fold and the
sidecars. Extraction and the `haiyaku` program exist too, with six
commands. `haiyaku extract <book.epub>` lists a book's table of contents,
and `haiyaku extract <book.epub> --chapters 1-17` extracts those entries
with a model, Claude by default, into a database.
`haiyaku show <book.epub> --at 5` prints the characters and how they
relate as a reader knows them after chapter 5; with `--html <file>` it
writes a page that steps through them chapter by chapter, for checking a
run. For a series, `haiyaku series <file>` stores the books and reading
orders a series file names, `haiyaku link <file>` links the characters of
each order across its books with a model, `haiyaku export` writes the
sidecar of a book, collection or series, and
`haiyaku show <book.epub> --series <file>` shows a book's cast after the
books before it in a reading order.

Exports of standalone books, collections and series all use schema version
4. Upgrade the receiving reader to one that supports v4 before sharing a
sidecar. Older sidecars still import.

`link` asks about a character when a name brings a new candidate. If the
model chooses none, it can ask once more about still eligible candidates
in the first later chapter with a new usable quote and no ordinary call.
A name alone is not evidence. A link found on the retry takes effect from
the chapter that supplied the new evidence. Rerunning `link` can make new
billable calls when the retry has no cached reply.

## Review an EPUB collection

The `cli` feature includes the collection editor. For an EPUB containing
several stories or plays:

```sh
haiyaku collection plays.epub --out works.toml
haiyaku collection plays.epub --blocks plays.xhtml
haiyaku collection plays.epub --check works.toml
```

`--out` writes an editable draft before publishing it at the requested
path, and refuses to overwrite an existing file.
Edit the TOML to correct boundaries and mark entries `kept` or `excluded`.
If clipping a story leaves an excluded chapter without a valid end, replace
that chapter row with a `[[excluded]]` entry giving its start and exclusive
end. Stories that could include those blocks cannot be extracted until the
range is resolved.
Use `--blocks` with the exact archive path to find a zero-based block number
for a target such as `{ path = "plays.xhtml", block = 2 }`. `--check`
reads the draft without changing it and prints the navigation, story and
chapter ranges, gaps, diagnostics, chapter sizes and estimated model calls
before retries and cache hits, with provisional calls shown separately.
It exits nonzero if there are outstanding errors.
When one unresolved story could overlap several others, the check
reports that story's id and the number of affected stories together.
All three modes run without a database or model and leave the EPUB untouched.

### Extract reviewed stories

```sh
haiyaku extract plays.epub --collection works.toml --story island
haiyaku extract plays.epub --collection works.toml --all-stories
```

Use a story id from the draft. Choose exactly one of `--story` and
`--all-stories`; `--chapters` is for standalone books. The whole batch is
checked before any model call, including the boundaries of already stored
stories outside the selection. Each story gets its own cast, reply cache
and chapter numbers. If a later story fails, the command has already
printed the ids it committed. Run the same command again to skip unchanged
completed stories and reuse replies cached for the unfinished story. The
command reports preflight skips and the call estimate for ready stories
before setting up the backend. If every story is skipped, it needs no backend.

Each kept chapter takes two model calls before retries and cache hits.
A story with exactly one kept chapter of `N` blocks also gets two
provisional calls per complete group of ten whose end falls before the
story ends: `2 + 2 × floor((N − 1) / 10)` calls in all. At 10, 11, 20
and 21 blocks the totals are 2, 4, 4 and 6 calls, respectively. Both
results commit together. Group progress and costs are reported separately
from the ordinary chapter; standalone books and multi-chapter stories
take only the ordinary calls.

The first call for a provisional group can show who was recorded in the same
block as a character when their description first entered the roster. It can
also flag still-unnamed characters first recorded in the immediately preceding
group, even if they appeared alone. These clues come only from accepted events
in earlier groups of the same story. The current group's text stays at ten
blocks. Sharing a block does not establish a relationship, and neither clue
establishes identity.
The model can still assign an action to the wrong person, create a duplicate
card, or join two distinct people.

Rust callers extracting a selection with ready stories that need provisional
groups must run `store::migrate` on a pre-v4 library before extraction. The
CLI migrates automatically.

Use `--replace` to refresh a selected story, including changes to its title
or chapter titles. Existing stories without provisional data are skipped
until explicitly refreshed. Existing cards stay as recorded until the story
is re-extracted. When either clue changes a prompt, it can miss the reply cache,
and a different reply can change later requests. Replacement can therefore
incur new model charges. Title changes to unselected stories are reported
and left pending. Changing the ranges of completed stories or converting an
already extracted standalone EPUB into a collection requires a fresh database.

### View and link extracted stories

`haiyaku show plays.epub --story island --at 2` shows Island's cast after
its second chapter. Use `--html <file>` for a chapter-by-chapter page.
A collection EPUB needs an explicit story id, even when only one story
has been extracted.

`haiyaku export plays.epub` writes `plays.haiyaku.db` beside the EPUB,
including every completed story and its block ranges. `haiyaku export
coast.toml` writes `coast.series.haiyaku.db` beside the series file, with
only the ordered members, their layouts and the order links. Both carry
provisional data for the stories they include. Older sidecars keep their
original chapter cutoff when they have no provisional data. Rust callers
can import a collection by its EPUB hash with `store::import_collection`
or a series with `store::import_series`. Compatible partial imports keep
other stories in the library.
`show` and `export` can read a read-only library, including an older
standalone book or series library, without migrating the source file.

In a series file, use a path string for a standalone book and a path plus
story id for a collection member. Each path is relative to the series file.
Stories in the same EPUB can be separate members:

```toml
name = "coast"
title = "Coast"

[books]
island = { path = "plays.epub", story = "island" }
port = { path = "plays.epub", story = "port" }
crossing = "crossing.epub"

[[order]]
name = "published"
books = ["island", "port", "crossing"]
```

Run `haiyaku series coast.toml` to store the orders and
`haiyaku link coast.toml` to link their characters. With
`show --series coast.toml`, the first order is the default; use `--order NAME`
to pick another. The cast includes only the earlier members of that order
and the selected story through `--at`. A link takes effect after its evidence
chapter is finished. Omit `--series` for the selected story's own cast.

### Edit from Rust

Rust callers can enable `collections` with default features off. For example,
in a downstream `Cargo.toml` pointing at a checkout of this repository:

```toml
[dependencies]
haiyaku = { path = "../haiyaku/crates/haiyaku", default-features = false, features = ["collections"] }
```

Open an EPUB with `collections::Editor::open` and call `propose()` to
inspect suggested stories, chapter boundaries, exclusions and review
issues. `entries()` gives the nested navigation; `blocks(path)` gives
the numbered text blocks for a spine document, including in EPUBs without
a usable table of contents. `book::IndexedBook::resolve` maps fragment
links to zero-based spine and block positions.

Use `Draft::apply(Edit::...)` to revise entries by id, or `Editor::apply`
to join across equivalent anchors and block targets. Use `Editor::check`
to review the effective ranges, gaps, diagnostics, chapter sizes and
estimated model calls. `Editor::select` checks a named story or all
non-excluded stories and returns a snapshot of their validated ranges.
To exclude material inside a proposed story, adjust or split the story
around the gap before selecting it. If an excluded chapter no longer has a
valid end, replace its row with an `Excluded` entry whose range you specify.

Save a draft with `Draft::to_toml` and reopen it against the same EPUB
with `Editor::resume`. The editable text keeps entry ids, decisions and
prior issue explanations, even when review is unfinished. Use
`Editor::check` after reopening to see which issues still apply.

This function takes the id of a scene the caller located in the proposed
draft and a corrected block chosen from `editor.blocks(document)`. It saves
an unfinished draft, resumes it and confirms the correction in memory:

```rust
use std::path::Path;

use haiyaku::collections::{Boundary, Edit, Editor, Report, Target};

pub fn review_scene(
    epub: &Path,
    scene_id: &str,
    document: &str,
    block: u32,
) -> haiyaku::Result<Report> {
    let editor = Editor::open(epub)?;
    let mut draft = editor.propose();
    editor.apply(
        &mut draft,
        Edit::MoveBoundary {
            id: scene_id.into(),
            boundary: Boundary::Start,
            target: Target::Block { path: document.into(), block },
        },
    )?;

    let saved = draft.to_toml()?;
    let mut resumed = editor.resume(&saved)?;
    editor.apply(&mut resumed, Edit::Accept { id: scene_id.into() })?;
    Ok(editor.check(&resumed))
}
```

Use `Selection::preflight(&conn, replace)` to check a selected draft against
a migrated library. The report lists ready and skipped ids, conflicts and
pending title changes to unselected stories. Preflight is read-only and
works with `collections` alone. `Selection::estimated_calls(id)` includes
provisional calls for that selected story, and `Report::provisional_calls()`
gives their share of the check's total. Enable `extract` as well to pass the
selection, a model backend and `extract::BatchOptions` to
`extract::extract_selection`. Its `Progress::Completed` event identifies each
committed story even if a later story fails. Use
`extract::extract_selection_with_groups` to receive separate group progress.
The extraction connection must have foreign keys enabled and be outside
a transaction.

### Store completed story logs in Rust

The `store` API works without `collections`, `extract` or `cli`. After
`store::migrate`, use `store::story_key` to derive a log key from the EPUB's
SHA-256 and a stable story id, then pass that log and its `StoryLayout` to
`store::write_story`. The layout holds the full spine with block counts,
the start of each local chapter and the exclusive end of the story.
Use the log key with `store::read_book` and the physical EPUB hash with
`store::read_layout`.

Stories in one file can be added independently if their ranges are
disjoint. A changed log requires explicit replacement; moving a stored
boundary or converting an existing standalone book requires a fresh database.

### Look up a cast at a tap

Without opening the EPUB, pass a `Tap` with the physical file's SHA-256,
exact document path, zero-based block and block numbering version (`1`)
to `story_at` or `cast_at_block`. `story_at` returns the story's id, log
key (for `store::read_book` or `store::series_holding`), title and finished
chapter count. Both return `None` in a gap or unextracted story.

In a single-chapter collection story with provisional data, `cast_at_block`
includes facts from complete groups of ten blocks before the tap. Blocks
are counted from the story's start across spine documents: the first ten
blocks show no local facts, and the eleventh can show the first group's
facts. `story_at` still reports zero finished chapters. Provisional cards
refer to chapter 1 of the story and have separate `p:` ids that do not
carry over to the finished cast. Aliases with no name labels are omitted from
local provisional cards; primary names are kept. The model sees only the
group's text and what earlier groups established, but it can still
misinterpret the text. For a finished-chapter answer, use the
ordinary chapter log, for example with `show --at 1`.

Other stories and libraries without provisional data, including version 3
libraries, use the last finished chapter. A series lookup also includes
earlier books or stories in the selected order; cross-book links to the
current story do not take effect during a provisional lookup.

For a name tap, pass that cast, the whole text block and the tapped word's
starting UTF-8 byte offset to `characters_named_at`. A known full name can
match from either word. `TapMatches::Direct` gives one match;
`TapMatches::Possible` gives all tied characters in display order, with
no preferred answer. A bare surname gives possibilities even with only
one known bearer. The match range is `start..start + mention.len` in
bytes. Names with neither a given name nor a surname label are ignored.
When a card learns its first given name or surname on its exact display
text, that label can still be matched after a fuller name takes over, even
when the same reply supplies both.
Merges preserve the first labelled alias unless the original card learned
its first personal label on that same display text and the earlier alias
had only title information. A qualifying upgrade keeps compatible earlier
title information.
The function uses only the supplied cast, so use the reader's cutoff.
These matches cannot identify every mention in prose.

For a collection, the document-only calls `cast_at` and
`store::finished_chapters` require every block in a nonempty document to
have the same story and cutoff, even when passed a story's log key.

[docs/status.md](docs/status.md) says where the project stands.

## License

GPL-3.0-or-later. See [LICENSE.md](LICENSE.md).

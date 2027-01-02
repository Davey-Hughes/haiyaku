# Status

Where haiyaku stands, what is decided, and what comes next. Updated 2027-01-01.

## Where it stands

The spike in `spike/` has run on Sorcerer's Stone in English and Korean.
Claude Sonnet produced consistent, grounded character events at 12 s a
chapter; gemma4 12B did not, so Claude is the backend while building. The findings are in [notes.md](notes.md).
The core crate exists in `crates/haiyaku`: the schema, the store, the fold
and the sidecars, built from
[the core plan](superpowers/plans/2026-11-21-haiyaku-core.md). Behind the
`extract` feature, built from
[plan 2](superpowers/plans/2026-11-21-haiyaku-extraction.md), are the EPUB
reader (`book`), the model backends (`llm`: the Claude CLI, Ollama, an
OpenAI-compatible server and recorded replies) and extraction itself: two
checked model calls a chapter, the program's own ids for the characters,
and a reply cache that lets a run resume.

The `collections` feature also enables the EPUB reader without extraction
or the CLI. `book::IndexedBook` keeps nested NCX or EPUB 3 navigation and
resolves fragment links to spine and block positions. The outline includes
unlinked headings and prefers the first table with a resolvable boundary.
If none resolves, the first outline is still available for manual review
and its broken links can be diagnosed. Ordinary extraction still reads
chapters as whole documents.

`collections::Editor` proposes an editable draft using the EPUB's
navigation, or text headings when sparse or broken navigation cannot identify
divisions, including a lone `Volume I` or `Part I` without children. It
exposes the original outline and numbered text blocks
alongside suggested stories, chapters, exclusions and review issues.
Clear play divisions use scenes where available and acts where there
are no scenes. An act and a proposed scene chapter at the same position
share one boundary. Unresolved or backwards scene links stay visible for
review, as do ambiguous groupings and material before the first story or
before scenes. This inspection is local and works without extraction or
the CLI.

Rust callers can edit the draft by stable entry id and recheck it against
the open EPUB. The check reports resolved ranges, gaps, issues, chapter
sizes and estimated calls for independently eligible stories. The estimate
is two calls per kept chapter plus two per usable ten-block group in a
story with one kept chapter. `Selection::estimated_calls` gives a selected
story's total and `Report::provisional_calls` gives the extras in the check.
Select one reviewed story or all non-excluded stories to get an immutable
snapshot for extraction.
Pending stories with known, disjoint extents do not block a single-story
selection. Excluded material cannot be absorbed into a neighbouring chapter.
If clipping a story leaves an excluded chapter without an end, stories
that could cover the exclusion must wait for an explicit range; earlier,
disjoint stories can still be selected.

An unfinished or reviewed collection draft can be saved as editable TOML
and resumed against the same EPUB, entirely in memory. Reopening keeps
ids, decisions and prior explanations; validation recomputes current
issues from the saved boundaries without repeating detection.

Schema version 3 introduced completed stories under separate log keys, with
their original block ranges on a shared per-file spine. Rust callers can
write and read layouts without EPUB, extraction or CLI features. A write
rechecks the stored ranges in its transaction, so disjoint stories can be
added without letting a stale selection overlap a completed one. Replacing a
log keeps its chapter boundaries and only drops its links if the log changes.
Collection sidecars carry every completed story and its block ranges.
Series sidecars carry just the ordered members, the layouts needed for
those stories and each order's links. Imports commit together, keep
unrelated stories and reject conflicts with completed layouts. Storage
and sidecar APIs work without EPUB, extraction or CLI features and still
accept older book and series sidecars.

Reader lookups can resolve a tap by physical EPUB hash, spine path, block
and block numbering version. `story_at` identifies the stored story and
finished chapter count; `cast_at_block` folds that story and any earlier
members of the selected reading order in one snapshot. Gaps and
unextracted stories have no cast. With schema version 4 provisional data,
a precise tap in a single-chapter story also shows complete groups of ten
blocks before the tap. The groups use separate `p:` ids and show their
facts as chapter 1. The finished chapter uses the ordinary log, and a
version 3 library or a story without groups uses the finished-chapter
cutoff. Document-only collection lookups work
only when every block has the same story and cutoff. Casts and the shared
log and series operations use the library in SQLite's `main` schema, even
if the caller has same-named temporary tables or views.

Rust callers can preflight a checked selection against all completed
ranges with `collections` alone. Collection extraction sends only the
reviewed chapter blocks, keeps their physical evidence coordinates, starts
each story with an empty roster and keeps replies and rejections under that
story's log key. For a story with one kept chapter, the ordinary pair of
calls runs first, then an independent pair for each usable group. Both streams
commit in the same write transaction, which rechecks the full draft.
The first provisional call can list the surviving IDs recorded beside an
unnamed character in the block where its description or an alias in its
introduction group was recorded. It can separately flag still-unnamed
characters first recorded in the immediately preceding group, whether or not
they had companions. Both clues come only from accepted earlier groups in
this story and add no story prose to the ten-block window. Sharing a block
does not establish a relationship, and neither clue establishes identity.
The model can still pick the wrong person, create a duplicate card, or join
two distinct people.
When a reply repeats a character's exact unlabelled display name with a
supported given name or surname, extraction records the label at that
chapter or group. Earlier casts stay unchanged. In a single-chapter
story, a label learned in the second group is available at block 20;
a tap on the bare surname remains a possible match after a fuller name
takes over if the original card learned the label on its own exact display
text, even in the same reply. Merging an ordinary name into a card does not
replace its earlier title-only alias; a qualifying upgrade keeps compatible
earlier title information, including title sex recorded alone. A personal
label cannot reuse the title or any whole word within its span, even when
the title crosses a word break and touches the name, as in `Dr. Col山田`.
In unspaced text, one supported occurrence entirely outside the title is
enough. A syllabic ending does not let `Tone山田` start inside `Stone山田`.
An existing extraction needs `--replace` to gain the label, and the reply
must supply it.
Existing cards stay as recorded until re-extraction. With `--replace`,
changed prompts can miss the reply cache and a different reply can change
later requests, incurring new charges.
If any ready story needs groups, Rust extraction rejects a pre-v4 library
before any backend call and directs the caller to `store::migrate`. The CLI
migrates the library before extracting.
Without replacement, a story another writer just completed is skipped if its
boundaries and titles still match; the batch continues with the next story.
Failed batches leave completed stories committed; a rerun skips those logs
unless replacing and can reuse cached replies for unfinished stories.
Completed logs without groups are refreshed only with `--replace`.

Before O37, the [collection run on Chiang's Exhalation](notes.md#collection-extraction-chiangs-exhalation-2026-12-28)
extracted nine stories in 18 chapters. After a sidecar import, the block
lookups returned the expected story and cast for every story block.
Eight stories had only one chapter, so `cast_at_block` returned an
empty cast throughout each of them (O37).

The `haiyaku` binary (the `cli` feature, on by default) has six
commands. `extract` lists a book's table of contents, or extracts a range
of its entries into the database, by default
`$XDG_DATA_HOME/haiyaku/haiyaku.db`. With a reviewed `--collection` draft,
`--story ID` extracts one story and `--all-stories` extracts every
non-excluded story. It reports preflight skips and the estimate for ready
stories before backend setup, group progress separately from ordinary
chapter statistics, and each committed story before starting the next.
`show` prints the cast an extracted book or `--story ID` has after a
chapter; with `--html` it writes a page that steps through the cast
chapter by chapter, for checking a run. A collection EPUB requires the
story id. `collection` uses
the public editor to write a new TOML draft, check a saved draft without
changing it, or list the numbered blocks in a spine document. It prints
the draft's ranges, gaps, diagnostics, chapter sizes and call estimate
without opening a database or calling a model. The check retains the
sparse-navigation explanation during review and groups possible overlaps by
the unresolved story that causes them. The other three, `series`, `link` and
`export`, are linking's, below.

The last of plan 2's three acceptance runs on Sorcerer's Stone in English
and Korean, after two rounds of fixes, passes every check but one: the two
reveals of chapter 17 came in one language per run, never both, because one model call a chapter decides whether a reveal
is recorded (O11; the runs are in [notes.md](notes.md)).

Plan 3's first part, built from
[the reveals plan](superpowers/plans/2026-11-22-haiyaku-reveals.md) on
[the reveals design](superpowers/specs/2026-11-22-haiyaku-reveals-design.md),
answers that with a second call a chapter. After the first call's reply is
checked, the second asks only what the chapter reveals about the
characters and which recorded relations it shows were never true. Such a
relation gets an `overturned` event, which schema version 2 stores, and
the fold marks the fact it covers instead of dropping it: a reader before
that chapter sees the fact as it was, a reader after it sees the mark.
`show` prints the mark after the fact, and its page draws a pair whose
facts are all overturned faint, as two rails with a label. The same part
refuses a same-as between related characters (O12) and shows a fuller
name given as an alias (O13). Its acceptance run on Sorcerer's Stone in
English and Korean passes every check, at about 1.7 times plan 2's cost a
book; it leaves O16 and O17 open (the run is in [notes.md](notes.md)).

Plan 3's second part, built from
[the linking plan](superpowers/plans/2026-11-22-haiyaku-linking.md) on
[the linking design](superpowers/specs/2026-11-22-haiyaku-linking-design.md),
links the characters of a series across its books. The owner writes a
series in a TOML file: its books and its reading orders. `series` stores
it, and `link` links each reading order with a model: every character of
an earlier book that a later character's names could match goes to the
model, and a link counts only on a quote found in what the call sent. The
first of a later character's names that has candidates gets one call
listing them all; until a call links, each later name that brings a
candidate not asked about yet gets a call of its own. After the model
chooses none, `link` can make one extra call when a later chapter adds a
usable quote and no ordinary call is due (O21). `export` writes the
sidecar of a book, collection or series. `show` and `export` read libraries
without migrating the source, including read-only version 2 libraries.
Export identifies EPUBs by their
physical hash. A series sidecar carries its member logs with the series
and its links, so nothing has to be imported before it.
`show --series` prints the cast of a book read after the books before it
in a reading order, with the characters a link joins shown as one, and its
page steps through the order up to that book.
Series files can name a collection member with a relative EPUB path and
its story id. Stories from the same file or different files can have
their own places in each reading order. Links to a collection story
are checked at the evidence block and take effect after its story-local
chapter. `show` without a series shows just the selected story.

Its acceptance run linked Sorcerer's Stone, Chamber of Secrets and Goblet
of Fire in English and Korean, for 21.77 USD. The first run linked
Voldemort's father to Voldemort in both languages and Mr. Granger to
Hermione in English. Turning down a candidate already linked to a relative
of the later character (`Refusal::Related`) removed those three links and
no right one. After the fix checks 1 to 3 pass in both languages, and one
of 202 links is wrong, made through an extraction alias (O19). The run
leaves O18 to O23 open; it is in [notes.md](notes.md).

haiyaku 0.2.0 adds the name look-up
([the design](superpowers/specs/2026-11-23-haiyaku-name-lookup-design.md),
[the plan](superpowers/plans/2026-11-23-haiyaku-name-lookup.md)). Each
character of a cast carries its names with their labels, and the cast lists
the books it folded. `characters_named` finds the characters a text names,
most recently seen first, with how much of the text each match covers and
which name matched. `series_holding` gives the series and reading orders that
hold a book. The name rules that extraction, linking and the look-up share
build without `extract`. 0.2.0 was on crates.io until the crate was deleted
(below), and taiyaku PR #308's Cargo.lock resolved haiyaku 0.2.0 from it.

haiyaku 0.2.1 makes the look-up stop at a mark that a name does not hold
between its words, as O25 asked
([the design](superpowers/specs/2026-11-28-haiyaku-stop-at-marks-design.md)).
It too was on crates.io until the crate was deleted, and taiyaku took it in
taiyaku PR #328 on 2026-11-29.

In haiyaku 0.2.2 the look-up also reads one hyphen with no white space on
either side where a name holds white space alone, the words beside it in the
name's case or in capitals, and counts the middle dot's four forms as one
mark, which closes O34
([the design](superpowers/specs/2026-11-29-haiyaku-hyphen-and-dot-design.md)).
It was published to crates.io on 2026-11-29. On 2026-11-30 taiyaku PR #330
took it and put the stutter test's marks back to the whole name.
The owner deleted the crate on 2026-12-09, and every version up to 0.2.2
went with it. On 2026-12-10 the
owner created it again with 0.2.3, 0.2.2's code under a new number,
published by hand from main as the new crate's first version (Decided).

taiyaku's character cards, merged in taiyaku PR #308 on 2026-11-27, build on
haiyaku from crates.io, 0.2.0 at first, 0.2.1 from taiyaku PR #328, 0.2.2 from
taiyaku PR #330 and 0.2.3 since taiyaku PR #397 (the name look-up design,
"What taiyaku will do with this"): a tap on a name in taiyaku's book reader
looks the name up in a cast folded from haiyaku's tables in taiyaku's library
database, and shows that character's card. Its prototype, on 2026-11-24,
served the English and Korean Sorcerer's Stone, Chamber of Secrets and Goblet
of Fire, filled by 0.2.0's CLI at the linking acceptance run's chapter ranges,
every call answered from the reply cache. The prototype, the PR's design and
its review raised O26 to O32 and part of O25 for haiyaku; O25 and O31 are
closed. They also raised O33, a match for each mention of a character in a
text, which taiyaku's O543 (taiyaku PR #308) says needs haiyaku API work
first.

## Decided

- A Rust crate that works as a library and as a standalone binary.
- After the spike, taiyaku integration comes first. The standalone binary
  stays a goal: it covers shows (subtitles), which taiyaku does not.
- Claude is the backend while haiyaku is being built. A local model must be
  possible to use, through backends like subcheck's (Ollama, an
  OpenAI-compatible server, a command); it need not be the default. It need
  not be fast, but must not be slow.
- Subtitles take speakers from supporting material. Manga uses OCR first and
  LLM image reading as the fallback.
- A series is read as one story: by default a reader sees everything known
  so far, earlier books included. An option shows only one book's
  information.
- A series can have several reading orders (Narnia in release order or in
  story order); what counts as "earlier" depends on the order chosen.
- Extraction runs ahead of time, a whole book at once. Its output goes to a
  sidecar file, or into a database through a connection the caller passes in.
- Leave room for more analysis from the same log later, such as wiki-style
  pages for characters, places and terms.
- Books are extracted on their own and linked across a series afterwards
  (composable). The link step compares names without titles and turns
  down a pair whose given names or surnames conflict, or whose titles
  state different sexes, or whose earlier character it has already linked
  to a relative of the later one. Names that bring new candidates get a
  model call. After the model chooses none, new evidence can prompt one
  extra call per later character
  ([the linking design](superpowers/specs/2026-11-22-haiyaku-linking-design.md),
  [the retry design](superpowers/specs/2026-12-28-haiyaku-link-retry-design.md)).
- The cast cuts at the last chapter the reader finished. A precise tap in a
  single-chapter collection story with provisional data shows the completed
  groups of ten strictly before the tapped block, counted across the kept
  range. At completion the ordinary chapter log supplies the cast (O37).
- v1 links Korean series as well as English ones.
- haiyaku builds its own model backends, learning from subcheck's; the two
  share no code.
- Logs live in a structured SQLite schema, database first. A sidecar file
  with the same schema carries a log from the desktop to taiyaku.
- haiyaku is a library in its own right. A caller's needs may justify an API,
  but it must be callable generally. The caller draws the data: haiyaku hands
  out data only and builds no markup, and the page that checks a run belongs
  to the binary (O7).
- taiyaku builds on haiyaku first, with a tap on a name that shows a card; a
  Cast panel comes later.
- The look-up is two general pieces, `cast_at` and a pure look-up over any cast
  ([the name look-up design](superpowers/specs/2026-11-23-haiyaku-name-lookup-design.md)).
- A look-up reads a name across white space and some of the name's own
  marks, in the name's order, and stops at any other mark
  ([the stop at marks design](superpowers/specs/2026-11-28-haiyaku-stop-at-marks-design.md)).
- Where a name holds white space alone between two words, a look-up also reads
  one hyphen there with no white space on either side, when the words beside
  it are written in the name's case or in capitals ("snow-white" names no Snow
  White). The middle dot's forms U+00B7, U+30FB, U+FF65 and U+2022 are one
  mark, and a middle dot never stands for a space the name holds. The en dash,
  ´ and ＇ are no forms of the hyphen or the apostrophe
  ([the hyphen and dot design](superpowers/specs/2026-11-29-haiyaku-hyphen-and-dot-design.md)).
- Earlier books of the series show on the card when the reader's setting says
  so.
- One character map per edition's series for now, with joining editions kept
  possible.
- For now the owner fills a local taiyaku database by hand; later taiyaku runs
  extraction itself (O4).
- The design: [the library design](superpowers/specs/2026-11-21-haiyaku-library-design.md).
- haiyaku is published on crates.io, and taiyaku depends on the published
  crate. Its source is public at https://github.com/Davey-Hughes/haiyaku.
- A release publishes from GitHub Actions when a `v<version>` tag on a commit
  of main reaches the GitHub mirror, or from a run started by hand on that
  tag when its push starts none, through crates.io's trusted publishing,
  with no stored token. A new crate's first version goes by hand, since
  trusted publishing cannot create a crate. [releasing.md](releasing.md) has
  the steps.
- The owner deleted the haiyaku crate on crates.io on 2026-12-09 and created
  it again with 0.2.3 on 2026-12-10. crates.io allows deleting a crate
  older than 72 hours if it has one owner, no dependents on crates.io and
  fewer than 1000 downloads a month. The crate met all three conditions
  on 2026-12-09. The new crate starts at
  0.2.3, 0.2.2's code under a new number, so that no version number names two
  different packages and the checksum taiyaku's Cargo.lock held for 0.2.2
  cannot clash with a second 0.2.2. The versions 0.1.0 to 0.2.2 went with the
  old crate, and so did its trusted publisher, which was added again.
  The tag v0.2.3 marks the commit 0.2.3 was published from.
- Every change lands as one squash commit through a pull request, merged with
  `forge-merge`; CI checks the title's width and each squash message.
  [pull-requests.md](pull-requests.md) has the rules.
- The spike lives outside the workspace without the gates. Code leaves it only
  through a design doc and a plan.

## Next

No release or lane is queued; which open item below comes next is the
owner's call.

## Open

- O1: Which Homer translations the owner has read; only those can be graded.
- O2: Test a larger local model (27-32B at 4-bit) once the library exists;
  gemma4 12B duplicated characters and looped in the spike. The backend
  conveniences that plan 2 leaves out come with that work: presets,
  backends read from a settings file, a command as a backend, and waiting
  for a model server to come up.
- O3: Closed: haiyaku builds its own backends and shares no code with
  subcheck (the design, "Model backends").
- O4: If taiyaku's server ever runs extraction itself, it cannot use the
  desktop's `claude` login: it needs an Anthropic API key or a model server it
  can reach. Decide when it comes up; the design must not rule it out.
- O5: cargo-deny is not installed on the desktop, so `scripts/check-all.sh`
  stops at its last step there and `deny.toml` is first checked by CI's
  advisories job.
- O6: Closed: migration 002 is the version 2 migration, and
  `import_migrates_a_version_one_sidecar` imports a version 1 sidecar
  through it.
- O7: Closed: data only; the caller draws the data and haiyaku hands out data
  only (the owner, 2026-11-23; the name look-up design).
- O8: A Claude call that times out is stopped by killing the process
  haiyaku started. A launcher that does not exec the real program, such as
  a version manager's shim, leaves the real call running after the
  timeout. The fix is to start the call in a process group of its own and
  to catch Ctrl-C in the binary so that it stops that group. That needs
  unsafe code, which the workspace forbids, or a signal crate, a new
  dependency that plan 2 does not list. The desktop's `claude` execs, so it
  is not affected.
- O9: A name in Japanese text is found only where it starts a run of kana
  or kanji. A run of letters with no space or punctuation in it counts as
  one word, and a name is found at the start of a word, so a name in the
  middle of a run is not found until a word splitter exists. No Japanese
  book is in the corpus or in plan 2's acceptance run. The name look-up
  inherits the limit, letting anything run on after kana or a Han character.
- O10: The reply cache keys the claude backend by the model alias the user
  names (`claude` is `sonnet`), not by the model that answered. When the
  alias moves to a newer model, replies cached from the old one are reused
  until a run with `--no-cache` or a new cache. The fix is to key the cache
  by the model the reply reports.
- O11: Closed: a second call a chapter asks only what the chapter reveals
  or overturns (the reveals design, "The second call"). The measured trial
  is in [notes.md](notes.md) ("A second call per chapter, 2026-11-22").
- O12: Closed: the check refuses a same-as between two characters that the
  log or the same reply relates to each other (the reveals design, "A guard
  on same-as (O12)").
- O13: Closed: where the check would write an alias that outranks the
  shown name, at an introduction too, it writes a `named` event (the
  reveals design, "A fuller name given as an alias (O13)").
- O14: The `--html` page's labels collide in the dense centre of a cast of
  about 80 characters.
- O15: A surname of one letter or syllable (김, 이) never lists its character
  by the surname route, which keeps it from matching the start of other
  words. Such a character is listed only by a whole name in the chapter or
  by a recent sighting, so after a gap it can come back as a second
  character. The name look-up inherits the limit: such a surname alone
  names no one, even where an alias is that surname alone.
- O16: The second call can overturn a relation that still half holds. An
  overturn covers every earlier statement of its kind between the two, so
  in the Korean acceptance run Ron's enmity with Snape, recorded when Snape
  docks his points, was marked at chapter 17 together with the belief that
  Snape cursed Harry's broom. The same run overturned a doubtful rivalry
  between Snape and Quirrell. The mark keeps both in view; a stricter
  prompt rule, or an overturn of one statement instead of a kind, would
  narrow it.
- O17: A character first met only under a description or a form of
  address comes back as a second character when a later chapter names it
  and the roster no longer lists the first. In Korean the mother of
  chapter 6 returns in chapter 17 under her married name, and the parents
  Harry sees in the mirror in chapter 12, called by what he would call
  them, duplicate Lily and James. Plan 2's runs showed the same.
- O18: Extraction joins and splits that the linking acceptance run found.
  In Goblet of Fire, in both languages, Crabbe and Goyle are each joined
  with their Death Eater father at chapter 33 and take his relations. Five
  characters are split in two: Tom Riddle Sr. and Frank Bryce in English
  Goblet of Fire, Justin in English Chamber of Secrets, Oliver Wood and
  Filch in Korean Chamber of Secrets. English Goblet of Fire misses the
  chapter-35 reveal that joins the impostor Moody with Crouch's son. The
  link step repairs a split only when both rows link to one character of
  an earlier book; a character new to the book stays two rows. The run is
  in [notes.md](notes.md) ("Linking acceptance, 2026-11-23").
- O19: Wrong names from the extraction. Korean Goblet of Fire gives Peeves
  the Bloody Baron's name as an alias at chapter 21, the cause of the one
  wrong link left after the linking acceptance run, and aliases Crouch Sr.
  as "father". English Goblet of Fire aliases Draco as "Granger". English
  Chamber of Secrets gives Ron a junk alias and Lockhart a bare
  "Professor", and Korean Chamber of Secrets makes two junk characters,
  "someone" and "Dursley". Name parts are missing or mislabelled: Madam
  Pomfrey has none labelled in English Sorcerer's Stone, Mrs. Norris's
  surname carries her title in English Goblet of Fire, and in Korean
  Goblet of Fire Angelina's surname holds her full name and Dennis
  Creevey's name is stored surname first, with a comma. Such names cost
  links (O21).
- O20: The shown name of a joined character. From Chamber of Secrets
  chapter 17 the joined Voldemort is shown as "Tom Riddle", on the pages
  and to the link step. Goblet of Fire then shows two "Tom Riddle" rows
  with a family relation between them. Before `Refusal::Related`, the
  equal name led the model to link the father to Voldemort.
- O21: Missed links. Korean Chamber of Secrets links 31 characters to 30
  of Sorcerer's Stone, where English links 49 to 48; 18 Korean characters
  that both books list stay unlinked, against one in English. The Korean
  Sorcerer's Stone spells names differently from the later Korean books
  (버논/버넌, 토마스/토머스, 팬시/팬지) or translates them differently, and a name with
  no given name or surname labels is compared as a whole text. English
  misses Madam Pomfrey and Mrs. Norris for unlabelled or mislabelled name
  parts. A looser name match would send more candidates to the model, at
  the cost of more calls.

  A link can also be missed when the model sees the right candidate and
  chooses none. In the seven English books, Half-Blood Prince chapter 1
  offered both earlier entries for Sirius Black. The model chose none.
  Later chapters supplied more evidence but no new candidate for Sirius.
  Kreacher linked to his earlier entry and Sirius stayed separate, so from
  chapter 3 Kreacher's card lists Sirius Black twice.
  Adding just the link from Sirius in Half-Blood Prince to Sirius in
  Prisoner of Azkaban removed the duplicate in a copy of the run.

  After the model chooses none, `link` now asks once more per character in
  the first later chapter with a distinct usable quote in the prompt and
  no ordinary call. It rechecks previously offered candidates against the
  names known by then. A rejected choice does not earn a retry. Replay
  tests with invented books verify the call limit and show that a link
  takes effect at the evidence chapter. The seven-book cache has no reply
  for the extra call, so what the model would choose and the effect on
  link counts are unmeasured. Rerunning `link` can make new billable calls
  (O22); the name matching rules above still apply.
- O22: Linking's cost and the series page's size. Goblet of Fire's linking
  costs 0.43 USD in English and 0.38 in Korean, over goal 7's 0.3 USD a
  book (the linking design). The series page of a three-book order is
  about 6 MB, because its data holds every step's whole cast.
- O23: On a cache hit, `extract` and `link` print the stored reply's
  original cost and time, so a run's output cannot tell a free rerun from
  a paid one; only the count of reply files in the cache shows it. In the
  linking acceptance run, Sorcerer's Stone came wholly from the cache and
  printed 2.33 USD in English and 3.29 in Korean.
- O24: `Refusal::Related` depends on which of two related later
  characters the run reaches first: when the first one's link is wrong,
  the right one is refused without a call (the report names the
  relative). A joint call for related characters who share a candidate,
  or dropping the first link and asking again, would remove it; the owner
  decides.
- O25: Closed: the look-up reads a name of two words or more across white
  space and some of the marks the name holds between those words, in their
  order, and stops at any other mark
  ([the design](superpowers/specs/2026-11-28-haiyaku-stop-at-marks-design.md)).
  taiyaku took the release in taiyaku PR #328, where its known-wrong test
  became `a_name_is_not_read_across_a_mark_it_does_not_hold`.
- O26: Words that are no name, kept as a character's names. On taiyaku's
  character cards at its prototype (2026-11-24), English cards listed such
  words among a character's other names: "boy", and a room's sign written
  in capitals. The second is the junk alias O19 lists for Ron in English
  Chamber of Secrets, a sign written in capitals rather than a name; as a
  name of more than one word it can bring up Ron's card where a book shows
  it, which was not tried. Which character, book and chapter carry "boy"
  was not written down, nor whether it carries a given-name or surname
  label. Without one, a name of one word is left out of the look-up; with
  one, every "boy" written in the name's case or in capitals brings up that
  card, and with a surname label so does "boys", read as the family's
  plural (`lookup/mod.rs`). Not counted: how many such names the six books
  carry. A count of stored names that are one lower-case word or written in
  capitals would show whether extraction's check should turn them down.
- O27: An everyday Korean word brings up a card through a name of several
  words. On taiyaku's character cards at its prototype (2026-11-24), a tap
  on 진짜 ("real", "really") in the Korean books brought up a card one of
  whose names begins with 진짜 and goes on with Moody's name. Not traced:
  whether the text tapped went on with the rest of that name, so that a
  description kept as a name matched whole (O26), or 진짜 matched alone
  through a label the extraction put on it. The character's stored names
  and their labels would tell.
- O28: Two cards for one character in the Korean books. On taiyaku's
  character cards at its prototype (2026-11-24), a look-up in the Korean
  books showed two cards for Draco Malfoy (드레이코 말포이). The linking
  acceptance run, whose link counts the prototype's match (O31), records
  the likely cause, an O21 case: Korean Chamber of Secrets' Draco stays
  unlinked, the model having chosen the right candidate with a quote that
  was only a name, while Goblet of Fire's Draco links to Sorcerer's Stone's
  from its chapter 8 ([notes.md](notes.md), "Linking acceptance,
  2026-11-23"). So from Chamber of Secrets on the series shows two.
  Not traced: the book and chapter of the look-up, and whether that is the
  whole cause.
- O29: A Korean name with 뿐이었다 written onto it finds no one. On taiyaku's
  character cards at its prototype (2026-11-24), a tap on Hagrid's Korean
  name with 뿐이었다 after it found no card. After a name that ends in a Hangul
  syllable the look-up admits only one or two particles from its list
  (`lookup/particles.rs`); 이었다 is on it and 뿐 is not, so the run-on is
  refused. Whether 뿐, and endings like it, join the list decides it; a
  look-up test of an invented name carrying it, such as 에이다뿐이었다, would hold
  the answer.
- O30: Korean cards carry notes in English. On taiyaku's character cards at
  its prototype (2026-11-24), the Korean books' cards showed their
  relations' notes in English; not counted whether every note was. The
  extraction prompt names no language for a note and gives its examples in
  English (`extract/prompt.rs`). Which language a note should be in, the
  book's or the reader's, is the owner's call; the prompt would then say
  so, and a book already extracted keeps its notes until it is extracted
  again.
- O31: Closed: whether the link counts at taiyaku's prototype match the
  linking acceptance run's. They match the run's counts after
  `Refusal::Related`. The prototype's `link` made 114 links at 118 calls
  in English and 88 at 95 in Korean, against 116 at 124 and 89 at 96 in the
  run's report, which are its run 1. After `Refusal::Related` the run made
  49 and 65 links at 50 and 68 calls in English and 31 and 57 at 35 and 60
  in Korean, the same 114 at 118 and 88 at 95 ([notes.md](notes.md),
  "Linking acceptance, 2026-11-23").
- O32: A light read of a book's title and chapter titles. `read_book` is
  the only public read of them, and it, like the sidecar exports
  (`export_book`, `export_series`), reads the book's whole log, which
  taiyaku's character cards design judged too much for every tap. So
  taiyaku reads them once per book and keeps them while its server runs
  (its plan's FLAG 4): a log replaced under a running server shows the old
  titles until a restart, and taiyaku's how-to stops the server for a
  fill. Its one trial of a write while the server ran could not show stale
  titles, as the replaced log had the same ones. A read of the titles
  alone, or a version on a log by which a replaced one can be told, would
  let taiyaku's titles follow a replaced log. taiyaku's plan puts one of
  them before any fill of a running library, which is the owner's call
  there.
- O33: A match for each mention of a character in a text. While a card shows
  outside an edition compare, taiyaku's character cards (taiyaku PR #308)
  mark the other mentions of the first card's character by a rule of the
  reader's own over that card's names (`bookMentions.ts`), because
  `characters_named` answers who a text names from its start, not which
  character each mention in a text is. The blocks searched are those on the
  screen and within a screen of it either way. The rule keeps to the names
  that are that character's alone, since a mark on someone else is worse
  than a mention missed, and marks nothing after a look-up that named
  several characters by neither the first card's shown name nor its given
  name. Tests named KNOWN WRONG in taiyaku's `bookMentions.test.ts` record
  some of what it gets wrong: it misses a character with a given name named
  by surname alone, by a title and surname (unless that is its shown name
  and the text looked up), or by another name that lacks the given name, and
  it marks a Korean verb form that begins like a Hangul name. Telling a bare
  surname, or another person's title and surname, apart by who it is needs
  haiyaku to answer, for a text, which character each mention in it names;
  then taiyaku's reader asks for it (taiyaku's O543, taiyaku PR #308).
  `characters_named_at` handles an individual tap in a block, looking
  left as well as right. It uses the caller's cast and cutoff, ignores
  unlabelled descriptions and offers all equally strong matches as
  choices, including a bare surname with only one known bearer.
  Matching every mention and resolving ambiguous referents in prose
  remain open; reader adoption is separate.
- O34: Closed: where a name holds white space alone between two words, the
  look-up also reads one hyphen with no white space on either side, so the
  book's "Mary-Jane Holt" names a cast's Mary Jane Holt, while a dash ("--" or
  " - ") still ends the match. The words beside that hyphen must be in the
  name's case or in capitals, as a match of two words or more is otherwise in
  any case and "snow-white" would name a cast's Snow White. The rule is
  strict: a hyphen before a lower-case word the name capitalises ("Min-ho"
  against "Min Ho") still parts the name, as in 0.2.1. The middle dot's forms
  U+00B7, U+30FB, U+FF65 and U+2022 are one mark. A middle dot does not stand
  for a space the name holds: Korean writes one between list items, and the
  library scan found no book that writes a dotted name with a space too
  ([notes.md](notes.md) says which words it compared); reopen this when one
  does. The en dash, ´ and ＇ stay apart from the hyphen and the apostrophe
  ([the design](superpowers/specs/2026-11-29-haiyaku-hyphen-and-dot-design.md)).
  taiyaku's stutter test went back to the whole name in taiyaku's own lane,
  when it took 0.2.2 in taiyaku PR #330.
- O35: The word rule (`words.rs`, which extraction, linking and the look-up
  share) parts a word at every character that is not a letter or a digit,
  those that print nothing or combine with the letter before among them: a
  soft hyphen a hyphenator wrote inside `Mar\u{AD}sh`, a variation selector
  after a kanji, a combining accent in NFD text. So such a word matches no
  name. Two words parted by nothing but such a character, as
  `snow\u{AD}white`, which a reader sees as one word, read as a name's two
  words whatever their case, since the look-up counts an invisible gap as
  white space: that text names a cast's Snow White. The modifier letter
  apostrophe U+02BC goes the other way: it is a letter to the word rule, so
  "OʼDell" is one word and matches no cast "O'Dell". Not decided: whether the
  word rule should pass over the characters that print nothing or combine.
- O36: Some white space beside a mark the name holds still passes, as the
  look-up lets the text between two words hold white space and some of the
  name's marks: "Mary - Jane" names a cast's Mary-Jane though a book would
  mean a dash there, and since U+2022 counts as a middle dot, a spaced list
  bullet "林 • 小雨" names a cast's 林·小雨. Not decided: whether white space beside
  a held hyphen or dot should part the name.
- O37: Closed: extraction supplies provisional groups by default for
  collection stories with exactly one kept chapter. A tap can show complete
  groups of ten before its block. At 10, 11, 20 and 21 blocks extraction
  estimates 2, 4, 4 and 6 calls respectively. Each provisional overturn
  must match an active fact when recorded. Collection and series sidecars
  carry both streams. All exports use v4, including standalone books;
  upgrade the reader before sharing them. Older sidecars still import.
  Provisional ids are separate and unlabeled aliases are omitted from the
  local cast. The model can still misinterpret the text.
  See [the single-chapter cast design](superpowers/specs/2026-12-29-haiyaku-single-chapter-cast-design.md).

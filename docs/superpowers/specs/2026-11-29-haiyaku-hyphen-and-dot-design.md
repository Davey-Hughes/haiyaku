# A hyphen for a name's space, and one middle dot (O34)

## Why

haiyaku 0.2.1 reads a name across the text between two of its words only
where that text is white space and some of the marks the name holds there
(the O25 design, `2026-11-28-haiyaku-stop-at-marks-design.md`). O34 left
two questions open: whether a mark that never ends a sentence may stand for
a space the name holds, and which typographic forms count as one mark. The
owner asked for the books in the library to settle them. A scan of all 627
EPUBs (2026-11-29; `docs/notes.md` records it) found:

- 136 books write a capitalised pair both with one hyphen and with a space,
  and nearly always the pair is the same person or place both ways (Monte
  Cristo 1150 times and Monte-Cristo 3, Scott-Moncrieff 2 and Scott Moncrieff
  48). Under 0.2.1 a cast that writes the space misses the hyphenated form.
  The one counter-case was Jean-Paul (Marat, Sartre) beside Jean Paul (the
  writer), two people. Books that write a dash as "--" or " - " never
  produced a name pair.
- No book writes a dotted name with a space too; Korean "·" joined only list
  items, twice.
- The Chinese Harry Potter writes the dot inside a name as U+00B7 in three
  books and as U+2022 BULLET in four, so a cast spelled with one misses the
  other.
- An en dash between capitalised words, in 68 books, nearly always joined
  two different things (Boswell–Malone, June–July); ´ and ＇ never stood
  inside a name.

## Decided by the owner (2026-11-29, option A)

1. One hyphen (`-`, U+2010 or U+2011) with no white space on either side
   counts as a space the name holds between two words: a cast "Mary Jane
   Holt" matches "Mary-Jane Holt", and "Ned Reed" matches "Ned-Reed" whole.
2. U+2022 BULLET joins U+00B7, U+30FB and U+FF65 as one mark, the middle dot:
   a name that holds one form matches the text's other forms.
3. A middle dot does not stand for a space the name holds.
4. The en dash, ´ and ＇ stay as they are: not forms of the hyphen or the
   apostrophe.
5. Release 0.2.2, with the API unchanged.

## Approaches considered

- **A (chosen):** the hyphen rule, the middle dot fold, nothing else. It
  follows what the books show and nothing more.
- **B:** only the middle dot fold. It leaves the hyphen half of O34 open
  where the library already answers it.
- **C:** record the scan in O34 and change nothing. A real series (the
  Chinese Harry Potter) would keep missing four books of seven.

## Goals, non-goals, anti-goals

Goals: decisions 1-4 hold, each with tests, and O34 closes with decision 3
recorded under Decided (reopened when a book writes a dotted name with a
space).

Non-goals: O35 (the word rule); any change in taiyaku. Its lane comes after
the release: take 0.2.2 and put back the whole-name marks in
`a_stutter_is_looked_for_in_the_tapped_word_alone_and_after_its_start`.

Anti-goals, failures even if the goals hold:

- A dash written as "--" or " - " between two words of a name is read
  across.
- Any match 0.2.1 makes changes, other than a hyphen now passing where the
  name holds white space and the dot forms now matching each other.
- A change to the public API's shape.

## Constraints

- Tests use invented names, in the style of `tests/lookup.rs`. No corpus or
  library text in the repository: `docs/notes.md` gives the scan as counts,
  code points and names from public-domain books only. No model run.
- The doc comment of `characters_named` states the new rule; comments say
  why, not history.
- `docs/status.md` closes O34, records decisions 1-4 under Decided, and
  drops the stale "Tag v0.2.1" step from Next.

## My calls (the owner may overrule)

- "No white space on either side" counts a line break as white space, so a
  hyphen at a line's end does not pass; default-ignorable characters next to
  the hyphen are invisible and are ignored, as they are between words today.
- Only the gap where the name holds white space and no mark takes the
  hyphen; where the name holds marks there, the 0.2.1 rule stands.
- After review, the hyphen pass is held to the name's case: each word
  beside the hyphen is written as the name writes it or in capitals, and a
  word without case (Hangul, kana, Han) passes. A match of two words or
  more is otherwise in any case, so without this "snow-white linen" would
  name a cast's Snow White and "rose-gold" a Rose Gold, where 0.2.1 stopped
  at the hyphen; the library scan measured capitalised pairs only. The rule
  is strict: a romanised "Lee Min-ho" against a cast "Lee Min Ho" still
  parts at the hyphen, as "ho" is not in the name's case. 0.2.1 did not
  match it either, the scan's evidence is capitalised pairs, and extraction
  writes a name in the book's own form.
- The fold takes only the four dot forms seen or already named in O34, and
  the hyphen only its forms U+2010 and U+2011. Other forms wait for a book:
  U+2027, U+2219 and U+22C5 for the dot, U+FF0D FULLWIDTH HYPHEN-MINUS and
  U+FE63 SMALL HYPHEN-MINUS for the hyphen.
- The version raise to 0.2.2 is its own PR after this one, as for 0.2.1.

## Left to the builder

Where the hyphen rule sits beside `marks` and `some_of` in
`crates/haiyaku/src/lookup/mod.rs`, and which tests are unit tests and
which go in `tests/lookup.rs`.

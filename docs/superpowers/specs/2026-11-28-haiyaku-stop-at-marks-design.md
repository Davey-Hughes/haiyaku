# A look-up that stops at a mark between a name's words (O25)

## Why

`characters_named` compares a name's words with the words of the text and
never looks at what lies between them. Tapped at "Ned", "Thanks, Ned. Marsh
is waiting" names Ned Marsh through "Ned. Marsh" and hides Ned Hale.
taiyaku's character cards start a look-up at a word before the tap when a
name starting there reaches the tap, so they meet this often; a taiyaku test
records it as known wrong (`taiyaku-library`, `characters/tests.rs`,
`known_wrong_a_name_is_read_across_a_sentence_end_or_a_closing_quote`). The
owner decided on 2026-11-25 that taiyaku waits for haiyaku to fix it rather
than working around it.

## Decided by the owner (2026-11-28)

1. Between two words of a name, the text may hold white space and some of
   the marks the name itself holds in that place, in the name's order: none,
   all, or some with the rest left out. Any other character between them
   ends the match before the second word: a full stop, comma, semicolon,
   colon, question or exclamation mark, dash, ellipsis, quotation mark or
   bracket. So do the name's own marks out of their order.
2. A match that ends there does not empty the answer. The look-up answers
   with the longest match that ends at the word before the mark or earlier,
   as it does today for any name the text does not carry on. At "Ned. Marsh"
   that is every Ned, by the given name; taiyaku, reading on from "Ned"
   toward a tap on "Marsh", finds nothing that reaches the tap and falls
   back to the tapped word, which names every Marsh.
3. The rule replaces how `characters_named` matches today. Its signature
   stays as it is, with no new function or option, and the release is
   0.2.1.

The cases the owner approved:

| Text | Name in the cast | Today | With the rule |
|---|---|---|---|
| Ned. Marsh | Ned Marsh | matches | stops at the full stop |
| Ned, Marsh | Ned Marsh | matches | stops at the comma |
| “Ira,” Dunn | Ira Dunn | matches | stops at the comma |
| Mr. Marsh | Mr. Marsh | matches | matches |
| J. R. Reed | J. R. Reed | matches | matches |
| O'Brien | O’Brien | matches | matches |
| Mr Marsh | Mr. Marsh | matches | matches: fewer marks than the name is never a sentence's end |
| Mr. Marsh | Mr Marsh | matches | stops: the case the rule gives up |

## How the marks are compared (my calls)

- The marks between two words are the characters between them that are not
  white space. The text's marks there must be some of the name's, in the
  name's order: none, all, or some with the rest left out. Fewer marks than
  the name holds are never a sentence's end, and a full stop can pass only
  where the name already holds one.
- Typographic forms of one mark count as the same mark: the straight and
  curly single quotes, the second of which is the curly apostrophe (`'`
  U+2018 U+2019), the straight and curly double quotes (`"` U+201C
  U+201D), and the hyphen and its Unicode forms (`-` U+2010 U+2011). A
  book may typeset a name with a curly apostrophe where extraction wrote a
  straight one. The modifier letter apostrophe U+02BC is a letter to the
  word rule, so it never stands between two words.
- Between two words, Unicode's default-ignorable characters (the
  Default_Ignorable_Code_Point property) count as white space: the soft
  hyphen, the zero-width characters, the bidi controls and the variation
  selectors among them. A reader cannot see them, so they must not part a
  name the reader sees whole. Inside a word the word rule still parts the
  word at them (O35).
- White space includes a line break. Whether a name may run across a
  paragraph is the caller's business, by what text it hands over.
- A given name or a surname taken from a name ("Le Fay" on Morgan Le Fay)
  holds the marks the name holds between those words. A label matched as
  its own word, as 太郎 on 山田太郎, is one word and has no marks between
  words.

## Approaches considered

For telling a name's full stop from a sentence's:

- A list of titles, per language, whose full stop a name may cross. Every
  language needs its own list and none is complete. It is also needless: a
  title's full stop matters only when a name in the cast is written with
  one, since nothing else in the look-up matches a title.
- A guess from the word before the full stop, such as a short word or a
  lone capital being a title or an initial. "Ned." and "Ira." are short
  words, so this keeps the defect.
- The name carries its own marks (chosen): a name extraction wrote with a
  mark is read across that mark, and no other name is. It needs no list and
  works alike in every language, Korean included.

For the API:

- Replace today's matching (chosen). No caller wants a name read across a
  sentence's end, and haiyaku's default should be right for any caller.
- A separate mode a caller turns on, beside today's function. That leaves
  two behaviours to document and test, and a new caller starts with the
  known-wrong one.

## Goals, non-goals, anti-goals

Goals: every row of the table holds, and the cases taiyaku's known-wrong test
holds (a sentence's end, a closing quotation mark) stop, as does a comma.

Non-goals:

- O33, which character each mention names.
- Any change in taiyaku. Its lane comes after the release: take haiyaku
  0.2.1, turn the known-wrong test into one of the right answer, and add the
  comma case.
- The word rules of extraction and linking. `words.rs` keeps its one
  definition of a word.

Anti-goals, failures even if the defect is fixed:

- A name the cast writes with a mark stops matching where the text writes
  it the same way.
- Any change to a match of one word, to the Korean particles, to the case
  rule or to a family's plural, which all concern a name's last word and
  what follows it.
- A change to the public API's shape.

## Constraints

- Tests use invented names, in the style of `tests/lookup.rs`. No corpus
  text and no model run.
- The doc comment of `characters_named` states the rule. Comments say why,
  and nothing of the defect's history.
- `docs/status.md` closes O25, updates Next and records the rule under
  Decided.

## Left to the builder

- Where the comparison lives. Words are compared in the look-up's
  `length_in`; the name's marks come from its own text, which `words_of`
  already reads word by word.
- Which tests are unit tests and which go in `tests/lookup.rs`.
- The version raise to 0.2.1 is its own PR after this one merges, as
  `docs/releasing.md` describes, so that this PR makes one claim (my call;
  the owner may fold it in).

# Looking up a name at a tapped word

Readers should get the same character from either word of a known full
name. When a name is ambiguous, show the possible characters. A tap on
“Marsh” in “Ned Marsh” currently loses “Ned” if the reader passes only the
text starting at “Marsh”. A family member who appeared more recently can
then come first. The same problem occurs when the reader knows one Marsh
and has just encountered another.

## Approaches

Use the surrounding text to match a known name that covers the tap.
Keep alternatives when the text leaves a choice. Hiding every ambiguous
match would lose useful family lookups. Changing extraction alone would
still discard the given name to the left of the tap and would require new
runs. The context approach works with existing libraries.

## Reader contract

Add `characters_named_at(cast, text, offset)` alongside `characters_named`.
The caller supplies one block and the UTF-8 byte offset of the tapped
word's first letter or digit. A word starts where `word_spans` says it
does. An invalid offset, punctuation, or an offset inside a word yields
no result. Use only the supplied cast, normally from `cast_at_block` at
this position. Never consult later groups or the finished log to resolve
an ambiguity.

- Compare matches that cover the tapped word, including matches starting
  earlier. Use the existing rules for punctuation, case, particles,
  plurals and length. Prefer more words, then more bytes, then an exact
  spelling over a family plural. Measure bytes from each candidate's own
  start. Return the matched range in the original block.
- Return all distinct characters tied for the best match as possibilities.
  Preserve the existing display order. The first candidate carries no
  special confidence. This also applies to two characters sharing a full
  name. If different spans tie for one character, use its earliest start.
- A bare surname alone is weak evidence even with one known bearer.
  Return that character as a possibility. This includes a surname stored
  as a whole alias and a plural. When the cast knows only Ada Marsh,
  tapping “Marsh” in “Ned Marsh” must never select Ada automatically.
  A known “Ned Marsh” wins on either word. Do not invent a link between
  separate names, or infer a new character from capitalization.
- Ignore descriptions with neither a given name nor a surname label in
  this API, including primary descriptions. Filter before choosing the
  longest match so a longer description cannot hide an eligible name.
  This sacrifices some useful descriptions. A retained name on the same
  character can still match. Preserve the older API's description rules.

Return a single direct match only when there is one winning character
with evidence stronger than a bare surname. A reader can present possible
matches as choices, even when only one is known. These are lexical matches;
the library cannot establish the referent of every mention in prose.

## Scope and checks

Keep this Rust API available without default features. No new dependencies,
schema change, model calls, prompt changes or changes to `characters_named`.
Reader UI adoption is separate. O33's broader question of marking every
mention remains open. Errors in stored identities remain possible.

Use invented test data for shared names, ambiguous aliases, incomplete
casts, misleading descriptions and multibyte text. Recheck the private
eight-story sample offline: compare direct hits, possible matches and
misses separately. A wrong automatic selection changed to a list still
needs review if the right character is absent. Keep all corpus material
and run artifacts outside the repository.

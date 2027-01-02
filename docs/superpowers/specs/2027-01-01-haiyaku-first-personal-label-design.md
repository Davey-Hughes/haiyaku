# The first personal label on a displayed name

Extraction can record `Mrs Alder` as a description and later receive the
same text with `Alder` marked as a surname. The checker skips text the card
already carries. The appearance survives, but a reader still cannot look up
the surname.

## Approaches

Keep the first supported personal label on the displayed text. A broader
rule that rewrites existing labels or promotes stored aliases would have to
settle conflicting names and change which names can identify a returning
character. Guessing from a title or capital letter would make descriptions
searchable. Leave both out of this change.

## Decision

After resolving a returning character as usual, allow an exception to the
duplicate check for its exact displayed text, whether the reply supplies it
as the name or an alias. The displayed name must have neither a given name
nor a surname. The checked reply must supply at least one of them. Keep any
existing title and title sex, declining a conflicting upgrade. A different
spelling that compares equal after reduction remains a duplicate.

Require the name in the current chapter or group and check that the new
parts belong to the name. In particular, `Tone` inside `Stone` cannot make
the card searchable. A given name or surname cannot reuse the effective
title, whether spelled `Lt. Col.` or `LtCol`, or a word from any supplied
title spelling. A title can span word breaks and touch a syllabic character
without a space, as in `Dr. Col山田`. It protects every whole display word
it contains, even if it starts or ends inside another word. `Dr` inside
`Drake` is still not a title occurrence.
Compare whole words, allowing substrings within one word for labels ending
in Hangul, Han or kana. A substring can start at a syllabic character or
immediately after one; `Tone山田` cannot start inside `Stone山田`. Of these
supported placements, one entirely outside the title is enough, subject
to the title word rule above.
Keep the existing full-name ownership check. A failed upgrade must leave
an independently supported appearance intact.

Record one ordinary `Named` event with current evidence. The existing rank
rules then apply to lookup, future matching and merge order. Earlier casts
stay unchanged. If the same item supplies a valid upgrade and a strictly
fuller name, record the upgrade before that name takes over. Equal ranks
and other names keep their reply order. In a single-chapter story a label
learned in the second ten-block group is available at block 20. A bare
surname remains a possible match. A later omission cannot remove the label.
When a fuller name takes over, the old text stays in its original alias
order. If its earliest labelled record has only title information, the fold
prefers the earliest `Named` that gave the original entity's exact,
still-unlabelled display its first personal label. The fold checks that
entity's own display history in its book, regardless of when a merge happens
or which card survives. An `Alias` or an ordinary `Named` that changes the
display cannot qualify.
A qualifying upgrade fills missing title fields from the earlier alias
when they agree with the upgrade's title and personal labels. This includes
an earlier title sex recorded without a title string.
Without a qualifying upgrade, the first labelled record keeps precedence,
as does an earliest label that already has a personal part.

Keep the prompts, reply format, lookup rules and storage unchanged. No
backfill: existing extractions need replacement to benefit. If a reply
never supplies a personal label the card stays unlabelled.

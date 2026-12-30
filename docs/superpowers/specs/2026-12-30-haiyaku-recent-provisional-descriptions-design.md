# Recognizing an unnamed character across a group boundary

A courier knocks at the end of one ten-block group. The next group opens
with “I’m Nell, the courier.” The roster lists `c4` as “the courier” but
does not say when the courier arrived. If the model gives Nell a new ID,
the reader gets two cards for one person.

Sometimes Nell already has a card. The model can return to that card and
leave the courier’s card behind. The first call needs to consider both
possibilities when the text identifies someone.

## Approaches

Mark the unnamed characters first recorded in the preceding group. This
works even when someone arrived alone and has no companion in the
[earlier descriptions list](2026-12-30-haiyaku-provisional-roster-context-design.md).
It keeps the full roster available for a return after a gap.

Repeating the end of the preceding group could restore a turn of dialogue,
but the description may be several blocks further back. Repeating prose
also costs tokens and puts text outside the evidence window into the
request. An automatic match based on recency or a shared description
could join two different couriers. Leave the identity decision to the
model and keep the existing checks.

## What the first call sees

In the first provisional call, after any earlier description context and
before `Rules:`, add a separate hint when there are qualifying refs:

```text
Unnamed characters first recorded in the preceding group: c4, c9
```

Explain that the opening may continue a scene. When the current text
identifies a listed character by name, reuse that ref and give the name.
If the text establishes that two listed refs are one person, request
`same_as` with evidence from this group. Recency alone never establishes
identity, even with only one candidate. Keep distinct people separate.

For example, if the text introduces Nell as a second courier, she gets
her own ref. If she already has `c2` and the text identifies the courier
as that same Nell, the model can link `c2` and `c4`. Merely seeing `c4`
again calls for no link.

## Which refs qualify

Use only the accepted history of this story before the first call for
group `N`. For each listed survivor:

1. Take the earliest `Introduced` group among all original IDs now
   represented by that survivor. It must be `N - 1`. An appearance,
   alias or merge cannot make an older character recent.
2. Require the current shown name to have `Name::rank() == 0`. A title
   alone qualifies. A given name or surname acquired by naming or merging
   disqualifies the character.
3. List each qualifying ref once in roster order, separated by comma and
   space. No companion or relation is required.

Use group numbers even when the preceding group had no accepted events.
The hint expires after one group. Omit both the line and its instructions
when empty, including in group 1. The companion list remains independent:
either hint, both or neither can appear.

## Scope and checks

Keep the ten current blocks, two calls per group, evidence rules, reply
schemas, storage and reader cutoffs unchanged. Keep ordinary and reveal
requests byte-identical for identical inputs. Raise `PROMPT_VERSION` from
6 to 7. Keep request-based cache keys. Replacing a run can incur charges
for changed requests and for later requests affected by changed replies.
Existing cards stay as recorded until re-extraction.

Use invented text and recorded replies. Hold the current text, roster
rows and relations constant while varying the introduction group. Check
an isolated arrival, an empty intervening group, title and name changes,
merges in both directions, multiple candidates in roster order and all
four combinations of the two hints. Update the provisional golden and
keep the ordinary and reveal goldens unchanged.

Exercise reuse with a fuller name, an explicit join of two listed refs
and a genuinely new person. Check the cast before and after the boundary,
rejection of evidence found only in the preceding group, and independence
from the ending and completed log. Recorded replies verify what the model
sees and how the program handles its choices. Measuring missed returns,
duplicates and wrong joins requires a separately approved live comparison.

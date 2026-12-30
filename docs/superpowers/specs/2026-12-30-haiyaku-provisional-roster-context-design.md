# Remembering who appeared beside a description

In a single-chapter story, two people can each have a guide. A group
introduces Ada and “her guide”. Several groups later Bea asks “her guide”
for directions. The roster still lists the first guide, but it may have
lost the only clue tying that description to Ada. Reusing the first ID
puts Bea's guide's actions on the wrong card, even if neither guide ever
gets a name.

## Approaches

We chose to give the first call for a provisional group the IDs of other
characters recorded in the same block when a description first entered
the roster. The prompt already asks for evidence before reusing a
description. Stronger wording alone leaves out the earlier context.
Sending earlier passages would give more detail, but would repeat prose
on each call and expand the ten-block text window.

## What the first call sees

Keep the existing character and relation lists. When there are clues,
add a separate list before the rules. For example, if Ada is `c1` and
the guide is `c2`:

```text
Earlier descriptions (ref | other refs recorded in the same block):
c2 | c1
```

Explain that these IDs give context from the introduction group. Sharing
a block proves neither a relationship nor identity. A different companion
does not rule out a returning character. Reuse a description only when
the text supports continuity. If the person merits inclusion and the
only match is the description, request a fresh ID. Keep names for
distinct people off each other's alias lists. In the example, Bea's
guide can still be `c2` if the text says Ada lent Bea her guide.

## Which IDs to show

Use only accepted events from earlier groups of this story. For each
listed survivor whose shown name has `Name::rank() == 0` (neither given
name nor surname, even if titled):

1. For each original ID now belonging to that survivor, take the block
   where its `Introduced` evidence starts and the blocks of its `Alias`
   events in that same group. A second description in the introduction
   group can supply context missing from the first block.
2. Find `Introduced` and `Appeared` events starting in those blocks.
   Match both document and block. A relation, a later alias or a mention
   elsewhere in the group cannot add a companion.
3. Resolve the other IDs to their survivors as of this call. Keep only
   listed IDs, omit self, combine duplicates and use roster order for
   both rows and companions. Omit empty rows. Once a name outranks a
   description the character no longer gets a row.

Omit the section and its instructions when there are no rows. Leave the
choice of how to derive the rows from the roster's events to the builder.
The clues never create events or force the checker to accept or reject
an ID. Later groups still see accepted changes through the normal roster.

## Scope and checks

Keep ordinary prompts and the reveal prompt byte-identical for identical
inputs. Keep both calls per group, current-group evidence checks, reply
schemas, storage, reader cutoffs and lookup unchanged. Raise the shared
`PROMPT_VERSION` from 5 to 6. Keep the existing request-based cache keys:
changed prompts miss the cache, and changed replies can affect subsequent
requests, including reveals. Replacing a stored extraction can therefore
incur new charges. Existing cards stay as recorded until re-extracted.

Add an exact provisional prompt golden with invented characters. Keep
the current group and roster names identical while varying who appeared
beside the guide earlier; the clue must change. Vary later text and the
finished log; the provisional input must stay identical. Cover aliases
in and after the introduction group, equal block numbers in different
documents, merges, promotion to a name, empty clues and stable ordering.
With recorded replies check both separate guides and a supported return
after a long gap. Keep the ordinary and reveal goldens unchanged.

These checks establish what the model sees and what the program does
with its answer. The model can still pick the wrong person or create a
duplicate. Measuring that tradeoff requires a separately approved fresh
run comparing wrong assignments, aliases, missed returns and duplicates.

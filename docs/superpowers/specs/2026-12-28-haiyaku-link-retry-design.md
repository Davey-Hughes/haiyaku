# One more chance to link a character (O21)

When the model chooses no candidate, a later chapter can supply the
evidence that was missing even if it adds no new candidate. In the
seven-book English run, Sirius in Half-Blood Prince has new evidence in
chapter 2. By chapter 3 Kreacher's card lists Sirius Black twice.

## Approaches

The owner chose one extra call per later character. Asking at every
chapter with new evidence gives more chances to link but can charge for
most of a book (O22). Keeping the existing rule alone misses evidence
unless a later name brings a new candidate.

## Rule

Keep the usual calls for names that bring new candidates. After a
`NoneChosen` verdict, allow one extra call in the first later chapter
that adds a distinct usable quote for that character. A new name alone
does not qualify. Reuse the link check's minimum weight after removing
names. A rejected answer that chose a candidate does not earn a retry.

Give an ordinary call in that chapter priority: it already has the
chapter's evidence. If it chooses none, look for fresh evidence beyond
that chapter. A successful call always stops the search. Spending the
extra call leaves the ordinary new-candidate rule in place.

For the retry, reconsider previously offered candidates against the
character's names through that chapter. Keep the conflict, title and
relative checks. Use the existing prompt, quote limit, cache, report
and validation. Record a successful retry at the new evidence's chapter
and position. A reader at any earlier chapter still sees the separate
characters. No schema change, automatic merge by name or change to
existing stored links. Rerunning `link` can make new billable calls.

## Checks

Use invented logs and recorded replies to check the earliest qualifying
chapter, the one-call limit, ordinary calls, refusals, evidence checks,
the cache and the cast on each side of the link. The cached seven-book
run has no answer for the new call. It cannot establish what the model
would choose. No paid calls are approved.

use std::cmp::Reverse;

use super::{
    Candidate, Length, Mention, NamePart, Word, candidates, family_endings, particles, prepare_words, recency,
    word_spans, words_of,
};
use crate::fold::{Cast, Character};
use crate::words::{reduce, reduced_words, runs_on, written_words};

/// A mention with its location in the supplied block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct LocatedMention<'a> {
    /// UTF-8 byte offset of the match's first word.
    pub start: usize,
    /// The match covers `start..start + mention.len` in bytes.
    pub mention: Mention<'a>,
}

/// The characters a block names at a tapped word.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TapMatches<'a> {
    /// No eligible match covers the tapped word.
    None,
    /// One character is named by more than a bare surname.
    Direct(LocatedMention<'a>),
    /// One or more plausible characters, in display order without a preferred answer.
    Possible(Vec<LocatedMention<'a>>),
}

/// Find the characters a block names at the tapped word's UTF-8 byte offset.
///
/// Pass the whole block and the offset of the word's first letter or digit. An offset anywhere else
/// returns [`TapMatches::None`]. Only names in `cast` are tried; use a cast cut off at the reader's
/// position, such as the one from [`crate::cast_at_block`]. Names without a given name or surname label
/// are ignored. Other names follow the matching and display rules of [`super::characters_named`].
///
/// The longest match covering the tapped word wins. Tied characters and even a single character
/// matched by a bare surname are returned as [`TapMatches::Possible`]. A surname's family plural
/// counts as a bare surname even when stored as a whole name. The Korean family particle 네 is
/// outside the surname's range. A character with tied matches is shown once, with its earliest span.
pub fn characters_named_at<'a>(cast: &'a Cast, text: &str, offset: usize) -> TapMatches<'a> {
    let spans: Vec<_> = word_spans(text).collect();
    let Ok(tap) = spans.binary_search_by_key(&offset, |&(start, _)| start) else {
        return TapMatches::None;
    };
    let candidates: Vec<_> = cast
        .characters
        .iter()
        .map(|character| {
            let mut of = candidates(character);
            of.retain(|candidate| candidate.name.rank() > 0);
            (character, of)
        })
        .collect();
    let longest = candidates.iter().flat_map(|(_, of)| of).map(|candidate| candidate.written.len()).max();
    let Some(longest) = longest else {
        return TapMatches::None;
    };
    // A name of at most `longest` words must fit in this window to cover the tap.
    let first = (tap + 1).saturating_sub(longest);
    let end = tap.saturating_add(longest).min(spans.len());
    let words = prepare_words(text, spans[first..end].iter().copied());
    let best: Vec<_> =
        candidates.iter().filter_map(|(character, of)| best_covering(character, of, &words, tap - first)).collect();
    let Some(most) = best.iter().map(|(length, _)| *length).max() else {
        return TapMatches::None;
    };
    let mut matches: Vec<_> =
        best.into_iter().filter(|(length, _)| *length == most).map(|(_, located)| located).collect();

    match matches.as_slice() {
        [matched] if most.without_plural && !bare_surname(matched.mention) => TapMatches::Direct(*matched),
        _ => {
            // Stable, so characters last seen in the same chapter stay in cast order.
            matches.sort_by_key(|located| recency(cast, located.mention.character));
            TapMatches::Possible(matches)
        }
    }
}

fn best_covering<'a>(
    character: &'a Character,
    candidates: &[Candidate<'a>],
    words: &[Word],
    tap: usize,
) -> Option<(Length, LocatedMention<'a>)> {
    (0..=tap)
        .flat_map(|first| {
            let start = words[first].start;
            candidates.iter().filter(move |candidate| candidate.written.len() > tap - first).filter_map(
                move |candidate| {
                    let length = contextual_length(candidate, &words[first..], start)?;
                    let mention = Mention { character, name: candidate.name, part: candidate.part, len: length.bytes };
                    Some((length, LocatedMention { start, mention }))
                },
            )
        })
        // `min_by_key` keeps the first of equals: earliest start, then candidate order.
        .min_by_key(|(length, _)| Reverse(*length))
}

fn contextual_length(candidate: &Candidate<'_>, words: &[Word], start: usize) -> Option<Length> {
    let mut length = candidate.length_in(words, start)?;
    let Some((last, ending)) = stored_surname_ending(candidate) else {
        return Some(length);
    };
    if runs_on(last) {
        if ending.starts_with('네')
            && particles::follow(last, ending)
            && candidate.name.given.as_deref().and_then(|given| words_of(candidate.name, given)).is_none()
        {
            // Only the surname candidate may match: counting 네 as part of the name would
            // outrank the other bearers and let extra particles run on after it.
            return None;
        }
    } else {
        length.without_plural &= !family_endings(last, &reduce(last)).contains(&ending);
    }
    Some(length)
}

/// An ending stored as part of a whole name that otherwise spells its labelled surname.
fn stored_surname_ending<'a>(candidate: &'a Candidate<'_>) -> Option<(&'a str, &'a str)> {
    let (NamePart::Whole, Some(surname)) = (candidate.part, candidate.name.surname.as_deref()) else {
        return None;
    };
    let surname_words = written_words(surname);
    let (last, before) = surname_words.split_last()?;
    let (name_last, name_before) = candidate.reduced.split_last()?;
    let ending = name_last.strip_prefix(&reduce(last))?;
    (!ending.is_empty() && before.iter().map(|word| reduce(word)).eq(name_before.iter().map(String::as_str)))
        .then_some((last, ending))
}

fn bare_surname(mention: Mention<'_>) -> bool {
    match mention.part {
        NamePart::Surname => true,
        NamePart::Given => false,
        NamePart::Whole => mention
            .name
            .surname
            .as_deref()
            .is_some_and(|surname| reduced_words(&mention.name.text).eq(reduced_words(surname))),
    }
}

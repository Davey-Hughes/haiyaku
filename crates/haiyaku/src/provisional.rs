//! Group cutoffs measured in physical blocks from the start of a story.

use crate::log::{Event, EventBody, Position};
use crate::store::StoryLayout;
use crate::{Error, Result};

pub(crate) const GROUP_SIZE: usize = 10;
pub(crate) const ID_PREFIX: &str = "p:";

/// Within this stream `Event::chapter` is a one-based group number, while ids are roster-local.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Provisional {
    pub(crate) counts: Vec<u32>,
    pub(crate) events: Vec<Event>,
}

/// Separates every provisional entity reference from those in the completed log.
pub(crate) fn scope_ids(body: &mut EventBody) {
    match body {
        EventBody::Introduced { entity, .. }
        | EventBody::Named { entity, .. }
        | EventBody::Alias { entity, .. }
        | EventBody::Appeared { entity } => entity.insert_str(0, ID_PREFIX),
        EventBody::SameAs { entity, other } => {
            entity.insert_str(0, ID_PREFIX);
            other.insert_str(0, ID_PREFIX);
        }
        EventBody::Relation { from, to, .. } | EventBody::Overturned { from, to, .. } => {
            from.insert_str(0, ID_PREFIX);
            to.insert_str(0, ID_PREFIX);
        }
    }
}

pub(crate) fn group_count(blocks: usize) -> usize {
    // A group is useful only if there is still a block to tap after it.
    blocks.saturating_sub(1) / GROUP_SIZE
}

/// Counts blocks before `at`. The exact exclusive end gives the story length.
pub(crate) fn offset(layout: &StoryLayout, at: &Position) -> Result<usize> {
    let invalid = || Error::Invalid(format!("position {at:?} is outside the blocks of story {:?}", layout.id));
    let coordinates = |position: &Position| (position.document as usize, position.block);
    let has_block =
        |(document, block): (usize, u32)| layout.spine.get(document).is_some_and(|document| block < document.blocks);
    let start = coordinates(layout.chapter_starts.first().ok_or_else(invalid)?);
    let end = coordinates(&layout.end);
    let at = coordinates(at);
    let book_end = (layout.spine.len(), 0);
    if !has_block(start) || start >= end || !(end == book_end || has_block(end)) {
        return Err(Error::Invalid(format!("story {:?} has an invalid block range", layout.id)));
    }
    if at < start || at > end || !(at == end || has_block(at)) {
        return Err(invalid());
    }

    let (start_document, start_block) = start;
    let (document, block) = at;
    if document == start_document {
        return Ok((block - start_block) as usize);
    }

    let overflow = || Error::Invalid(format!("block count overflows for story {:?}", layout.id));
    let first_blocks = layout.spine[start_document].blocks - start_block;
    let blocks = layout.spine[start_document + 1..document]
        .iter()
        .try_fold(first_blocks as usize, |count, document| count.checked_add(document.blocks as usize))
        .ok_or_else(overflow)?;
    blocks.checked_add(block as usize).ok_or_else(overflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SpineLayout;

    fn story_layout() -> StoryLayout {
        StoryLayout {
            file: "a".repeat(64),
            id: "story".into(),
            block_version: 1,
            spine: vec![
                SpineLayout { path: "first.xhtml".into(), blocks: 14 },
                SpineLayout { path: "empty.xhtml".into(), blocks: 0 },
                SpineLayout { path: "last.xhtml".into(), blocks: 12 },
            ],
            chapter_starts: vec![Position { document: 0, block: 5 }],
            end: Position { document: 2, block: 11 },
        }
    }

    #[test]
    fn groups_stop_before_completion() {
        assert_eq!([0, 1, 9, 10, 11, 19, 20, 21, 264].map(group_count), [0, 0, 0, 0, 1, 1, 1, 2, 26]);
    }

    #[test]
    fn offset_counts_only_story_blocks() -> Result<()> {
        let mut layout = story_layout();
        assert_eq!(offset(&layout, &Position { document: 2, block: 1 })?, 10);
        assert_eq!(offset(&layout, &layout.end)?, 20);
        assert!(offset(&layout, &Position { document: 0, block: 4 }).is_err());
        assert!(offset(&layout, &Position { document: 1, block: 0 }).is_err());
        assert!(offset(&layout, &Position { document: 0, block: 14 }).is_err());
        assert!(offset(&layout, &Position { document: 3, block: 0 }).is_err());

        layout.end = Position { document: 3, block: 0 };
        assert_eq!(offset(&layout, &layout.end)?, 21);
        Ok(())
    }

    #[test]
    fn offset_within_one_document() -> Result<()> {
        let mut layout = story_layout();
        layout.end = Position { document: 0, block: 8 };
        assert_eq!(offset(&layout, &layout.chapter_starts[0])?, 0);
        assert_eq!(offset(&layout, &Position { document: 0, block: 7 })?, 2);
        assert_eq!(offset(&layout, &layout.end)?, 3);
        assert!(offset(&layout, &Position { document: 0, block: 9 }).is_err());
        Ok(())
    }

    #[test]
    fn offset_rejects_invalid_layout_end() {
        let mut layout = story_layout();
        for end in [
            Position { document: 0, block: 5 },
            Position { document: 1, block: 0 },
            Position { document: 2, block: 12 },
            Position { document: 3, block: 1 },
            Position { document: 4, block: 0 },
        ] {
            layout.end = end;
            assert!(offset(&layout, &layout.end).is_err(), "{:?}", layout.end);
        }
    }
}

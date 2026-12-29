//! Navigation and anchor lookup at the same positions the EPUB reader uses for evidence.

use std::collections::HashMap;
use std::path::Path;

use super::epub::{self, RawNavEntry, percent_decoded, target_path};
use super::xhtml::{Anchor, indexed_blocks};
use super::{Book, SpineDocument};
use crate::log::Position;
use crate::{Error, Result};

/// A navigation entry in the order it was written, before grouping into whole-document chapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavEntry {
    pub label: String,
    /// The archive-relative URI reference, including its fragment if it has one. Unlinked headings have
    /// no target. Invalid links stay in the outline for review.
    pub target: Option<String>,
    /// The index of the nearest ancestor entry, if any, in [`IndexedBook::entries`].
    pub parent: Option<usize>,
}

/// An EPUB with its nested navigation and an index of XHTML anchors.
#[derive(Debug)]
pub struct IndexedBook {
    book: Book,
    entries: Vec<NavEntry>,
    /// In spine order, including an empty map for each document without text.
    anchors: Vec<HashMap<String, Anchor>>,
}

impl IndexedBook {
    /// Opens an EPUB for review. A book without a usable table of contents still has its blocks and anchors.
    pub fn open(path: &Path) -> Result<Self> {
        let mut entries = Vec::new();
        let (book, anchors) = epub::open(
            path,
            indexed_blocks,
            |documents, anchors, source, raw| {
                let candidate: Vec<_> = raw.into_iter().map(|entry| navigation_entry(source, entry)).collect();
                let usable = candidate
                    .iter()
                    .filter_map(|entry| entry.target.as_deref())
                    .any(|target| resolve_target(documents, anchors, target).is_ok());
                if usable || entries.is_empty() {
                    entries = candidate;
                }
                usable
            },
            false,
        )?;
        Ok(Self { book, entries, anchors })
    }

    /// The EPUB's text and whole-document table of contents.
    pub fn book(&self) -> &Book {
        &self.book
    }

    /// The nested entries of the first table with a resolvable boundary, in the EPUB reader's preference
    /// order. If none resolves, the first nonempty outline remains available for review.
    pub fn entries(&self) -> &[NavEntry] {
        &self.entries
    }

    /// Resolves an archive-relative link to a zero-based document and block position. A link without a
    /// fragment points to the document's first block. Missing, ambiguous and non-boundary anchors give errors.
    pub fn resolve(&self, target: &str) -> Result<Position> {
        resolve_target(&self.book.documents, &self.anchors, target)
    }
}

fn resolve_target(documents: &[SpineDocument], anchors: &[HashMap<String, Anchor>], target: &str) -> Result<Position> {
    let invalid = |reason: &str| Error::Invalid(format!("navigation target {target:?}: {reason}"));
    let path = archive_path("", target).ok_or_else(|| invalid("invalid archive path"))?;
    let (document, spine) = documents
        .iter()
        .enumerate()
        .find(|(_, doc)| doc.path == path)
        .ok_or_else(|| invalid("document is not in the spine"))?;
    let block = if let Some((_, fragment)) = target.split_once('#') {
        let fragment = percent_decoded(fragment).ok_or_else(|| invalid("invalid fragment escape"))?;
        match anchors[document].get(&fragment) {
            Some(Anchor::Start(block)) => *block,
            Some(Anchor::MidText) => return Err(invalid("anchor is inside a block")),
            Some(Anchor::Duplicate) => return Err(invalid("duplicate anchor")),
            Some(Anchor::Dangling) => return Err(invalid("anchor has no following block")),
            None => return Err(invalid("missing anchor")),
        }
    } else {
        if spine.blocks.is_empty() {
            return Err(invalid("document has no blocks"));
        }
        0
    };
    let document = u32::try_from(document).map_err(|_| invalid("document ordinal out of range"))?;
    Ok(Position { document, block })
}

fn navigation_entry(source: &str, raw: RawNavEntry) -> NavEntry {
    let target = raw.target.map(|href| {
        let Some(path) = archive_path(source, &href) else { return href };
        let mut target = path.replace('%', "%25").replace('#', "%23").replace(':', "%3A");
        if let Some((_, fragment)) = href.split_once('#') {
            target.push('#');
            match percent_decoded(fragment) {
                Some(fragment) => target.push_str(&fragment.replace('%', "%25").replace('#', "%23")),
                None => target.push_str(fragment),
            }
        }
        target
    });
    NavEntry { label: raw.label, target, parent: raw.parent }
}

fn archive_path(source: &str, target: &str) -> Option<String> {
    let path = target.split_once('#').map_or(target, |(path, _)| path);
    if path.starts_with("//") || path.split('/').next().is_some_and(|part| part.contains(':')) {
        return None;
    }
    target_path(source, target).filter(|path| !path.is_empty())
}

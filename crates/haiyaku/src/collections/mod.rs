//! Local inspection and review of several stories in one EPUB.

mod check;
mod detect;
mod edit;
mod preflight;
mod toml;

use std::path::Path;

use crate::book::{Block, Book, IndexedBook, NavEntry};
use crate::{Error, Result};

pub use check::{ChapterReport, Choice, Extent, Gap, Report, ResolvedChapter, ResolvedStory, Selection, StoryReport};
pub use edit::{Boundary, Edit};
pub use preflight::{BatchConflict, BatchReport};

/// Version of the editable collection draft.
pub const FORMAT_VERSION: u32 = 1;
/// Version of the zero-based block coordinates used by the EPUB reader.
pub const BLOCK_VERSION: u32 = crate::store::BLOCK_VERSION;

/// An opened EPUB. Proposing a draft reads only the local navigation and text.
#[derive(Debug)]
pub struct Editor {
    book: IndexedBook,
}

impl Editor {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self { book: IndexedBook::open(path)? })
    }

    /// Returns the EPUB's original navigation, including unlinked headings and broken links.
    pub fn entries(&self) -> &[NavEntry] {
        self.book.entries()
    }

    /// The opened EPUB's metadata and text, in spine order.
    pub fn book(&self) -> &Book {
        self.book.book()
    }

    /// Suggests a division for review. Repeating this on the same EPUB gives the same entry ids.
    pub fn propose(&self) -> Draft {
        detect::propose(&self.book)
    }

    /// Returns a spine document's blocks, indexed from zero, using its path in the archive.
    pub fn blocks(&self, path: &str) -> Result<&[Block]> {
        self.book
            .book()
            .documents
            .iter()
            .find(|document| document.path == path)
            .map(|document| document.blocks.as_slice())
            .ok_or_else(|| Error::Invalid(format!("document {path:?} is not in the spine")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub format: u32,
    pub block_version: u32,
    pub sha256: String,
    pub stories: Vec<Story>,
    pub excluded: Vec<Excluded>,
    /// Saved explanations from detection. Use [`Editor::check`] for current diagnostics.
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Story {
    pub id: String,
    pub title: String,
    pub start: Target,
    /// The first block outside this story, or the end of the book.
    pub end: Target,
    pub chapters: Vec<ChapterDraft>,
    pub decision: Decision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterDraft {
    pub id: String,
    pub title: String,
    pub start: Target,
    pub decision: Decision,
}

/// Material suggested for exclusion, with an exclusive end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excluded {
    pub id: String,
    pub title: String,
    pub start: Target,
    pub end: Target,
    pub decision: Decision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An archive-relative URI reference, with or without a fragment.
    Anchor(String),
    /// A block in a spine document, using the exact archive path and a zero-based block number.
    Block {
        path: String,
        block: u32,
    },
    BookEnd,
    /// An unresolved boundary with no link to preserve.
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Pending,
    Kept,
    Excluded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    pub severity: Severity,
    pub entry: Option<String>,
    pub target: Option<Target>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IssueKind {
    NeedsDivision,
    AmbiguousGrouping,
    MixedVolume,
    BrokenTarget,
    MissingTarget,
    BoundaryOrder,
    UnassignedMaterial,
    SourceMismatch,
    VersionMismatch,
    InvalidId,
    PendingReview,
    EmptyRange,
    Overlap,
    ChapterGap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

//! Compare a checked draft with the library, without changing either.

use rusqlite::Connection;

#[cfg(feature = "extract")]
use super::ResolvedStory;
use super::{BLOCK_VERSION, Decision, IssueKind, Selection, StoryReport};
use crate::store::{
    SpineLayout, StoryLayout, has_book, in_snapshot, read_block_version, read_layout, read_spine, read_story_titles,
    story_key,
};
use crate::{Error, Result};

/// Compatibility of a checked selection with the stored collection at the time of the check.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BatchReport {
    /// Selected story ids that can be extracted, in selection order. Any conflict blocks the whole batch.
    pub ready: Vec<String>,
    /// Selected stories already extracted with these boundaries and titles, without replacement.
    pub skipped: Vec<String>,
    /// Incompatible changes, including those affecting stories outside the selection.
    pub conflicts: Vec<BatchConflict>,
    /// Completed stories outside the selection whose draft titles differ from the stored titles.
    pub unselected_title_changes: Vec<String>,
}

/// An incompatibility that must be resolved before extracting any story in the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchConflict {
    pub id: String,
    pub reason: String,
}

impl BatchReport {
    fn conflict(&mut self, id: &str, reason: impl Into<String>) {
        self.conflicts.push(BatchConflict { id: id.into(), reason: reason.into() });
    }

    #[cfg(feature = "extract")]
    pub(crate) fn require_compatible(&self) -> Result<()> {
        if self.conflicts.is_empty() {
            return Ok(());
        }
        let details: Vec<_> =
            self.conflicts.iter().map(|conflict| format!("story {:?}: {}", conflict.id, conflict.reason)).collect();
        Err(Error::Invalid(details.join("; ")))
    }
}

impl Selection<'_> {
    /// Check this selection and its full draft against a migrated library, in a read snapshot.
    ///
    /// A conflict blocks extraction even when it concerns an unselected story. `replace` permits
    /// refreshing selected logs and titles, but does not permit changing stored boundaries.
    /// This check does not reserve ranges against concurrent writes.
    ///
    /// # Errors
    ///
    /// Returns an error if the library cannot be read or its stored layout is inconsistent.
    pub fn preflight(&self, conn: &Connection, replace: bool) -> Result<BatchReport> {
        in_snapshot(conn, |conn| self.preflight_in(conn, replace))
    }

    pub(crate) fn preflight_in(&self, conn: &Connection, replace: bool) -> Result<BatchReport> {
        let mut report = BatchReport::default();
        let file = &self.editor().book().sha256;
        let spine = self.spine()?;
        let layouts = read_layout(conn, file)?;
        let spine_changed = if let Some(first) = layouts.first() {
            first.block_version != BLOCK_VERSION || first.spine != spine
        } else {
            read_spine(conn, file)?.is_some_and(|(version, stored)| version != BLOCK_VERSION || stored != spine)
        };
        let blocked = if has_book(conn, file)? {
            Some("the EPUB already has a log under its physical hash")
        } else if spine_changed {
            Some("the EPUB has a different stored block version or spine")
        } else {
            None
        };
        if let Some(reason) = blocked {
            for story in self.stories() {
                report.conflict(&story.id, reason);
            }
            return Ok(report);
        }

        for stored in &layouts {
            let Some(proposal) = self.completed_proposal(stored, &mut report) else { continue };
            let key = story_key(file, &stored.id)?;
            let (title, titles) = read_story_titles(conn, &key)?;
            if titles.len() != stored.chapter_starts.len() {
                return Err(Error::Invalid(format!("story {:?} has missing stored chapter titles", stored.id)));
            }
            let changed = proposal.title != title || included_chapters(proposal).map(|c| &c.title).ne(&titles);
            let selected = self.stories().iter().any(|story| story.id == stored.id);
            if changed {
                if !selected {
                    report.unselected_title_changes.push(stored.id.clone());
                } else if !replace {
                    report.conflict(&stored.id, "changed titles require --replace");
                }
            }
        }

        for story in self.stories() {
            let completed = layouts.iter().any(|stored| stored.id == story.id);
            if !completed {
                let key = story_key(file, &story.id)?;
                if key == *file || has_book(conn, &key)? || read_block_version(conn, &key)?.is_some() {
                    report.conflict(&story.id, "its story log key is already in use");
                }
            }
            if report.conflicts.iter().any(|conflict| conflict.id == story.id) {
                continue;
            }
            if completed && !replace {
                report.skipped.push(story.id.clone());
            } else {
                report.ready.push(story.id.clone());
            }
        }
        Ok(report)
    }

    fn completed_proposal(&self, stored: &StoryLayout, report: &mut BatchReport) -> Option<&StoryReport> {
        let proposal = self.proposals().iter().find(|story| story.id == stored.id);
        let Some(proposal) = proposal.filter(|story| story.decision != Decision::Excluded) else {
            report.conflict(&stored.id, "a completed story cannot be omitted or excluded");
            return None;
        };
        if !same_boundaries(proposal, stored) {
            report.conflict(&stored.id, "the boundaries of a completed story cannot change");
            return None;
        }
        if let Some(issue) = self
            .issues
            .iter()
            .find(|issue| issue.kind == IssueKind::Overlap && issue.entry.as_ref() == Some(&stored.id))
        {
            report.conflict(&stored.id, &issue.message);
            return None;
        }
        Some(proposal)
    }

    pub(crate) fn spine(&self) -> Result<Vec<SpineLayout>> {
        self.editor()
            .book()
            .documents
            .iter()
            .map(|doc| {
                let blocks = u32::try_from(doc.blocks.len())
                    .map_err(|_| Error::Invalid(format!("too many blocks in {:?}", doc.path)))?;
                Ok(SpineLayout { path: doc.path.clone(), blocks })
            })
            .collect()
    }

    #[cfg(feature = "extract")]
    pub(crate) fn layout(&self, story: &ResolvedStory, spine: Vec<SpineLayout>) -> StoryLayout {
        StoryLayout {
            file: self.editor().book().sha256.clone(),
            id: story.id.clone(),
            block_version: BLOCK_VERSION,
            spine,
            chapter_starts: story.chapters.iter().map(|chapter| chapter.range.start.clone()).collect(),
            end: story.range.end.clone(),
        }
    }
}

fn same_boundaries(proposal: &StoryReport, stored: &StoryLayout) -> bool {
    if proposal.start.as_ref() != stored.chapter_starts.first() || proposal.end.as_ref() != Some(&stored.end) {
        return false;
    }
    let ranges =
        included_chapters(proposal).map(|chapter| chapter.range.as_ref().map(|range| (&range.start, &range.end)));
    let starts = &stored.chapter_starts;
    ranges.eq(starts.iter().zip(starts.iter().skip(1).chain([&stored.end])).map(Some))
}

fn included_chapters(story: &StoryReport) -> impl Iterator<Item = &super::ChapterReport> {
    story.chapters.iter().filter(|chapter| chapter.decision != Decision::Excluded)
}

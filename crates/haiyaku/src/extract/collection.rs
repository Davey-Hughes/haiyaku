//! Extract each reviewed story as an independent log.

use std::path::Path;

use rusqlite::Connection;

use super::run::{extract_chapters, record};
use crate::book::{Book, ChapterText, PlacedBlock};
use crate::collections::{BatchReport, ResolvedChapter, Selection};
use crate::llm::Backend;
use crate::log::{Chapter, Position};
use crate::store::{require_foreign_keys, story_key, write_selected_story};
use crate::{Error, Result};

/// Options for extracting a checked collection selection.
#[derive(Debug, Clone)]
pub struct BatchOptions<'a> {
    /// Like [`super::Options::cache`], but stored under the story log key, with local chapter numbers.
    pub cache: Option<&'a Path>,
    /// When these stories were extracted, in RFC 3339 and UTC.
    pub extracted_at: &'a str,
    /// Extract completed selected stories again, allowing changed titles with the same boundaries.
    pub replace: bool,
}

/// Progress for one story in a batch.
#[derive(Debug, Clone, Copy)]
pub enum Progress<'a> {
    /// Both chapter calls and their checks finished. This run has not committed the story yet.
    Chapter { id: &'a str, chapter: &'a Chapter },
    /// The story's complete log and layout have committed.
    Completed { id: &'a str },
    /// A compatible log was already stored, possibly while this run was extracting the story.
    Skipped { id: &'a str },
}

/// Extract a checked selection, committing each ready story independently.
///
/// The full draft is checked against the library before calls and in each story's write
/// transaction. Stories skipped at preflight make no calls; a concurrent commit may
/// cause a skip after some work. `progress` reports each committed or skipped id even if
/// a later story fails. On success, `ready` lists the stories this run committed and
/// `skipped` includes both preflight skips and skips after concurrent commits.
///
/// # Errors
///
/// Returns an error for a library conflict, backend failure or I/O failure. The connection
/// must be migrated, outside a transaction and have foreign keys enabled.
pub fn extract_selection(
    conn: &mut Connection,
    selection: &Selection<'_>,
    backend: &dyn Backend,
    options: &BatchOptions<'_>,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<BatchReport> {
    if !conn.is_autocommit() {
        return Err(Error::Invalid("collection extraction needs a connection outside a transaction".into()));
    }
    require_foreign_keys(conn)?;
    let initial = selection.preflight(conn, options.replace)?;
    initial.require_compatible()?;
    let mut report =
        BatchReport { unselected_title_changes: initial.unselected_title_changes, ..BatchReport::default() };
    let book = selection.editor().book();
    let spine = selection.spine()?;
    for story in selection.stories() {
        if initial.skipped.contains(&story.id) {
            report.skipped.push(story.id.clone());
            progress(Progress::Skipped { id: &story.id });
            continue;
        }
        let key = story_key(&book.sha256, &story.id)?;
        let chapters: Vec<_> = story.chapters.iter().map(|chapter| chapter_text(book, chapter)).collect();
        let log = extract_chapters(
            record(&key, &story.title, &book.language, backend, options.extracted_at),
            book.document_rows(&[]),
            &chapters,
            backend,
            options.cache,
            &mut |chapter| progress(Progress::Chapter { id: &story.id, chapter }),
        )
        .map_err(|error| match error {
            Error::Model(cause) => Error::Model(format!("story {:?}: {cause}", story.id)),
            other => other,
        })?;
        let layout = selection.layout(story, spine.clone());
        if write_selected_story(conn, selection, &layout, &log, options.replace)? {
            report.ready.push(story.id.clone());
            progress(Progress::Completed { id: &story.id });
        } else {
            report.skipped.push(story.id.clone());
            progress(Progress::Skipped { id: &story.id });
        }
    }
    Ok(report)
}

fn chapter_text(book: &Book, chapter: &ResolvedChapter) -> ChapterText {
    let range = &chapter.range;
    let end = range.end.document + u32::from(range.end.block != 0);
    ChapterText {
        number: chapter.number,
        toc_entry: chapter.number,
        title: chapter.title.clone(),
        documents: range.start.document..end,
        blocks: range
            .blocks(book)
            .map(|(document, block, source)| PlacedBlock {
                at: Position { document, block },
                text: source.text.clone(),
            })
            .collect(),
    }
}

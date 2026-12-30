//! Story identity and immutable block ranges in a shared physical EPUB.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use super::book::{check_hash, check_log, is_stored, replace_log, write_log};
use super::{in_snapshot, provisional, require_foreign_keys, schema_version, sidecar::hex};
use crate::log::{BookLog, Position};
use crate::provisional::Provisional;
use crate::{Error, Result};

pub(crate) const BLOCK_VERSION: u32 = 1;

/// The path and block count of a document in a collection's spine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpineLayout {
    pub path: String,
    pub blocks: u32,
}

/// A completed story's layout. All positions are in the original EPUB.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryLayout {
    /// The physical EPUB's lowercase SHA-256.
    pub file: String,
    /// Stable id local to `file`.
    pub id: String,
    pub block_version: u32,
    /// All spine documents, indexed by their zero-based ordinal, even when empty.
    pub spine: Vec<SpineLayout>,
    /// Positions of the first blocks, in one-based chapter order. The first is the story start.
    pub chapter_starts: Vec<Position>,
    /// Exclusive end: the next physical block or `(spine.len(), 0)` at the end of the EPUB.
    pub end: Position,
}

/// A tap's exact position in a collection EPUB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tap<'a> {
    /// The physical EPUB's lowercase SHA-256, not a story's log key.
    pub file: &'a str,
    /// Exact path within the EPUB.
    pub document: &'a str,
    /// Zero-based block within the document.
    pub block: u32,
    /// Version of the block numbering used by the caller.
    pub version: u32,
}

/// The completed story covering a tap and the reader's cutoff within it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryAt {
    /// Stable local id within the physical EPUB.
    pub id: String,
    /// Log key for `read_book` or `series_holding`.
    pub key: String,
    /// Title of the stored story log.
    pub title: String,
    /// Number of story-local chapters that end at or before the tap.
    pub finished: u32,
}

/// Derives a story's log key from the physical EPUB hash and its stable local id.
///
/// # Errors
///
/// [`Error::Invalid`] if `file` is not 64 lowercase hex digits or `id` is empty.
pub fn story_key(file: &str, id: &str) -> Result<String> {
    check_hash(file)?;
    if id.is_empty() {
        return Err(Error::Invalid("story id must not be empty".into()));
    }
    let mut digest = Sha256::new();
    digest.update(b"haiyaku-story-v1\0");
    digest.update(file.as_bytes());
    digest.update(id.as_bytes());
    Ok(hex(&digest.finalize()))
}

/// Reads a physical file's completed layouts, ordered by story start, in one snapshot.
///
/// Returns an empty list for a file with no completed stories, including a standalone book
/// in a schema version 2 library.
///
/// # Errors
///
/// [`Error::Invalid`] for an invalid file hash or an inconsistent stored layout,
/// and [`Error::Sqlite`] if the database cannot be read.
pub fn read_layout(conn: &Connection, file: &str) -> Result<Vec<StoryLayout>> {
    check_hash(file)?;
    in_snapshot(conn, |conn| {
        if !conn.table_exists(Some("main"), "haiyaku_collection")? && schema_version(conn)? == Some(2) {
            return Ok(Vec::new());
        }
        let Some((version, spine)) = read_spine(conn, file)? else { return Ok(Vec::new()) };
        read_stories(conn, file, version, &spine)
    })
}

/// Resolves a collection tap without reopening the EPUB. Uncovered blocks (including unextracted stories)
/// return `Ok(None)`.
///
/// # Errors
///
/// [`Error::NotFound`] if the file has no stored collection layout or the path is absent;
/// [`Error::Invalid`] for a bad hash, version, block or inconsistent layout;
/// [`Error::Sqlite`] if the database cannot be read.
pub fn story_at(conn: &Connection, tap: &Tap<'_>) -> Result<Option<StoryAt>> {
    in_snapshot(conn, |conn| Ok(story_in_snapshot(conn, tap)?.map(|(story, _, _)| story)))
}

pub(crate) fn story_in_snapshot(conn: &Connection, tap: &Tap<'_>) -> Result<Option<(StoryAt, StoryLayout, Position)>> {
    check_hash(tap.file)?;
    if tap.version != BLOCK_VERSION {
        return Err(Error::Invalid(format!("unsupported block version {}", tap.version)));
    }
    let missing = || Error::NotFound(format!("collection file {}", tap.file));
    if !conn.table_exists(Some("main"), "haiyaku_collection")? {
        return Err(missing());
    }
    let (version, spine) = read_spine(conn, tap.file)?.ok_or_else(missing)?;
    if tap.version != version {
        return Err(Error::Invalid(format!("block version {} does not match stored version {version}", tap.version)));
    }
    let (document, blocks) = document_extent(&spine, tap.document)
        .ok_or_else(|| Error::NotFound(format!("document {} in collection file {}", tap.document, tap.file)))?;
    if tap.block >= blocks {
        return Err(Error::Invalid(format!("block {} is outside document {}", tap.block, tap.document)));
    }
    let at = Position { document, block: tap.block };
    let stories = read_stories(conn, tap.file, version, &spine)?;
    let Some(story) = stories.into_iter().find(|story| story.covers(&at, &at)) else { return Ok(None) };
    let key = story_key(tap.file, &story.id)?;
    let title = conn.query_row("SELECT title FROM main.haiyaku_book WHERE sha256 = ?1", [&key], |row| row.get(0))?;
    let resolved = StoryAt { id: story.id.clone(), key, title, finished: finished_at(&story, &at) };
    Ok(Some((resolved, story, at)))
}

/// Resolves a legacy document lookup in a collection. Only a standalone id may fall through to the old
/// document counting logic.
pub(super) fn collection_document_cut(conn: &Connection, book: &str, document: &str) -> Result<Option<(String, u32)>> {
    // Ordinary books can still be read from a v2 library.
    if !conn.table_exists(Some("main"), "haiyaku_collection")? {
        return Ok(None);
    }
    let source: Option<String> =
        conn.query_row("SELECT file FROM main.haiyaku_story WHERE book = ?1", [book], |row| row.get(0)).optional()?;
    let file = source.as_deref().unwrap_or(book);
    let missing = || Error::NotFound(format!("unambiguous document {document} in collection {file}"));
    let Some((version, spine)) = read_spine(conn, file)? else {
        return if source.is_some() { Err(missing()) } else { Ok(None) };
    };
    let (document, blocks) = document_extent(&spine, document).ok_or_else(missing)?;
    let first = Position { document, block: 0 };
    let last = Position { document, block: blocks.checked_sub(1).ok_or_else(missing)? };
    let stories = read_stories(conn, file, version, &spine)?;
    let story = stories.iter().find(|story| story.covers(&first, &last)).ok_or_else(missing)?;
    let key = story_key(file, &story.id)?;
    let finished = finished_at(story, &first);
    if finished != finished_at(story, &last) || (source.is_some() && key != book) {
        return Err(missing());
    }
    Ok(Some((key, finished)))
}

fn document_extent(spine: &[SpineLayout], path: &str) -> Option<(u32, u32)> {
    (0u32..).zip(spine).find_map(|(ordinal, document)| (document.path == path).then_some((ordinal, document.blocks)))
}

fn finished_at(story: &StoryLayout, at: &Position) -> u32 {
    // A containing story has started at least one chapter; the current one is still unread.
    (story.chapter_starts.partition_point(|start| coordinates(start) <= coordinates(at)) - 1) as u32
}

/// The stored boundaries for a story log, or `None` for a standalone log.
pub(super) fn layout_for_log(conn: &Connection, book: &str) -> Result<Option<StoryLayout>> {
    let source: Option<(String, String)> = conn
        .query_row("SELECT file, id FROM main.haiyaku_story WHERE book = ?1", [book], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((file, id)) = source else { return Ok(None) };
    read_layout(conn, &file)?
        .into_iter()
        .find(|story| story.id == id)
        .map(Some)
        .ok_or_else(|| Error::Invalid(format!("missing layout for story {id:?} in collection {file}")))
}

impl StoryLayout {
    // A story is contiguous, so covering both ends covers every intervening block.
    fn covers(&self, first: &Position, last: &Position) -> bool {
        coordinates(&self.chapter_starts[0]) <= coordinates(first) && coordinates(last) < coordinates(&self.end)
    }

    /// The one-based chapter that contains an evidence block, if this story covers it.
    pub(super) fn chapter_at(&self, at: &Position) -> Option<u32> {
        (self.covers(at, at) && has_block(self, at)).then(|| finished_at(self, at) + 1)
    }
}

/// Writes a completed story and its layout in one immediate transaction.
///
/// A story's boundaries and the file's spine cannot change once stored.
/// Identical logs are left alone. With `replace`, a changed log keeps its
/// place in reading orders and loses links to or from it, along with any
/// provisional stream stored for that story.
///
/// # Errors
///
/// [`Error::Invalid`] for invalid coordinates, a mismatched log, a key
/// collision, a conflict with a stored layout or standalone book, or a
/// changed log without `replace`. [`Error::ForeignKeysOff`] if foreign keys
/// are disabled, and [`Error::Sqlite`] if the transaction or a write fails.
pub fn write_story(conn: &mut Connection, layout: &StoryLayout, log: &BookLog, replace: bool) -> Result<()> {
    require_foreign_keys(conn)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    write_story_in(&tx, layout, log, replace, None)?;
    tx.commit()?;
    Ok(())
}

/// Rechecks the entire draft under the same write lock as the story write.
/// Returns `false` if another writer already completed this story and replacement was not requested.
#[cfg(all(feature = "collections", feature = "extract"))]
pub(crate) fn write_selected_story(
    conn: &mut Connection,
    selection: &crate::collections::Selection<'_>,
    layout: &StoryLayout,
    log: &BookLog,
    replace: bool,
    groups: Option<&Provisional>,
) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let report = selection.preflight_in(&tx, replace)?;
    report.require_compatible()?;
    let write = !report.skipped.contains(&layout.id);
    if write {
        write_story_in(&tx, layout, log, replace, groups)?;
    }
    tx.commit()?;
    Ok(write)
}

/// Checks and writes a story in the caller's immediate transaction with foreign keys on.
pub(super) fn write_story_in(
    conn: &Connection,
    layout: &StoryLayout,
    log: &BookLog,
    replace: bool,
    groups: Option<&Provisional>,
) -> Result<()> {
    check_story(layout, log)?;
    let key = &log.book.sha256;
    if has_book(conn, &layout.file)? {
        return Err(Error::Invalid(format!("file {} already has a log under its physical hash", layout.file)));
    }

    let stored_spine = read_spine(conn, &layout.file)?;
    if let Some((version, spine)) = &stored_spine {
        if *version != layout.block_version || *spine != layout.spine {
            return Err(Error::Invalid(format!("file {} has a different stored block version or spine", layout.file)));
        }
        let mut same_story = false;
        for stored in read_stories(conn, &layout.file, *version, spine)? {
            if stored.id == layout.id {
                if stored.chapter_starts != layout.chapter_starts || stored.end != layout.end {
                    return Err(Error::Invalid(format!(
                        "cannot change the boundaries of completed story {:?}",
                        layout.id
                    )));
                }
                same_story = true;
            } else if coordinates(&stored.chapter_starts[0]) < coordinates(&layout.end)
                && coordinates(&layout.chapter_starts[0]) < coordinates(&stored.end)
            {
                return Err(Error::Invalid(format!("story {:?} overlaps completed story {:?}", layout.id, stored.id)));
            }
        }
        if same_story {
            let same_log = is_stored(conn, log)?;
            if !same_log {
                if !replace {
                    return Err(Error::Invalid(format!("replacing story {:?} requires replace", layout.id)));
                }
                replace_log(conn, log)?;
            }
            if !same_log || groups.is_some() {
                provisional::replace_in(conn, layout, groups)?;
            }
            return Ok(());
        }
    }
    if key == &layout.file || has_book(conn, key)? || read_block_version(conn, key)?.is_some() {
        return Err(Error::Invalid(format!("story {:?} has a conflicting log key {key}", layout.id)));
    }
    if stored_spine.is_none() {
        insert_spine(conn, layout)?;
    }
    write_log(conn, log)?;
    insert_story(conn, layout, log)?;
    provisional::replace_in(conn, layout, groups)
}

/// Check that `hash` does not identify a collection EPUB or one of its story logs.
///
/// # Errors
///
/// [`Error::Invalid`] if the library already holds a collection or story under the key;
/// [`Error::Sqlite`] if the library cannot be read.
pub fn require_standalone(conn: &Connection, hash: &str) -> Result<()> {
    // A v2 library can still supply an ordinary sidecar without being migrated in place.
    if !conn.table_exists(Some("main"), "haiyaku_collection")? {
        return Ok(());
    }
    if read_block_version(conn, hash)?.is_some() {
        return Err(Error::Invalid(format!("file {hash} has a stored collection layout")));
    }
    let is_story: bool =
        conn.query_row("SELECT EXISTS (SELECT 1 FROM main.haiyaku_story WHERE book = ?1)", [hash], |row| row.get(0))?;
    if is_story {
        return Err(Error::Invalid(format!("log {hash} belongs to a story in a collection")));
    }
    Ok(())
}

pub(crate) fn has_book(conn: &Connection, key: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM main.haiyaku_book WHERE sha256 = ?1)", [key], |row| row.get(0))?)
}

fn coordinates(position: &Position) -> (u32, u32) {
    (position.document, position.block)
}

fn has_block(layout: &StoryLayout, at: &Position) -> bool {
    layout.spine.get(at.document as usize).is_some_and(|document| at.block < document.blocks)
}

fn check_coordinates(layout: &StoryLayout) -> Result<()> {
    if layout.block_version != BLOCK_VERSION {
        return Err(Error::Invalid(format!("unsupported block version {}", layout.block_version)));
    }
    let end = &layout.end;
    let book_end = end.document as usize == layout.spine.len() && end.block == 0;
    if !book_end && !has_block(layout, end) {
        return Err(Error::Invalid(format!("story {:?} has an out-of-range end", layout.id)));
    }
    if layout.chapter_starts.is_empty() {
        return Err(Error::Invalid(format!("story {:?} has no chapters", layout.id)));
    }
    for (start, end) in layout.chapter_starts.iter().zip(layout.chapter_starts.iter().skip(1).chain([end])) {
        if !has_block(layout, start) || coordinates(start) >= coordinates(end) {
            return Err(Error::Invalid(format!(
                "story {:?} has an empty, backwards or out-of-range chapter",
                layout.id
            )));
        }
    }
    Ok(())
}

pub(super) fn check_story(layout: &StoryLayout, log: &BookLog) -> Result<()> {
    let key = story_key(&layout.file, &layout.id)?;
    if key != log.book.sha256 {
        return Err(Error::Invalid(format!("story {:?} has a log key other than {key}", layout.id)));
    }
    check_coordinates(layout)?;
    check_log(log)?;
    if log.chapters.len() != layout.chapter_starts.len() {
        return Err(Error::Invalid(format!(
            "story {:?} has a different number of chapters in its log and layout",
            layout.id
        )));
    }
    let mut ordinals = HashSet::new();
    if log.documents.len() != layout.spine.len()
        || log.documents.iter().any(|doc| {
            doc.chapter.is_some()
                || !ordinals.insert(doc.ordinal)
                || !layout.spine.get(doc.ordinal as usize).is_some_and(|physical| physical.path == doc.path)
        })
    {
        return Err(Error::Invalid(format!(
            "documents in the log for story {:?} do not match the physical spine",
            layout.id
        )));
    }
    for event in &log.events {
        let in_chapter = event.chapter.checked_sub(1).is_some_and(|index| {
            let index = index as usize;
            let Some(start) = layout.chapter_starts.get(index) else { return false };
            let end = layout.chapter_starts.get(index + 1).unwrap_or(&layout.end);
            coordinates(start) <= coordinates(&event.at) && coordinates(&event.at) < coordinates(end)
        });
        if !in_chapter || !has_block(layout, &event.at) {
            return Err(Error::Invalid(format!(
                "event {} of story {:?} is outside chapter {}",
                event.seq, layout.id, event.chapter
            )));
        }
    }
    Ok(())
}

pub(crate) fn read_block_version(conn: &Connection, file: &str) -> Result<Option<u32>> {
    Ok(conn
        .query_row("SELECT block_version FROM main.haiyaku_collection WHERE file = ?1", [file], |row| row.get(0))
        .optional()?)
}

pub(crate) fn read_spine(conn: &Connection, file: &str) -> Result<Option<(u32, Vec<SpineLayout>)>> {
    let Some(version) = read_block_version(conn, file)? else { return Ok(None) };
    let mut stmt = conn.prepare(
        "SELECT ordinal, path, blocks FROM main.haiyaku_collection_document WHERE file = ?1 ORDER BY ordinal",
    )?;
    let mut rows = stmt.query([file])?;
    let mut spine = Vec::new();
    while let Some(row) = rows.next()? {
        let ordinal: u32 = row.get(0)?;
        if ordinal as usize != spine.len() {
            return Err(Error::Invalid(format!("file {file} has missing spine ordinals")));
        }
        spine.push(SpineLayout { path: row.get(1)?, blocks: row.get(2)? });
    }
    Ok(Some((version, spine)))
}

#[cfg(feature = "collections")]
pub(crate) fn read_story_titles(conn: &Connection, key: &str) -> Result<(String, Vec<String>)> {
    let title = conn.query_row("SELECT title FROM main.haiyaku_book WHERE sha256 = ?1", [key], |row| row.get(0))?;
    let titles = conn
        .prepare("SELECT title FROM main.haiyaku_chapter WHERE book = ?1 ORDER BY number")?
        .query_map([key], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((title, titles))
}

fn read_stories(conn: &Connection, file: &str, block_version: u32, spine: &[SpineLayout]) -> Result<Vec<StoryLayout>> {
    let mut stories = Vec::new();
    let mut stmt = conn.prepare("SELECT id, book, end_document, end_block FROM main.haiyaku_story WHERE file = ?1")?;
    let mut starts =
        conn.prepare("SELECT number, document, block FROM main.haiyaku_story_chapter WHERE book = ?1 ORDER BY number")?;
    let mut rows = stmt.query([file])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let key: String = row.get(1)?;
        if story_key(file, &id)? != key {
            return Err(Error::Invalid(format!("story {id:?} has an inconsistent stored log key")));
        }
        let mut chapter_starts = Vec::new();
        let mut chapters = starts.query([key])?;
        while let Some(chapter) = chapters.next()? {
            let number: u32 = chapter.get(0)?;
            if number as usize != chapter_starts.len() + 1 {
                return Err(Error::Invalid(format!("story {id:?} has missing chapter starts")));
            }
            chapter_starts.push(Position { document: chapter.get(1)?, block: chapter.get(2)? });
        }
        let layout = StoryLayout {
            file: file.into(),
            id,
            block_version,
            spine: spine.to_vec(),
            chapter_starts,
            end: Position { document: row.get(2)?, block: row.get(3)? },
        };
        check_coordinates(&layout)?;
        stories.push(layout);
    }
    stories.sort_by_key(|story| coordinates(&story.chapter_starts[0]));
    for pair in stories.windows(2) {
        if coordinates(&pair[0].end) > coordinates(&pair[1].chapter_starts[0]) {
            return Err(Error::Invalid(format!(
                "stories {:?} and {:?} overlap in collection {file}",
                pair[0].id, pair[1].id
            )));
        }
    }
    Ok(stories)
}

fn insert_spine(conn: &Connection, layout: &StoryLayout) -> Result<()> {
    conn.execute(
        "INSERT INTO main.haiyaku_collection (file, block_version) VALUES (?1, ?2)",
        params![layout.file, layout.block_version],
    )?;
    let mut insert = conn.prepare(
        "INSERT INTO main.haiyaku_collection_document (file, ordinal, path, blocks) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (ordinal, document) in (0u32..).zip(&layout.spine) {
        insert.execute(params![layout.file, ordinal, document.path, document.blocks])?;
    }
    Ok(())
}

fn insert_story(conn: &Connection, layout: &StoryLayout, log: &BookLog) -> Result<()> {
    let key = &log.book.sha256;
    conn.execute(
        "INSERT INTO main.haiyaku_story (file, id, book, end_document, end_block) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![layout.file, layout.id, key, layout.end.document, layout.end.block],
    )?;
    let mut insert =
        conn.prepare("INSERT INTO main.haiyaku_story_chapter (book, number, document, block) VALUES (?1, ?2, ?3, ?4)")?;
    for (chapter, start) in log.chapters.iter().zip(&layout.chapter_starts) {
        insert.execute(params![key, chapter.number, start.document, start.block])?;
    }
    Ok(())
}

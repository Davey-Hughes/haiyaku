//! `haiyaku extract`: list a book's contents, or extract its chapters or reviewed stories.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::ArgGroup;
use haiyaku::Error;
use haiyaku::book::Book;
use haiyaku::collections::{Choice, Editor};
use haiyaku::extract::{BatchOptions, GroupProgress, Options, Progress, extract_book, extract_selection_with_groups};
use haiyaku::llm::{Backend, Settings, backend};
use haiyaku::log::Chapter;
use haiyaku::store::{read_book, require_standalone, write_book};
use rusqlite::Connection;

use crate::paths::{self, Env};
use crate::{Failure, clock, open_database, say, tell};

#[derive(Debug, clap::Args)]
#[command(
    group(ArgGroup::new("extraction_mode").args(["chapters", "collection"])),
    group(ArgGroup::new("collection_selection").args(["story", "all_stories"]))
)]
pub struct Args {
    /// The book, an EPUB
    book: PathBuf,
    /// The entries of the table of contents to extract, as A-B or one number, numbered as the listing without
    /// this option numbers them. A run replaces the book's stored log, which takes --replace when there is one
    #[arg(long, value_name = "A-B", value_parser = entries)]
    chapters: Option<Entries>,
    /// A reviewed collection draft for this EPUB
    #[arg(long, value_name = "FILE", requires = "collection_selection")]
    collection: Option<PathBuf>,
    /// Extract one story by its stable id from the draft
    #[arg(long, value_name = "ID", requires = "collection")]
    story: Option<String>,
    /// Extract every non-excluded story in the draft
    #[arg(long, requires = "collection")]
    all_stories: bool,
    /// The model: claude (Sonnet), claude:MODEL, ollama:MODEL, openai:BASE_URL#MODEL, or replay:DIR for the
    /// replies recorded in DIR. A replay hands out its replies in the order of the calls, so a rerun that finds
    /// chapters in the cache gives the first chapter it calls for the first reply, not the one recorded for
    /// that chapter: rerun a replay with --no-cache
    #[arg(long, value_name = "SPEC", default_value = "claude", requires = "extraction_mode")]
    backend: String,
    /// How long one call to the model may take
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 600,
        value_parser = clap::value_parser!(u64).range(1..),
        requires = "extraction_mode"
    )]
    timeout: u64,
    /// Keep no cache: no reply is read from it or kept in it, so every chapter calls the model, and no rejected
    /// items are written to it
    #[arg(long, requires = "extraction_mode")]
    no_cache: bool,
    /// Re-extract stored logs, dropping their series links when the logs change
    #[arg(long, requires = "extraction_mode")]
    replace: bool,
}

/// Entries `first` to `last` of a table of contents, both included.
#[derive(Debug, Clone, Copy)]
struct Entries {
    first: u32,
    last: u32,
}

/// `A-B`, or one number `N` for `N-N`. Whether the book has those entries is checked against the book.
fn entries(text: &str) -> Result<Entries, String> {
    let (first, last) = text.split_once('-').unwrap_or((text, text));
    let number = |part: &str| part.trim().parse().map_err(|_| "expected A-B, as in 1-12, or one number".to_owned());
    Ok(Entries { first: number(first)?, last: number(last)? })
}

/// Lists the table of contents or extracts the requested entries or stories into `db`.
pub fn run(args: &Args, db: Option<&Path>, env: Env<'_>) -> Result<(), Failure> {
    if let Some(path) = &args.collection {
        return run_collection(args, path, db, env);
    }
    // The library's error says what is wrong with the file, not which file it is.
    let book = Book::open(&args.book).map_err(|error| Failure(format!("{}: {error}", args.book.display())))?;
    let Some(Entries { first, last }) = args.chapters else { return list(&book) };
    // Before anything is built or written, so that a range the book does not have costs nothing and leaves
    // nothing behind.
    book.chapters(first, last)?;
    let database = database_path(db, env)?;
    let cache = cache_path(args, env)?;
    // Opened, and the book looked for, before the backend is built: a database that cannot be written, or
    // that holds the book already, fails the run before a call is paid for.
    let mut conn = open_database(&database)?;
    require_standalone(&conn, &book.sha256)?;
    if !args.replace && holds(&conn, &book.sha256)? {
        return Err(Failure(format!(
            "{} already holds {}: run with --replace to replace its stored log",
            database.display(),
            args.book.display()
        )));
    }
    let backend = extraction_backend(args, env)?;
    let extracted_at = clock::now();
    let options = Options { first, last, cache: cache.as_deref(), extracted_at: &extracted_at };
    // A progress line that cannot be written does not stop a run whose chapters are paid for: the first such
    // failure is held, and is the command's once the log is stored.
    let mut unsaid = None;
    let log = extract_book(&book, backend.as_ref(), &options, &mut |chapter| {
        if unsaid.is_none() {
            unsaid = tell(&progress(chapter)).err();
        }
    })?;
    // The run's one stored write, in one transaction: a run that fails before it leaves every book's rows as they were.
    write_book(&mut conn, &log)?;
    say(&totals(&log.chapters))?;
    unsaid.map_or(Ok(()), Err)
}

fn run_collection(args: &Args, path: &Path, db: Option<&Path>, env: Env<'_>) -> Result<(), Failure> {
    let editor = Editor::open(&args.book).map_err(|error| Failure(format!("{}: {error}", args.book.display())))?;
    let at_draft = |error: &dyn std::fmt::Display| Failure(format!("{}: {error}", path.display()));
    let text = fs::read_to_string(path).map_err(|error| at_draft(&error))?;
    let draft = editor.resume(&text).map_err(|error| at_draft(&error))?;
    let choice = args.story.clone().map_or(Choice::All, Choice::One);
    let selection = editor.select(&draft, choice).map_err(|error| at_draft(&error))?;
    let mut conn = open_database(&database_path(db, env)?)?;
    let report = selection.preflight(&conn, args.replace)?;
    if !report.conflicts.is_empty() {
        for conflict in report.conflicts {
            tell(&format!("Story {}: {}", conflict.id, conflict.reason))?;
        }
        return Err(Failure(format!("{}: collection conflicts with the library", path.display())));
    }
    for id in report.unselected_title_changes {
        tell(&format!("Pending title changes for {id}; stored titles kept"))?;
    }
    for id in &report.skipped {
        tell(&story_progress(Progress::Skipped { id }))?;
    }
    if report.ready.is_empty() {
        return Ok(());
    }
    let total =
        report.ready.iter().map(|id| selection.estimated_calls(id).expect("ready story is selected")).sum::<usize>();
    let ordinary = 2 * selection
        .stories()
        .iter()
        .filter(|story| report.ready.contains(&story.id))
        .map(|story| story.chapters.len())
        .sum::<usize>();
    let extra = total - ordinary;
    tell(&format!("Ready: {total} model calls ({extra} provisional; before retries and cache hits)"))?;
    let cache = cache_path(args, env)?;
    let backend = extraction_backend(args, env)?;
    let extracted_at = clock::now();
    let options = BatchOptions { cache: cache.as_deref(), extracted_at: &extracted_at, replace: args.replace };
    let unsaid = RefCell::new(None);
    let report_progress = |line: String| {
        let mut unsaid = unsaid.borrow_mut();
        if unsaid.is_none() {
            *unsaid = tell(&line).err();
        }
    };
    extract_selection_with_groups(
        &mut conn,
        &selection,
        backend.as_ref(),
        &options,
        &mut |event| {
            // The library rechecks for skips, including stories another writer just completed.
            if matches!(&event, Progress::Skipped { id } if report.skipped.iter().any(|reported| reported == id)) {
                return;
            }
            report_progress(story_progress(event));
        },
        &mut |group| report_progress(group_progress(&group)),
    )?;
    unsaid.into_inner().map_or(Ok(()), Err)
}

fn group_progress(group: &GroupProgress<'_>) -> String {
    format!(
        "{}: group {}, blocks {:?}: {:.1} s, {} kept, {} rejected, {}",
        group.id,
        group.number,
        group.blocks,
        group.seconds,
        group.kept,
        group.rejected,
        cost(group.cost_usd),
    )
}

fn story_progress(event: Progress<'_>) -> String {
    match event {
        Progress::Chapter { id, chapter } => format!("{id}: {}", progress(chapter)),
        Progress::Completed { id } => format!("Completed {id}"),
        Progress::Skipped { id } => format!("Skipped {id}: already extracted"),
    }
}

fn database_path(db: Option<&Path>, env: Env<'_>) -> Result<PathBuf, Failure> {
    db.map_or_else(|| paths::database(env), |path| Ok(path.to_owned()))
}

fn cache_path(args: &Args, env: Env<'_>) -> Result<Option<PathBuf>, Failure> {
    if args.no_cache { Ok(None) } else { paths::cache(env).map(Some) }
}

fn extraction_backend(args: &Args, env: Env<'_>) -> Result<Box<dyn Backend>, Failure> {
    let settings = Settings {
        timeout: Duration::from_secs(args.timeout),
        ollama_host: env("OLLAMA_HOST").map(|host| host.to_string_lossy().into_owned()),
        ..Settings::default()
    };
    Ok(backend(&args.backend, &settings)?)
}

/// Whether the database holds a log of the book whose file hashes to `sha256`.
fn holds(conn: &Connection, sha256: &str) -> Result<bool, Failure> {
    match read_book(conn, sha256) {
        Ok(_) => Ok(true),
        Err(Error::NotFound(_)) => Ok(false),
        // Rows of the book that no longer read back as a log are still rows a run would replace.
        Err(Error::Invalid(_)) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// A line for each entry of the table of contents, with its number, label, documents and characters of text,
/// then a line saying how to choose the entries to extract.
fn list(book: &Book) -> Result<(), Failure> {
    let count = u32::try_from(book.toc.len()).unwrap_or(u32::MAX);
    let width = count.to_string().len();
    let mut lines = Vec::new();
    for chapter in book.chapters(1, count)? {
        let documents = chapter.documents.len();
        let characters = chapter.text().chars().count();
        lines.push(format!(
            "{:>width$}  {}  ({}, {})",
            chapter.toc_entry,
            chapter.title,
            counted(documents, "document"),
            counted(characters, "character"),
        ));
    }
    lines.push("Pick the entries the story runs over, without front or back matter, with --chapters A-B.".into());
    say(&lines.join("\n"))
}

/// A finished chapter's line. Its number counts from the first entry extracted and its entry from the start
/// of the table of contents, which is what the listing shows, so the line gives both.
fn progress(chapter: &Chapter) -> String {
    format!(
        "{} (entry {}) {}: {:.1} s, {} kept, {} rejected, {}",
        chapter.number,
        chapter.toc_entry,
        chapter.title,
        chapter.seconds,
        chapter.kept,
        chapter.rejected,
        cost(chapter.cost_usd),
    )
}

/// What the run came to over all its chapters.
fn totals(chapters: &[Chapter]) -> String {
    let kept: u64 = chapters.iter().map(|chapter| u64::from(chapter.kept)).sum();
    let rejected: u64 = chapters.iter().map(|chapter| u64::from(chapter.rejected)).sum();
    let seconds: f64 = chapters.iter().map(|chapter| chapter.seconds).sum();
    // One chapter whose cost is not known makes the sum unknown: the costs that are known would read as the
    // whole.
    let cost_usd: Option<f64> = chapters.iter().map(|chapter| chapter.cost_usd).sum();
    format!(
        "{}, {kept} kept, {rejected} rejected, {seconds:.1} s, {}",
        counted(chapters.len(), "chapter"),
        cost(cost_usd)
    )
}

/// A cost as the run's totals write it: in dollars to the hundredth of a cent, or `cost unknown`.
pub fn cost(cost_usd: Option<f64>) -> String {
    cost_usd.map_or_else(|| "cost unknown".to_owned(), |usd| format!("${usd:.4}"))
}

/// `count` and `noun`, plural unless `count` is 1.
pub fn counted(count: usize, noun: &str) -> String {
    if count == 1 { format!("1 {noun}") } else { format!("{count} {noun}s") }
}

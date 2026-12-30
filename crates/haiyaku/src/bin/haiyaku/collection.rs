//! File and terminal access for the library's local collection editor.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use clap::ArgGroup;
use haiyaku::collections::{Editor, Extent, IssueKind, Report, Severity, Target};

use super::{Failure, say};

#[derive(Debug, clap::Args)]
#[command(group(ArgGroup::new("mode").required(true).args(["out", "check", "blocks"])))]
pub(super) struct Args {
    #[arg(value_name = "EPUB")]
    epub: PathBuf,
    /// Write a new editable TOML draft; refuse to overwrite an existing file
    #[arg(long, value_name = "TOML")]
    out: Option<PathBuf>,
    /// Check a saved draft against this EPUB and report outstanding issues
    #[arg(long, value_name = "TOML")]
    check: Option<PathBuf>,
    /// List numbered text blocks in a spine document (use its exact archive path)
    #[arg(long, value_name = "DOCUMENT")]
    blocks: Option<String>,
}

pub(super) fn run(args: &Args) -> Result<(), Failure> {
    let editor = Editor::open(&args.epub)?;
    if let Some(path) = &args.out {
        let text = editor.propose().to_toml()?;
        write_draft(path, |file| file.write_all(text.as_bytes()))
            .map_err(|error| Failure(format!("{}: {error}", path.display())))?;
        say(&format!("Wrote collection draft: {}", path.display()))?;
    } else if let Some(path) = &args.check {
        let text = fs::read_to_string(path).map_err(|error| Failure(format!("{}: {error}", path.display())))?;
        let draft = editor.resume(&text).map_err(|error| Failure(format!("{}: {error}", path.display())))?;
        let report = editor.check(&draft);
        print_report(&report)?;
        if report.issues.iter().any(|issue| issue.severity == Severity::Error) {
            return Err(Failure(format!("{}: collection draft has outstanding errors", path.display())));
        }
    } else if let Some(path) = &args.blocks {
        for (number, block) in editor.blocks(path)?.iter().enumerate() {
            say(&format!("{number} {:?}: {}", block.kind, block.text))?;
        }
    }
    Ok(())
}

fn write_draft(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let directory = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Stage beside the destination so publishing needs no cross-filesystem copy.
    let mut draft = tempfile::NamedTempFile::new_in(directory)?;
    write(draft.as_file_mut())?;
    draft.persist_noclobber(path)?;
    Ok(())
}

fn print_report(report: &Report) -> Result<(), Failure> {
    say("EPUB navigation:")?;
    let mut depths = Vec::with_capacity(report.outline.len());
    for entry in &report.outline {
        let depth = entry.parent.map_or(0, |parent| depths[parent] + 1);
        depths.push(depth);
        let indent = "  ".repeat(depth);
        say(&format!("{indent}nav {:?}: {}", entry.label, entry.target.as_deref().unwrap_or("unlinked")))?;
    }
    say("Draft stories (zero-based document:block, exclusive ends):")?;
    for story in &report.stories {
        say(&format!(
            "story [{}] {:?} ({:?}): {}",
            story.id,
            story.title,
            story.decision,
            range(story.extent().as_ref())
        ))?;
        for chapter in &story.chapters {
            say(&format!(
                "  chapter [{}] {:?} ({:?}): {}; {} characters",
                chapter.id,
                chapter.title,
                chapter.decision,
                range(chapter.range.as_ref()),
                chapter.characters
            ))?;
        }
    }
    for gap in &report.gaps {
        say(&format!(
            "gap [{}] ({:?}): {}",
            gap.entry.as_deref().unwrap_or("unassigned"),
            gap.decision,
            range(Some(&gap.range))
        ))?;
    }
    let mut possible_overlaps = BTreeMap::new();
    for issue in &report.issues {
        // Only the repeated possible-story-overlap message names the same unresolved
        // story in every affected row. Confirmed overlaps and boundary errors stay separate.
        if issue.kind == IssueKind::Overlap
            && issue.severity == Severity::Error
            && issue.message.starts_with("Story \"")
            && issue.message.ends_with("\" has an unknown or invalid extent that could overlap.")
        {
            *possible_overlaps.entry(issue.message.as_str()).or_insert(0) += 1;
            continue;
        }
        let entry = issue.entry.as_deref().map_or_else(String::new, |id| format!(" [{id}]"));
        let target = match &issue.target {
            Some(Target::Anchor(anchor)) => format!(" at {anchor:?}"),
            Some(Target::Block { path, block }) => format!(" at {path:?} block {block}"),
            Some(Target::BookEnd) => " at end of book".into(),
            Some(Target::Missing) | None => String::new(),
        };
        say(&format!("{:?} {:?}{entry}{target}: {}", issue.severity, issue.kind, issue.message))?;
    }
    for (message, count) in possible_overlaps {
        let stories = if count == 1 { "story" } else { "stories" };
        say(&format!("Error Overlap: {message} Review its boundaries ({count} affected {stories})."))?;
    }
    say(&format!("Estimated model calls: {} (before retries and cache hits)", report.estimated_calls))?;
    say(&format!("Provisional calls: {}", report.provisional_calls()))
}

fn range(extent: Option<&Extent>) -> String {
    extent.map_or_else(
        || "unresolved".into(),
        |extent| {
            let Extent { start, end } = extent;
            format!("{}:{}..{}:{}", start.document, start.block, end.document, end.block)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_draft_write_leaves_destination_free_for_retry() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("works.toml");
        let error = write_draft(&path, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("simulated write failure"))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "simulated write failure");
        assert_eq!(fs::read_dir(dir.path())?.count(), 0, "failed write left a file behind");

        write_draft(&path, |file| file.write_all(b"complete"))?;
        assert_eq!(fs::read(path)?, b"complete");
        Ok(())
    }

    #[test]
    fn publishing_a_draft_preserves_a_racing_create() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("works.toml");
        let error = write_draft(&path, |file| {
            file.write_all(b"complete")?;
            // Another writer claims the name after our write, before publication.
            File::create_new(&path).expect("destination still free").write_all(b"other draft")
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(path)?, b"other draft");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}

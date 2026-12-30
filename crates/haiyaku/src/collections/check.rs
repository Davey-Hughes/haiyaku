use std::collections::HashSet;

use super::{
    BLOCK_VERSION, ChapterDraft, Decision, Draft, Editor, FORMAT_VERSION, Issue, IssueKind, Severity, Story, Target,
};
use crate::book::{Block, Book, NavEntry};
use crate::log::Position;
use crate::provisional::group_count;
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    One(String),
    All,
}

/// A half-open range of EPUB blocks in spine order.
#[derive(Debug, Clone, PartialEq)]
pub struct Extent {
    pub start: Position,
    pub end: Position,
}

impl Extent {
    fn new(start: &Position, end: &Position) -> Option<Self> {
        (coordinates(start) < coordinates(end)).then(|| Self { start: start.clone(), end: end.clone() })
    }

    fn overlaps(&self, other: &Self) -> bool {
        coordinates(&self.start) < coordinates(&other.end) && coordinates(&other.start) < coordinates(&self.end)
    }

    /// Visit only the blocks inside a resolved range, retaining their physical coordinates.
    pub(crate) fn blocks<'a>(&self, book: &'a Book) -> impl Iterator<Item = (u32, u32, &'a Block)> {
        let (start, end) = (self.start.clone(), self.end.clone());
        (0u32..)
            .zip(&book.documents)
            .skip(start.document as usize)
            .take((end.document - start.document) as usize + 1)
            .flat_map(move |(ordinal, document)| {
                let first = if ordinal == start.document { start.block } else { 0 };
                let last = if ordinal == end.document { end.block as usize } else { document.blocks.len() };
                (first..)
                    .zip(&document.blocks[first as usize..last])
                    .map(move |(number, block)| (ordinal, number, block))
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    /// The entry proposing the gap; absent for unassigned blocks between entries.
    pub entry: Option<String>,
    pub range: Extent,
    pub decision: Decision,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChapterReport {
    pub id: String,
    pub title: String,
    pub decision: Decision,
    pub start: Option<Position>,
    pub range: Option<Extent>,
    /// Unicode scalar values in the indexed blocks, excluding separators between blocks.
    pub characters: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoryReport {
    pub id: String,
    pub title: String,
    pub decision: Decision,
    pub start: Option<Position>,
    pub end: Option<Position>,
    pub chapters: Vec<ChapterReport>,
    /// Whether this story can be selected on its own.
    pub eligible: bool,
}

impl StoryReport {
    pub fn extent(&self) -> Option<Extent> {
        Extent::new(self.start.as_ref()?, self.end.as_ref()?)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub outline: Vec<NavEntry>,
    pub stories: Vec<StoryReport>,
    pub gaps: Vec<Gap>,
    pub issues: Vec<Issue>,
    /// Ordinary and provisional calls for independently eligible stories, before retries and cache hits.
    pub estimated_calls: usize,
}

impl Report {
    /// The extra calls for provisional groups included in [`Self::estimated_calls`].
    pub fn provisional_calls(&self) -> usize {
        let chapters = self.stories.iter().filter(|story| story.eligible).flat_map(kept_ranges).count();
        self.estimated_calls.saturating_sub(two_calls(chapters))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedChapter {
    pub id: String,
    pub title: String,
    /// One-based, local to the selected story.
    pub number: u32,
    pub range: Extent,
    pub characters: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedStory {
    pub id: String,
    pub title: String,
    pub range: Extent,
    pub chapters: Vec<ResolvedChapter>,
}

impl ResolvedStory {
    /// Two calls per kept chapter. This estimate excludes provisional calls.
    #[deprecated(note = "use Selection::estimated_calls to include provisional calls")]
    pub fn estimated_calls(&self) -> usize {
        two_calls(self.chapters.len())
    }
}

/// A validated snapshot, tied to the same open EPUB even if the draft changes.
#[derive(Debug)]
pub struct Selection<'a> {
    editor: &'a Editor,
    stories: Vec<ResolvedStory>,
    proposals: Vec<StoryReport>,
    pub(super) issues: Vec<Issue>,
}

impl<'a> Selection<'a> {
    /// Ordinary and provisional calls for a selected story, before retries and cache hits.
    pub fn estimated_calls(&self, id: &str) -> Option<usize> {
        let story = self.stories.iter().find(|story| story.id == id)?;
        Some(self.editor.estimated_calls(story.chapters.iter().map(|chapter| &chapter.range)))
    }

    pub fn editor(&self) -> &'a Editor {
        self.editor
    }

    pub fn stories(&self) -> &[ResolvedStory] {
        &self.stories
    }

    /// All proposed stories, including pending and excluded ones, for checking stored layouts.
    pub fn proposals(&self) -> &[StoryReport] {
        &self.proposals
    }
}

impl Editor {
    /// Recompute diagnostics and sizes from the draft and the open EPUB.
    pub fn check(&self, draft: &Draft) -> Report {
        Validation::new(self, draft).report
    }

    /// Validate every selected story before returning any of them.
    pub fn select<'a>(&'a self, draft: &Draft, choice: Choice) -> Result<Selection<'a>> {
        let Validation { report, global_problem, batch_gap_problem, .. } = Validation::new(self, draft);
        if let Some(message) = global_problem {
            return Err(Error::Invalid(message));
        }
        let proposed = match &choice {
            Choice::One(id) => vec![
                report
                    .stories
                    .iter()
                    .find(|story| &story.id == id)
                    .ok_or_else(|| Error::Invalid(format!("no story with id {id:?}")))?,
            ],
            Choice::All => {
                if batch_gap_problem {
                    return Err(Error::Invalid(
                        "review unresolved or pending excluded material before selecting all stories".into(),
                    ));
                }
                report.stories.iter().filter(|story| story.decision != Decision::Excluded).collect()
            }
        };
        if proposed.is_empty() {
            return Err(Error::Invalid("no stories selected".into()));
        }
        let stories = proposed
            .into_iter()
            .map(|story| {
                if !story.eligible {
                    let issue = report.issues.iter().find(|issue| {
                        issue
                            .entry
                            .as_ref()
                            .is_some_and(|id| id == &story.id || story.chapters.iter().any(|chapter| &chapter.id == id))
                    });
                    let message = issue.map_or("story is excluded or needs review", |issue| issue.message.as_str());
                    return Err(Error::Invalid(format!("story {:?}: {message}", story.id)));
                }
                let chapters = story
                    .chapters
                    .iter()
                    .filter(|chapter| chapter.decision == Decision::Kept)
                    .enumerate()
                    .map(|(index, chapter)| ResolvedChapter {
                        id: chapter.id.clone(),
                        title: chapter.title.clone(),
                        number: u32::try_from(index + 1).expect("checked chapter count"),
                        range: chapter.range.clone().expect("eligible chapter has a range"),
                        characters: chapter.characters,
                    })
                    .collect();
                Ok(ResolvedStory {
                    id: story.id.clone(),
                    title: story.title.clone(),
                    range: story.extent().expect("eligible story has an extent"),
                    chapters,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Selection { editor: self, stories, proposals: report.stories, issues: report.issues })
    }

    pub(super) fn resolve_boundary(&self, target: &Target) -> Result<Position> {
        let documents = &self.book().documents;
        match target {
            Target::Anchor(link) => self.book.resolve(link),
            Target::Block { path, block } => {
                let (document, spine) = documents
                    .iter()
                    .enumerate()
                    .find(|(_, doc)| &doc.path == path)
                    .ok_or_else(|| Error::Invalid(format!("document {path:?} is not in the spine")))?;
                if (*block as usize) >= spine.blocks.len() {
                    return Err(Error::Invalid(format!("block {block} is outside document {path:?}")));
                }
                let document =
                    u32::try_from(document).map_err(|_| Error::Invalid("document ordinal out of range".into()))?;
                Ok(Position { document, block: *block })
            }
            Target::BookEnd => {
                let document =
                    u32::try_from(documents.len()).map_err(|_| Error::Invalid("book has too many documents".into()))?;
                Ok(Position { document, block: 0 })
            }
            Target::Missing => Err(Error::Invalid("boundary has no target".into())),
        }
    }

    fn character_count(&self, range: &Extent) -> usize {
        range.blocks(self.book()).map(|(_, _, block)| block.text.chars().count()).sum()
    }

    fn estimated_calls<'a>(&self, mut ranges: impl Iterator<Item = &'a Extent>) -> usize {
        let Some(first) = ranges.next() else { return 0 };
        let rest = ranges.count();
        if rest == 0 { two_calls(1 + group_count(first.blocks(self.book()).count())) } else { two_calls(1 + rest) }
    }
}

fn kept_ranges(story: &StoryReport) -> impl Iterator<Item = &Extent> {
    story
        .chapters
        .iter()
        .filter(|chapter| chapter.decision == Decision::Kept)
        .filter_map(|chapter| chapter.range.as_ref())
}

fn two_calls(count: usize) -> usize {
    count.checked_mul(2).expect("call estimate fits in usize")
}

struct Validation<'a> {
    editor: &'a Editor,
    draft: &'a Draft,
    report: Report,
    global_problem: Option<String>,
    batch_gap_problem: bool,
}

impl<'a> Validation<'a> {
    fn new(editor: &'a Editor, draft: &'a Draft) -> Self {
        let mut this = Self {
            editor,
            draft,
            report: Report {
                outline: editor.entries().to_vec(),
                stories: Vec::new(),
                gaps: Vec::new(),
                issues: Vec::new(),
                estimated_calls: 0,
            },
            global_problem: None,
            batch_gap_problem: false,
        };
        this.check_header();
        this.check_ids();
        for story in &draft.stories {
            let proposal = this.check_story(story);
            this.report.stories.push(proposal);
        }
        this.check_story_conflicts();
        this.check_exclusions();
        this.check_unresolved_chapter_gaps();
        this.check_resolved_gaps();
        this.find_unassigned_gaps();
        this.check_division();
        this.report.estimated_calls = this
            .report
            .stories
            .iter()
            .filter(|story| story.eligible)
            .map(|story| editor.estimated_calls(kept_ranges(story)))
            .try_fold(0usize, usize::checked_add)
            .expect("total call estimate fits in usize");
        this
    }

    fn check_division(&mut self) {
        let draft = self.draft;
        if draft.stories.iter().all(|story| story.decision == Decision::Excluded) {
            self.issue(
                IssueKind::NeedsDivision,
                Severity::Warning,
                None,
                None,
                "No stories are proposed for inclusion.",
            );
        } else if let Some(reason) = draft
            .issues
            .iter()
            .find(|issue| issue.kind == IssueKind::NeedsDivision && issue.entry.is_none() && issue.target.is_none())
            && draft.stories.iter().any(|story| {
                story.decision == Decision::Pending
                    && draft.issues.iter().any(|issue| issue.entry.as_ref() == Some(&story.id))
            })
        {
            // The saved navigation reason still applies while an original candidate needs review.
            self.issue(IssueKind::NeedsDivision, Severity::Warning, None, None, &reason.message);
        }
    }

    fn check_header(&mut self) {
        if self.draft.sha256 != self.editor.book().sha256 {
            self.global_issue(IssueKind::SourceMismatch, None, "draft names a different EPUB");
        }
        for (label, actual, expected) in [
            ("draft format", self.draft.format, FORMAT_VERSION),
            ("block numbering", self.draft.block_version, BLOCK_VERSION),
        ] {
            if actual != expected {
                self.global_issue(
                    IssueKind::VersionMismatch,
                    None,
                    &format!("{label} version {actual} is unsupported (expected {expected})"),
                );
            }
        }
    }

    fn check_ids(&mut self) {
        let mut used = HashSet::new();
        let ids = self
            .draft
            .stories
            .iter()
            .flat_map(|story| std::iter::once(&story.id).chain(story.chapters.iter().map(|chapter| &chapter.id)))
            .chain(self.draft.excluded.iter().map(|gap| &gap.id));
        for id in ids {
            if id.trim().is_empty() || !used.insert(id) {
                self.global_issue(IssueKind::InvalidId, Some(id), &format!("entry id {id:?} is blank or duplicated"));
            }
        }
    }

    fn check_story(&mut self, story: &Story) -> StoryReport {
        let excluded = story.decision == Decision::Excluded;
        let start = self.boundary(&story.id, &story.start, excluded);
        let end = self.boundary(&story.id, &story.end, excluded);
        let mut result = StoryReport {
            id: story.id.clone(),
            title: story.title.clone(),
            decision: story.decision,
            start,
            end,
            chapters: Vec::with_capacity(story.chapters.len()),
            eligible: false,
        };
        let range = result.extent();
        if !excluded {
            self.review(story.decision, &story.id, &story.start);
            if range.is_none() && result.start.is_some() && result.end.is_some() {
                self.error(IssueKind::BoundaryOrder, &story.id, Some(&story.end), "Story end must follow its start.");
            }
        } else if let Some(range) = &range {
            self.report.gaps.push(Gap {
                entry: Some(story.id.clone()),
                range: range.clone(),
                decision: Decision::Excluded,
            });
        }

        let starts: Vec<_> =
            story.chapters.iter().map(|chapter| self.boundary(&chapter.id, &chapter.start, excluded)).collect();
        let first_chapter_issue = self.report.issues.len();
        let mut previous = None;
        for (index, (chapter, start)) in story.chapters.iter().zip(&starts).enumerate() {
            let next = starts.get(index + 1).map_or(result.end.as_ref(), Option::as_ref);
            let extent = start.as_ref().zip(next).and_then(|(start, end)| Extent::new(start, end));
            let characters = extent.as_ref().map_or(0, |range| self.editor.character_count(range));
            if !excluded {
                self.check_chapter(chapter, start.as_ref(), previous, extent.as_ref(), range.as_ref(), characters);
            }
            if chapter.decision == Decision::Excluded
                && let Some(extent) = &extent
            {
                self.report.gaps.push(Gap {
                    entry: Some(chapter.id.clone()),
                    range: extent.clone(),
                    decision: Decision::Excluded,
                });
            }
            previous = start.as_ref().or(previous);
            result.chapters.push(ChapterReport {
                id: chapter.id.clone(),
                title: chapter.title.clone(),
                decision: chapter.decision,
                start: start.clone(),
                range: extent,
                characters,
            });
        }
        if !excluded {
            let mut kept = result.chapters.iter().filter(|chapter| chapter.decision != Decision::Excluded);
            let first = kept.next();
            let last = kept.next_back().or(first);
            let covered = range.as_ref().is_some_and(|range| {
                first.and_then(|chapter| chapter.start.as_ref()) == Some(&range.start)
                    && last.and_then(|chapter| chapter.range.as_ref()).map(|extent| &extent.end) == Some(&range.end)
            });
            if !covered && range.is_some() {
                self.error(
                    IssueKind::ChapterGap,
                    &story.id,
                    Some(&story.start),
                    "Chapters must cover the story from its first block to its end.",
                );
            }
            let numbered = u32::try_from(result.chapters.len()).is_ok();
            if !numbered {
                self.error(IssueKind::BoundaryOrder, &story.id, None, "Too many chapters to number.");
            }
            result.eligible = self.global_problem.is_none()
                && story.decision == Decision::Kept
                && covered
                && numbered
                && starts.iter().all(Option::is_some)
                && first_chapter_issue == self.report.issues.len();
        }
        result
    }

    fn check_chapter(
        &mut self,
        chapter: &ChapterDraft,
        start: Option<&Position>,
        previous: Option<&Position>,
        range: Option<&Extent>,
        story: Option<&Extent>,
        characters: usize,
    ) {
        let (id, target) = (&chapter.id, &chapter.start);
        self.review(chapter.decision, id, target);
        let Some(start) = start else { return };
        if previous.is_some_and(|previous| coordinates(previous) >= coordinates(start)) {
            self.error(IssueKind::BoundaryOrder, id, Some(target), "Chapter starts must advance in spine order.");
        }
        let Some(story) = story else { return };
        if chapter.decision == Decision::Excluded {
            // A reviewed gap at the story's edge can remain as a draft row after the story is clipped.
            if range.is_some_and(|range| range.overlaps(story))
                || (coordinates(&story.start)..coordinates(&story.end)).contains(&coordinates(start))
            {
                self.error(
                    IssueKind::ChapterGap,
                    id,
                    Some(target),
                    "Excluded chapter material cannot be inside the story.",
                );
            }
            return;
        }
        if coordinates(start) < coordinates(&story.start)
            || coordinates(start) >= coordinates(&story.end)
            || range.is_some_and(|range| coordinates(&range.end) > coordinates(&story.end))
        {
            self.error(IssueKind::BoundaryOrder, id, Some(target), "Chapter is outside its story.");
        } else if range.is_some() && characters == 0 {
            self.error(IssueKind::EmptyRange, id, Some(target), "Chapter contains no text.");
        }
    }

    fn check_story_conflicts(&mut self) {
        let mut conflicts = Vec::new();
        let stories = &self.report.stories;
        for (index, story) in stories.iter().enumerate().filter(|(_, story)| story.decision != Decision::Excluded) {
            let Some(range) = story.extent() else { continue };
            for (other_index, other) in stories
                .iter()
                .enumerate()
                .filter(|(other_index, other)| *other_index != index && other.decision != Decision::Excluded)
            {
                let problem = match other.extent() {
                    Some(other_range) if range.overlaps(&other_range) => {
                        Some((IssueKind::Overlap, format!("Story overlaps {:?}.", other.id)))
                    }
                    Some(other_range)
                        if index > other_index && coordinates(&range.start) < coordinates(&other_range.start) =>
                    {
                        Some((IssueKind::BoundaryOrder, format!("Story starts before preceding story {:?}.", other.id)))
                    }
                    None if could_overlap(&range, other.start.as_ref(), other.end.as_ref()) => Some((
                        IssueKind::Overlap,
                        format!("Story {:?} has an unknown or invalid extent that could overlap.", other.id),
                    )),
                    _ => None,
                };
                if let Some((kind, message)) = problem {
                    conflicts.push((index, kind, message));
                }
            }
        }
        for (index, kind, message) in conflicts {
            self.story_conflict(index, kind, &message);
        }
    }

    fn check_exclusions(&mut self) {
        for gap in &self.draft.excluded {
            self.review(gap.decision, &gap.id, &gap.start);
            if gap.decision == Decision::Kept {
                self.error(
                    IssueKind::PendingReview,
                    &gap.id,
                    Some(&gap.start),
                    "Confirm this exclusion or assign the material to a story and remove the gap.",
                );
            }
            let start = self.boundary(&gap.id, &gap.start, false);
            let end = self.boundary(&gap.id, &gap.end, false);
            let extent = start.as_ref().zip(end.as_ref()).and_then(|(start, end)| Extent::new(start, end));
            if let Some(range) = &extent {
                self.report.gaps.push(Gap {
                    entry: Some(gap.id.clone()),
                    range: range.clone(),
                    decision: gap.decision,
                });
            } else if start.is_some() && end.is_some() {
                self.error(IssueKind::BoundaryOrder, &gap.id, Some(&gap.end), "Gap end must follow its start.");
            }
            self.batch_gap_problem |= gap.decision != Decision::Excluded || extent.is_none();
            if extent.is_none() {
                self.check_gap_conflicts(&gap.id, start.as_ref(), end.as_ref());
            }
        }
    }

    fn check_resolved_gaps(&mut self) {
        // A chapter's excluded extent can outlive the clipping of its original story.
        for index in 0..self.report.gaps.len() {
            let gap = self.report.gaps[index].clone();
            if let Some(id) = gap.entry {
                self.check_gap_conflicts(&id, Some(&gap.range.start), Some(&gap.range.end));
            }
        }
    }

    fn check_unresolved_chapter_gaps(&mut self) {
        for index in 0..self.report.stories.len() {
            if self.report.stories[index].decision == Decision::Excluded {
                continue;
            }
            for chapter_index in 0..self.report.stories[index].chapters.len() {
                let story = &self.report.stories[index];
                let chapter = &story.chapters[chapter_index];
                if chapter.decision != Decision::Excluded || chapter.range.is_some() {
                    continue;
                }
                let id = chapter.id.clone();
                let start = chapter.start.clone();
                // Clipping a story can move its end up to or before the excluded chapter's start.
                // That end no longer bounds the exclusion; only a missing start can use the known end.
                let end = if start.is_none() {
                    story.chapters.get(chapter_index + 1).map_or_else(|| story.end.clone(), |next| next.start.clone())
                } else {
                    None
                };
                self.check_gap_conflicts(&id, start.as_ref(), end.as_ref());
            }
        }
    }

    fn check_gap_conflicts(&mut self, id: &str, start: Option<&Position>, end: Option<&Position>) {
        let extent = start.zip(end).and_then(|(start, end)| Extent::new(start, end));
        for index in 0..self.report.stories.len() {
            let story = &self.report.stories[index];
            if story.decision != Decision::Excluded
                && let Some(range) = story.extent()
            {
                let overlap =
                    extent.as_ref().map_or_else(|| could_overlap(&range, start, end), |gap| range.overlaps(gap));
                if overlap {
                    let message = if extent.is_none() {
                        format!(
                            "Gap {id:?} has an unresolved range that could overlap this story. Specify its boundaries."
                        )
                    } else {
                        format!("Story overlaps or could overlap gap {id:?}.")
                    };
                    self.story_conflict(index, IssueKind::Overlap, &message);
                }
            }
        }
    }

    fn find_unassigned_gaps(&mut self) {
        let mut occupied: Vec<_> = self
            .report
            .stories
            .iter()
            .filter(|story| story.decision != Decision::Excluded)
            .filter_map(StoryReport::extent)
            .chain(self.report.gaps.iter().map(|gap| gap.range.clone()))
            .collect();
        occupied.sort_by_key(|extent| coordinates(&extent.start));
        let mut cursor = Position { document: 0, block: 0 };
        let Ok(end) = self.editor.resolve_boundary(&Target::BookEnd) else { return };
        occupied.push(Extent { start: end.clone(), end });
        for extent in occupied {
            if let Some(range) = Extent::new(&cursor, &extent.start)
                && self.editor.character_count(&range) > 0
            {
                self.report.gaps.push(Gap { entry: None, range, decision: Decision::Excluded });
            }
            if coordinates(&extent.end) > coordinates(&cursor) {
                cursor = extent.end;
            }
        }
        self.report.gaps.sort_by_key(|gap| coordinates(&gap.range.start));
    }

    fn story_conflict(&mut self, index: usize, kind: IssueKind, message: &str) {
        let story = &mut self.report.stories[index];
        story.eligible = false;
        let id = story.id.clone();
        self.error(kind, &id, Some(&self.draft.stories[index].start), message);
    }

    fn boundary(&mut self, id: &str, target: &Target, excluded: bool) -> Option<Position> {
        match self.editor.resolve_boundary(target) {
            Ok(position) => Some(position),
            Err(error) => {
                if !excluded {
                    let kind =
                        if *target == Target::Missing { IssueKind::MissingTarget } else { IssueKind::BrokenTarget };
                    self.error(kind, id, Some(target), &error.to_string());
                }
                None
            }
        }
    }

    fn review(&mut self, decision: Decision, id: &str, target: &Target) {
        if decision != Decision::Pending {
            return;
        }
        // Detection reasons still apply only to an unreviewed entry with the same target.
        let reason = self.draft.issues.iter().find(|issue| {
            issue.entry.as_deref() == Some(id)
                && issue.target.as_ref() == Some(target)
                && matches!(
                    issue.kind,
                    IssueKind::AmbiguousGrouping | IssueKind::MixedVolume | IssueKind::UnassignedMaterial
                )
        });
        let (kind, message) = reason
            .map_or((IssueKind::PendingReview, "Confirm, correct or exclude this entry."), |issue| {
                (issue.kind, issue.message.as_str())
            });
        self.issue(kind, Severity::Warning, Some(id), Some(target), message);
    }

    fn global_issue(&mut self, kind: IssueKind, entry: Option<&str>, message: &str) {
        self.global_problem.get_or_insert_with(|| message.to_owned());
        self.issue(kind, Severity::Error, entry, None, message);
    }

    fn error(&mut self, kind: IssueKind, id: &str, target: Option<&Target>, message: &str) {
        self.issue(kind, Severity::Error, Some(id), target, message);
    }

    fn issue(
        &mut self,
        kind: IssueKind,
        severity: Severity,
        entry: Option<&str>,
        target: Option<&Target>,
        message: &str,
    ) {
        self.report.issues.push(Issue {
            kind,
            severity,
            entry: entry.map(str::to_owned),
            target: target.cloned(),
            message: message.into(),
        });
    }
}

fn coordinates(position: &Position) -> (u32, u32) {
    (position.document, position.block)
}

fn could_overlap(range: &Extent, start: Option<&Position>, end: Option<&Position>) -> bool {
    match (start, end) {
        (Some(start), None) => coordinates(start) < coordinates(&range.end),
        (None, Some(end)) => coordinates(end) > coordinates(&range.start),
        _ => true,
    }
}

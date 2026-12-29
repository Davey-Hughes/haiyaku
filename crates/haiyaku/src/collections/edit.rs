use std::collections::HashSet;

use super::{BLOCK_VERSION, ChapterDraft, Decision, Draft, Editor, Excluded, FORMAT_VERSION, Story, Target};
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    Start,
    End,
}

/// An edit addressed by stable draft ids. Insertions and splits use fresh ids supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Edit {
    /// Confirm a story or chapter, or confirm that proposed excluded material is a gap.
    Accept {
        id: String,
    },
    Exclude {
        id: String,
    },
    Rename {
        id: String,
        title: String,
    },
    /// Replace a boundary (including a missing target). Chapter ends are derived.
    MoveBoundary {
        id: String,
        boundary: Boundary,
        target: Target,
    },
    InsertStory {
        before: Option<String>,
        story: Story,
    },
    InsertChapter {
        story: String,
        before: Option<String>,
        chapter: ChapterDraft,
    },
    InsertExclusion {
        before: Option<String>,
        exclusion: Excluded,
    },
    /// Drop an entry and, for a story, its chapters. Removing a chapter drops its boundary.
    Remove {
        id: String,
    },
    /// Move before a sibling, or to the end with `None`.
    Reorder {
        id: String,
        before: Option<String>,
    },
    /// Split at an existing chapter start, moving that chapter and all following chapters.
    SplitStory {
        id: String,
        at_chapter: String,
        new_id: String,
        title: String,
    },
    SplitChapter {
        id: String,
        new_id: String,
        title: String,
        at: Target,
    },
    /// Join consecutive siblings in draft order. Stories and gaps must share a boundary
    /// so they cannot consume unassigned text. The first id and title remain.
    Join {
        first: String,
        second: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Story(usize),
    Chapter(usize, usize),
    Exclusion(usize),
}

impl Editor {
    /// Apply an edit against the opened EPUB. Story and gap joins compare resolved positions,
    /// so equivalent anchors and block targets can share a boundary.
    pub fn apply(&self, draft: &mut Draft, edit: Edit) -> Result<()> {
        if draft.sha256 != self.book().sha256 || draft.format != FORMAT_VERSION || draft.block_version != BLOCK_VERSION
        {
            return Err(invalid("draft EPUB or version does not match the editor"));
        }
        draft.apply_with(edit, |end, start| Ok(self.resolve_boundary(end)? == self.resolve_boundary(start)?))
    }
}

impl Draft {
    /// Apply one edit. Missing or ambiguous references leave the draft untouched. Temporary
    /// boundary and review problems are allowed and are reported by [`super::Editor::check`].
    /// Story and gap joins require identical targets unless applied through [`Editor::apply`].
    pub fn apply(&mut self, edit: Edit) -> Result<()> {
        self.apply_with(edit, |end, start| Ok(end == start && *end != Target::Missing))
    }

    fn apply_with(&mut self, edit: Edit, same_boundary: impl Fn(&Target, &Target) -> Result<bool>) -> Result<()> {
        match edit {
            Edit::Accept { id } => match self.entry(&id)? {
                Entry::Exclusion(index) => self.excluded[index].decision = Decision::Excluded,
                entry => *self.decision_mut(entry) = Decision::Kept,
            },
            Edit::Exclude { id } => {
                let entry = self.entry(&id)?;
                *self.decision_mut(entry) = Decision::Excluded;
            }
            Edit::Rename { id, title } => match self.entry(&id)? {
                Entry::Story(i) => self.stories[i].title = title,
                Entry::Chapter(i, j) => self.stories[i].chapters[j].title = title,
                Entry::Exclusion(i) => self.excluded[i].title = title,
            },
            Edit::MoveBoundary { id, boundary, target } => match (self.entry(&id)?, boundary) {
                (Entry::Story(i), Boundary::Start) => self.stories[i].start = target,
                (Entry::Story(i), Boundary::End) => self.stories[i].end = target,
                (Entry::Chapter(i, j), Boundary::Start) => self.stories[i].chapters[j].start = target,
                (Entry::Chapter(..), Boundary::End) => return Err(invalid("chapter ends are derived from starts")),
                (Entry::Exclusion(i), Boundary::Start) => self.excluded[i].start = target,
                (Entry::Exclusion(i), Boundary::End) => self.excluded[i].end = target,
            },
            Edit::InsertStory { before, story } => {
                self.require_fresh_ids(std::iter::once(&story.id).chain(story.chapters.iter().map(|c| &c.id)))?;
                let index = self.insertion_index(Entry::Story, self.stories.len(), before.as_deref())?;
                self.stories.insert(index, story);
            }
            Edit::InsertChapter { story, before, chapter } => {
                self.require_fresh_ids([&chapter.id])?;
                let Entry::Story(i) = self.entry(&story)? else { return Err(invalid("expected a story id")) };
                let index =
                    self.insertion_index(|j| Entry::Chapter(i, j), self.stories[i].chapters.len(), before.as_deref())?;
                self.stories[i].chapters.insert(index, chapter);
            }
            Edit::InsertExclusion { before, exclusion } => {
                self.require_fresh_ids([&exclusion.id])?;
                let index = self.insertion_index(Entry::Exclusion, self.excluded.len(), before.as_deref())?;
                self.excluded.insert(index, exclusion);
            }
            Edit::Remove { id } => {
                let entry = self.entry(&id)?;
                let mut removed = vec![id];
                match entry {
                    Entry::Story(i) => removed.extend(self.stories.remove(i).chapters.into_iter().map(|c| c.id)),
                    Entry::Chapter(i, j) => {
                        self.stories[i].chapters.remove(j);
                    }
                    Entry::Exclusion(i) => {
                        self.excluded.remove(i);
                    }
                }
                self.clear_issues_for(&removed);
            }
            Edit::Reorder { id, before } => {
                let before = before.as_deref();
                match self.entry(&id)? {
                    Entry::Story(i) => {
                        let target = self.insertion_index(Entry::Story, self.stories.len(), before)?;
                        reorder(&mut self.stories, i, target);
                    }
                    Entry::Chapter(i, j) => {
                        let target =
                            self.insertion_index(|k| Entry::Chapter(i, k), self.stories[i].chapters.len(), before)?;
                        reorder(&mut self.stories[i].chapters, j, target);
                    }
                    Entry::Exclusion(i) => {
                        let target = self.insertion_index(Entry::Exclusion, self.excluded.len(), before)?;
                        reorder(&mut self.excluded, i, target);
                    }
                }
            }
            Edit::SplitStory { id, at_chapter, new_id, title } => {
                self.require_fresh_ids([&new_id])?;
                let (Entry::Story(i), Entry::Chapter(parent, j)) = (self.entry(&id)?, self.entry(&at_chapter)?) else {
                    return Err(invalid("split requires a story and one of its chapters"));
                };
                if parent != i || j == 0 {
                    return Err(invalid("split requires a later chapter of the same story"));
                }
                let story = &mut self.stories[i];
                let chapters = story.chapters.split_off(j);
                let start = chapters[0].start.clone();
                let end = std::mem::replace(&mut story.end, start.clone());
                let decision = story.decision;
                self.stories.insert(i + 1, Story { id: new_id, title, start, end, chapters, decision });
            }
            Edit::SplitChapter { id, new_id, title, at } => {
                self.require_fresh_ids([&new_id])?;
                let Entry::Chapter(i, j) = self.entry(&id)? else { return Err(invalid("expected a chapter id")) };
                let chapters = &mut self.stories[i].chapters;
                let decision = chapters[j].decision;
                chapters.insert(j + 1, ChapterDraft { id: new_id, title, start: at, decision });
            }
            Edit::Join { first, second } => {
                self.join(self.entry(&first)?, self.entry(&second)?, same_boundary)?;
                self.clear_issues_for(&[second]);
            }
        }
        Ok(())
    }

    fn join(
        &mut self,
        first: Entry,
        second: Entry,
        same_boundary: impl Fn(&Target, &Target) -> Result<bool>,
    ) -> Result<()> {
        match (first, second) {
            (Entry::Story(i), Entry::Story(j)) if i + 1 == j => {
                if !same_boundary(&self.stories[i].end, &self.stories[j].start)? {
                    return Err(invalid("story joins require a shared end and start boundary"));
                }
                let decision = joined_decision(self.stories[i].decision, self.stories[j].decision)?;
                let right = self.stories.remove(j);
                self.stories[i].end = right.end;
                self.stories[i].chapters.extend(right.chapters);
                self.stories[i].decision = decision;
            }
            (Entry::Chapter(i, j), Entry::Chapter(parent, k)) if i == parent && j + 1 == k => {
                let chapters = &mut self.stories[i].chapters;
                chapters[j].decision = joined_decision(chapters[j].decision, chapters[k].decision)?;
                chapters.remove(k);
            }
            (Entry::Exclusion(i), Entry::Exclusion(j)) if i + 1 == j => {
                if !same_boundary(&self.excluded[i].end, &self.excluded[j].start)? {
                    return Err(invalid("gap joins require a shared end and start boundary"));
                }
                let right = self.excluded.remove(j);
                self.excluded[i].end = right.end;
                if right.decision == Decision::Pending {
                    self.excluded[i].decision = Decision::Pending;
                }
            }
            _ => return Err(invalid("join requires consecutive siblings in draft order")),
        }
        Ok(())
    }

    fn entry(&self, id: &str) -> Result<Entry> {
        let mut matches = self.entries().filter(|(entry_id, _)| *entry_id == id);
        match (matches.next(), matches.next()) {
            (Some((_, entry)), None) if !id.trim().is_empty() => Ok(entry),
            _ => Err(invalid(format!("entry id {id:?} is missing or ambiguous"))),
        }
    }

    fn entries(&self) -> impl Iterator<Item = (&str, Entry)> {
        let stories = self.stories.iter().enumerate().flat_map(|(i, story)| {
            let chapters =
                story.chapters.iter().enumerate().map(move |(j, chapter)| (chapter.id.as_str(), Entry::Chapter(i, j)));
            std::iter::once((story.id.as_str(), Entry::Story(i))).chain(chapters)
        });
        stories.chain(self.excluded.iter().enumerate().map(|(i, gap)| (gap.id.as_str(), Entry::Exclusion(i))))
    }

    fn require_fresh_ids<'a>(&self, ids: impl IntoIterator<Item = &'a String>) -> Result<()> {
        let mut used: HashSet<_> = self.entries().map(|(id, _)| id).collect();
        for id in ids {
            if id.trim().is_empty() || !used.insert(id.as_str()) {
                return Err(invalid(format!("new id {id:?} is blank or already in use")));
            }
        }
        Ok(())
    }

    fn decision_mut(&mut self, entry: Entry) -> &mut Decision {
        match entry {
            Entry::Story(i) => &mut self.stories[i].decision,
            Entry::Chapter(i, j) => &mut self.stories[i].chapters[j].decision,
            Entry::Exclusion(i) => &mut self.excluded[i].decision,
        }
    }

    fn insertion_index(&self, sibling: impl Fn(usize) -> Entry, len: usize, before: Option<&str>) -> Result<usize> {
        let Some(id) = before else { return Ok(len) };
        let entry = self.entry(id)?;
        let index = match entry {
            Entry::Story(i) | Entry::Chapter(_, i) | Entry::Exclusion(i) => i,
        };
        if sibling(index) != entry {
            return Err(invalid(format!("entry {id:?} is not a sibling")));
        }
        Ok(index)
    }

    fn clear_issues_for(&mut self, ids: &[String]) {
        self.issues.retain(|issue| issue.entry.as_ref().is_none_or(|id| !ids.contains(id)));
    }
}

fn reorder<T>(entries: &mut [T], from: usize, before: usize) {
    if before > from {
        entries[from..before].rotate_left(1);
    } else {
        entries[before..=from].rotate_right(1);
    }
}

fn joined_decision(left: Decision, right: Decision) -> Result<Decision> {
    match (left, right) {
        (left, right) if left == right => Ok(left),
        (Decision::Excluded, _) | (_, Decision::Excluded) => {
            Err(invalid("join would mix excluded and included material"))
        }
        _ => Ok(Decision::Pending),
    }
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

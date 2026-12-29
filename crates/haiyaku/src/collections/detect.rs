//! Local, conservative suggestions from the EPUB's outline and text.

use std::cmp::Ordering;

use crate::book::{BlockKind, IndexedBook};
use crate::log::Position;

use super::{
    BLOCK_VERSION, ChapterDraft, Decision, Draft, Excluded, FORMAT_VERSION, Issue, IssueKind, Severity, Story, Target,
};

pub(super) fn propose(book: &IndexedBook) -> Draft {
    let mut detector = Detector {
        book,
        draft: Draft {
            format: FORMAT_VERSION,
            block_version: BLOCK_VERSION,
            sha256: book.book().sha256.clone(),
            stories: Vec::new(),
            excluded: Vec::new(),
            issues: Vec::new(),
        },
        next_id: 0,
    };
    let (entries, roots) = navigation(book);
    let mut sections = Vec::new();
    detector.sections(&entries, &roots, &mut sections);
    let no_usable_story = !sections.iter().any(|section| !section.excluded && section.start.position.is_some());
    let mut narrative = roots.iter().map(|&root| &entries[root]).filter(|entry| entry.role != Role::Apparatus);
    let lone_label = narrative.next().is_some_and(|entry| {
        entry.children.is_empty() && matches!(entry.role, Role::Title | Role::Volume | Role::Part)
    }) && narrative.next().is_none();
    if no_usable_story || lone_label {
        detector.issue(IssueKind::NeedsDivision, None, None, "Navigation does not identify the story divisions.");
        let mut headings = detector.headings();
        let has_heading_story = headings.iter().any(|section| !section.excluded);
        let (located, unresolved): (Vec<_>, Vec<_>) =
            sections.into_iter().partition(|section| section.start.position.is_some());
        for section in located.into_iter().filter(|section| section.excluded || !has_heading_story) {
            headings.retain(|heading| position_cmp(&heading.start, &section.start) != Some(Ordering::Equal));
            headings.push(section);
        }
        headings.sort_by_key(|section| section.start.position.as_ref().map(coordinates));
        if headings.iter().all(|section| section.excluded)
            && let Some(start) = detector.first_block()
            && headings.first().is_none_or(|section| detector.has_paragraphs(&start, &section.start))
        {
            headings.insert(
                0,
                Section::from_piece(Piece {
                    title: book.book().title.clone(),
                    start,
                    review: Some(IssueKind::AmbiguousGrouping),
                    excluded: false,
                }),
            );
        }
        detector.finish(unresolved);
        detector.finish(headings);
    } else {
        detector.finish(sections);
    }
    detector.draft
}

#[derive(Clone)]
struct Boundary {
    target: Target,
    position: Option<Position>,
    error: Option<String>,
}

impl Boundary {
    fn anchor(book: &IndexedBook, href: &str) -> Self {
        let (position, error) = match book.resolve(href) {
            Ok(position) => (Some(position), None),
            Err(error) => (None, Some(error.to_string())),
        };
        Self { target: Target::Anchor(href.to_owned()), position, error }
    }

    fn missing() -> Self {
        Self { target: Target::Missing, position: None, error: Some("There is no linked boundary.".into()) }
    }
}

struct Entry<'a> {
    title: &'a str,
    role: Role,
    start: Boundary,
    children: Vec<usize>,
    has_scene: bool,
    review_in_act: bool,
}

impl Entry<'_> {
    fn relevant_in_act(&self) -> bool {
        self.has_scene || self.review_in_act
    }
}

fn navigation(book: &IndexedBook) -> (Vec<Entry<'_>>, Vec<usize>) {
    let mut entries: Vec<_> = book
        .entries()
        .iter()
        .map(|entry| Entry {
            title: &entry.label,
            role: role(&entry.label),
            start: entry.target.as_deref().map_or_else(Boundary::missing, |href| Boundary::anchor(book, href)),
            children: Vec::new(),
            has_scene: false,
            review_in_act: false,
        })
        .collect();
    let mut roots = Vec::new();
    for (index, entry) in book.entries().iter().enumerate() {
        if let Some(parent) = entry.parent {
            entries[parent].children.push(index);
        } else {
            roots.push(index);
        }
    }
    for index in (0..entries.len()).rev() {
        let entry = &entries[index];
        // A volume subtitle only signals grouping if the navigation actually has children.
        if entry.role == Role::Title
            && !entry.children.is_empty()
            && let Some((_, suffix)) = entry.title.rsplit_once(':')
            && numbered_role(&suffix.to_lowercase()) == Role::Volume
        {
            entries[index].role = Role::Volume;
        }
        // An unlinked group starts at its first linked descendant, even if that link needs correction.
        if entries[index].start.target == Target::Missing
            && let Some(start) = entries[index].children.iter().find_map(|&child| {
                let start = &entries[child].start;
                (start.target != Target::Missing).then(|| start.clone())
            })
        {
            entries[index].start = start;
        }
        let entry = &entries[index];
        // The outline can give a scene its own title while the text gives its numbered heading.
        let has_scene = entry.role != Role::Apparatus
            && (entry.role == Role::Scene
                || entry.children.iter().any(|&child| entries[child].has_scene)
                || entry.start.position.as_ref().is_some_and(|position| {
                    let block = &book.book().documents[position.document as usize].blocks[position.block as usize];
                    block.kind == BlockKind::Heading && role(&block.text) == Role::Scene
                }));
        // An unresolved link might be a scene whose heading we couldn't read. Keep it available for review.
        let review_in_act = entry.role == Role::Apparatus
            || entry.start.error.is_some()
            || entry.children.iter().any(|&child| entries[child].review_in_act);
        entries[index].has_scene = has_scene;
        entries[index].review_in_act = review_in_act;
    }
    (entries, roots)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Title,
    Volume,
    Part,
    Act,
    Scene,
    Chapter,
    Apparatus,
}

impl Role {
    fn subdivision(self) -> bool {
        matches!(self, Self::Act | Self::Scene | Self::Chapter)
    }
}

fn role(label: &str) -> Role {
    let label = label.trim().to_lowercase();
    if matches!(
        label.as_str(),
        "acknowledgments"
            | "acknowledgements"
            | "appendix"
            | "bibliography"
            | "cast"
            | "cast list"
            | "contents"
            | "copyright"
            | "cover"
            | "dedication"
            | "dramatis personae"
            | "endnotes"
            | "footnotes"
            | "foreword"
            | "glossary"
            | "index"
            | "intermission"
            | "introduction"
            | "notes"
            | "preface"
            | "table of contents"
            | "title page"
    ) {
        return Role::Apparatus;
    }
    numbered_role(&label)
}

fn numbered_role(label: &str) -> Role {
    let mut words = label.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let prefix = words.next().unwrap_or_default();
    let numbered = words.next().is_some_and(|word| {
        word.bytes().all(|c| c.is_ascii_digit())
            || word.bytes().all(|c| matches!(c, b'i' | b'v' | b'x' | b'l' | b'c' | b'd' | b'm'))
            || matches!(word, "one" | "two" | "three" | "four" | "five" | "six" | "seven" | "eight" | "nine" | "ten")
    });
    match (prefix, numbered) {
        ("volume" | "vol", true) => Role::Volume,
        ("part", true) => Role::Part,
        ("act", true) => Role::Act,
        ("scene", true) => Role::Scene,
        ("chapter", true) => Role::Chapter,
        _ => Role::Title,
    }
}

fn mixed_numbered_peers(entries: &[Entry<'_>], children: &[usize]) -> bool {
    fn chapter_number(entry: &Entry<'_>) -> Option<u32> {
        let (prefix, _) = entry.title.trim().split_once(char::is_whitespace)?;
        prefix.trim_end_matches(['.', ')']).parse().ok()
    }

    children.iter().any(|&child| entries[child].role == Role::Title && chapter_number(&entries[child]).is_none())
        && children.windows(2).any(|pair| {
            let first = chapter_number(&entries[pair[0]]);
            let second = chapter_number(&entries[pair[1]]);
            // A consecutive run suggests chapter numbering; a lone numbered title does not.
            first.and_then(|number| number.checked_add(1)).zip(second).is_some_and(|(next, second)| next == second)
        })
}

#[derive(Clone)]
struct Piece {
    title: String,
    start: Boundary,
    review: Option<IssueKind>,
    excluded: bool,
}

struct Section {
    title: String,
    start: Boundary,
    chapters: Vec<Piece>,
    review: Option<IssueKind>,
    excluded: bool,
}

impl Section {
    fn from_piece(piece: Piece) -> Self {
        Self {
            title: piece.title,
            start: piece.start,
            chapters: Vec::new(),
            review: piece.review,
            excluded: piece.excluded,
        }
    }
}

impl Piece {
    fn new(entry: &Entry<'_>) -> Self {
        Self {
            title: entry.title.to_owned(),
            start: entry.start.clone(),
            review: None,
            excluded: entry.role == Role::Apparatus,
        }
    }
}

struct Detector<'a> {
    book: &'a IndexedBook,
    draft: Draft,
    next_id: usize,
}

impl Detector<'_> {
    fn sections(&self, entries: &[Entry<'_>], roots: &[usize], sections: &mut Vec<Section>) {
        let mut groups = vec![roots];
        while let Some(siblings) = groups.pop() {
            let Some((&index, rest)) = siblings.split_first() else { continue };
            let entry = &entries[index];
            let mut section = Section::from_piece(Piece::new(entry));
            let children = &entry.children;
            if entry.role == Role::Apparatus {
                sections.push(section);
                groups.push(rest);
                continue;
            }
            let mixed_numbering = entry.role == Role::Volume && mixed_numbered_peers(entries, children);
            if entry.role == Role::Volume
                && !mixed_numbering
                && entry.start.position.is_some()
                && !children.is_empty()
                && children
                    .iter()
                    .all(|&child| matches!(entries[child].role, Role::Title | Role::Apparatus | Role::Volume))
            {
                let first = &entries[children[0]].start;
                if position_cmp(&entry.start, first) != Some(Ordering::Equal) {
                    section.excluded = true;
                    if position_cmp(&entry.start, first) != Some(Ordering::Less)
                        || self.has_paragraphs(&entry.start, first)
                    {
                        section.review = Some(IssueKind::UnassignedMaterial);
                    }
                    sections.push(section);
                }
                groups.push(rest);
                groups.push(children);
                continue;
            }
            if entry.role.subdivision() {
                let count = siblings.iter().take_while(|&&next| entries[next].role.subdivision()).count();
                let (run, rest) = siblings.split_at(count);
                section.title.clone_from(&self.book.book().title);
                section.review = Some(IssueKind::AmbiguousGrouping);
                section.chapters = self.chapters(entries, run);
                groups.push(rest);
            } else {
                let clear_work = children.iter().any(|&child| entries[child].role.subdivision())
                    && children
                        .iter()
                        .all(|&child| entries[child].role.subdivision() || entries[child].role == Role::Apparatus);
                let mixed = children.iter().any(|&child| entries[child].role.subdivision())
                    && children.iter().any(|&child| entries[child].role == Role::Title);
                section.review = match entry.role {
                    Role::Volume if mixed || mixed_numbering => Some(IssueKind::MixedVolume),
                    Role::Volume | Role::Part => Some(IssueKind::AmbiguousGrouping),
                    _ if !clear_work => Some(IssueKind::AmbiguousGrouping),
                    _ => None,
                };
                section.chapters = self.chapters(entries, children);
                groups.push(rest);
            }
            self.split_at_apparatus(section, sections);
        }
    }

    fn chapters(&self, entries: &[Entry<'_>], children: &[usize]) -> Vec<Piece> {
        enum Step<'a> {
            Visit(usize, Option<&'a str>),
            Emit(Piece),
            Fallback { piece: Piece, descendants_start: usize },
        }

        // Walk in reverse source order so a group can inspect its emitted descendants
        // before deciding whether it needs a chapter of its own.
        let mut steps: Vec<_> = children.iter().map(|&child| Step::Visit(child, None)).collect();
        let mut chapters: Vec<Piece> = Vec::new();
        let mut next_cut = None::<usize>;
        while let Some(step) = steps.pop() {
            let piece = match step {
                Step::Visit(index, act) => {
                    let entry = &entries[index];
                    let mut piece = Piece::new(entry);
                    if let Some(act) = act
                        && !piece.excluded
                    {
                        piece.title = format!("{act}, {}", entry.title);
                    }
                    if piece.excluded {
                        steps.push(Step::Emit(piece));
                        continue;
                    }
                    let child_act = if entry.role == Role::Act { Some(entry.title) } else { act };
                    let children = entry
                        .children
                        .iter()
                        .copied()
                        .filter(|&child| child_act.is_none() || entries[child].relevant_in_act());
                    let first = children.clone().next().map(|child| &entries[child]);
                    // Apparatus or an unresolved link alone isn't evidence that an act has scenes.
                    if let Some(first) = first.filter(|_| entry.role != Role::Act || entry.has_scene) {
                        if (child_act.is_none() || entry.has_scene) && self.has_paragraphs(&entry.start, &first.start) {
                            piece.title = format!("Before {}", first.title);
                            piece.review = Some(IssueKind::UnassignedMaterial);
                            steps.push(Step::Emit(piece));
                        } else if (entry.start.error.is_some() || first.start.position.is_none())
                            && entry.start.target != first.start.target
                        {
                            steps.push(Step::Fallback { piece, descendants_start: chapters.len() });
                        }
                    } else {
                        steps.push(Step::Emit(piece));
                    }
                    steps.extend(children.map(|child| Step::Visit(child, child_act)));
                    continue;
                }
                Step::Emit(piece) => piece,
                Step::Fallback { piece, descendants_start } => {
                    // A sibling outside the group cannot stand in for its boundary.
                    if let Some(index) = next_cut.filter(|&index| index >= descendants_start) {
                        let next = &chapters[index];
                        if !next.excluded && position_cmp(&piece.start, &next.start) == Some(Ordering::Equal) {
                            continue;
                        }
                    }
                    piece
                }
            };
            if piece.excluded || piece.start.position.is_some() {
                next_cut = Some(chapters.len());
            }
            chapters.push(piece);
        }
        chapters.reverse();
        chapters
    }

    fn split_at_apparatus(&self, mut section: Section, sections: &mut Vec<Section>) {
        let later_review = if section.review == Some(IssueKind::MixedVolume) {
            IssueKind::MixedVolume
        } else {
            IssueKind::AmbiguousGrouping
        };
        let pieces = std::mem::take(&mut section.chapters);
        let mut pieces = pieces.into_iter().peekable();
        while let Some(piece) = pieces.next() {
            if piece.excluded {
                let title = section.title.clone();
                let substantive = self.has_paragraphs(&section.start, &piece.start);
                let ordered = position_cmp(&section.start, &piece.start);
                if !section.chapters.is_empty()
                    || substantive
                    || !matches!(ordered, Some(Ordering::Less | Ordering::Equal))
                {
                    if section.chapters.is_empty() {
                        section.review = Some(IssueKind::UnassignedMaterial);
                    }
                    sections.push(section);
                }
                sections.push(Section::from_piece(piece));
                let Some(next) = pieces.peek() else { return };
                section = Section {
                    title,
                    start: next.start.clone(),
                    chapters: Vec::new(),
                    review: Some(later_review),
                    excluded: false,
                };
            } else {
                section.chapters.push(piece);
            }
        }
        sections.push(section);
    }

    fn headings(&self) -> Vec<Section> {
        let mut sections = Vec::new();
        for (ordinal, document) in self.book.book().documents.iter().enumerate() {
            let Ok(ordinal) = u32::try_from(ordinal) else { break };
            for (block, text) in document.blocks.iter().enumerate() {
                if text.kind != BlockKind::Heading {
                    continue;
                }
                let Ok(block) = u32::try_from(block) else { break };
                let start = Boundary {
                    target: Target::Block { path: document.path.clone(), block },
                    position: Some(Position { document: ordinal, block }),
                    error: None,
                };
                let excluded = role(&text.text) == Role::Apparatus;
                let review = (!excluded).then_some(IssueKind::AmbiguousGrouping);
                sections.push(Section::from_piece(Piece { title: text.text.clone(), start, review, excluded }));
            }
        }
        sections
    }

    fn first_block(&self) -> Option<Boundary> {
        let (ordinal, document) =
            self.book.book().documents.iter().enumerate().find(|(_, document)| !document.blocks.is_empty())?;
        let document_ordinal = u32::try_from(ordinal).ok()?;
        Some(Boundary {
            target: Target::Block { path: document.path.clone(), block: 0 },
            position: Some(Position { document: document_ordinal, block: 0 }),
            error: None,
        })
    }

    fn finish(&mut self, mut sections: Vec<Section>) {
        if let (Some(first), Some(start)) = (sections.first(), self.first_block())
            && position_cmp(&start, &first.start) == Some(Ordering::Less)
        {
            let review = self.has_paragraphs(&start, &first.start).then_some(IssueKind::UnassignedMaterial);
            sections.insert(
                0,
                Section::from_piece(Piece {
                    title: "Material before the first entry".into(),
                    start,
                    review,
                    excluded: true,
                }),
            );
        }
        let mut sections = sections.into_iter().peekable();
        while let Some(mut section) = sections.next() {
            let id = self.id();
            let mut decision = self.decision(&id, &section.start, section.review);
            let next = sections.peek().map(|next| &next.start);
            let end = next.map_or(Target::BookEnd, |next| next.target.clone());
            if let Some(next) = next
                && position_cmp(&section.start, next) != Some(Ordering::Less)
            {
                decision = Decision::Pending;
                self.issue(
                    IssueKind::BoundaryOrder,
                    Some(&id),
                    Some(&end),
                    "The next section does not give a later boundary.",
                );
            }
            if section.excluded {
                let decision = if decision == Decision::Kept { Decision::Excluded } else { decision };
                self.draft.excluded.push(Excluded {
                    id,
                    title: section.title,
                    start: section.start.target,
                    end,
                    decision,
                });
            } else {
                let chapters = self.finish_chapters(&mut section, next);
                self.draft.stories.push(Story {
                    id,
                    title: section.title,
                    start: section.start.target,
                    end,
                    chapters,
                    decision,
                });
            }
        }
    }

    fn finish_chapters(&mut self, section: &mut Section, end: Option<&Boundary>) -> Vec<ChapterDraft> {
        let mut pieces = std::mem::take(&mut section.chapters);
        if let Some(first) = pieces.first_mut() {
            if position_cmp(&section.start, &first.start) == Some(Ordering::Less) {
                if self.has_paragraphs(&section.start, &first.start) {
                    let title = format!("Before {}", first.title);
                    pieces.insert(
                        0,
                        Piece {
                            title,
                            start: section.start.clone(),
                            review: Some(IssueKind::UnassignedMaterial),
                            excluded: false,
                        },
                    );
                } else {
                    first.start = section.start.clone();
                }
            }
        } else {
            pieces.push(Piece {
                title: section.title.clone(),
                start: section.start.clone(),
                review: None,
                excluded: false,
            });
        }
        let mut previous = section.start.clone();
        pieces
            .into_iter()
            .enumerate()
            .map(|(index, piece)| {
                let id = self.id();
                let mut decision = self.decision(&id, &piece.start, piece.review);
                let order = position_cmp(&previous, &piece.start);
                if order == Some(Ordering::Greater) || (index > 0 && order == Some(Ordering::Equal)) {
                    self.issue(
                        IssueKind::BoundaryOrder,
                        Some(&id),
                        Some(&piece.start.target),
                        "This chapter does not start after the preceding boundary.",
                    );
                    decision = Decision::Pending;
                } else if end
                    .and_then(|end| position_cmp(&piece.start, end))
                    .is_some_and(|order| order != Ordering::Less)
                {
                    self.issue(
                        IssueKind::BoundaryOrder,
                        Some(&id),
                        Some(&piece.start.target),
                        "This chapter starts at or beyond the story's end.",
                    );
                    decision = Decision::Pending;
                }
                if piece.start.position.is_some() {
                    previous = piece.start.clone();
                }
                ChapterDraft { id, title: piece.title, start: piece.start.target, decision }
            })
            .collect()
    }

    fn has_paragraphs(&self, start: &Boundary, end: &Boundary) -> bool {
        let (Some(start), Some(end)) = (&start.position, &end.position) else { return false };
        if coordinates(start) >= coordinates(end) {
            return false;
        }
        let documents = &self.book.book().documents;
        (start.document..=end.document).any(|document| {
            let blocks = &documents[document as usize].blocks;
            let first = if document == start.document { start.block as usize } else { 0 };
            let last = if document == end.document { end.block as usize } else { blocks.len() };
            blocks[first..last].iter().any(|block| block.kind == BlockKind::Paragraph)
        })
    }

    fn id(&mut self) -> String {
        self.next_id += 1;
        format!("entry-{}", self.next_id)
    }

    fn decision(&mut self, id: &str, start: &Boundary, review: Option<IssueKind>) -> Decision {
        if let Some(reason) = &start.error {
            let kind = if start.target == Target::Missing { IssueKind::MissingTarget } else { IssueKind::BrokenTarget };
            self.issue(kind, Some(id), Some(&start.target), reason);
        }
        if let Some(kind) = review {
            let reason = match kind {
                IssueKind::MixedVolume => "The volume may mix chapters and independent stories.",
                IssueKind::UnassignedMaterial => "Review the text before the next heading and assign or exclude it.",
                _ => "Confirm whether this heading starts an independent story or belongs to another one.",
            };
            self.issue(kind, Some(id), Some(&start.target), reason);
        }
        if start.error.is_some() || review.is_some() { Decision::Pending } else { Decision::Kept }
    }

    fn issue(&mut self, kind: IssueKind, entry: Option<&str>, target: Option<&Target>, message: &str) {
        let severity = match kind {
            IssueKind::BrokenTarget | IssueKind::MissingTarget | IssueKind::BoundaryOrder => Severity::Error,
            _ => Severity::Warning,
        };
        self.draft.issues.push(Issue {
            kind,
            severity,
            entry: entry.map(str::to_owned),
            target: target.cloned(),
            message: message.to_owned(),
        });
    }
}

fn coordinates(position: &Position) -> (u32, u32) {
    (position.document, position.block)
}

fn position_cmp(left: &Boundary, right: &Boundary) -> Option<Ordering> {
    Some(coordinates(left.position.as_ref()?).cmp(&coordinates(right.position.as_ref()?)))
}

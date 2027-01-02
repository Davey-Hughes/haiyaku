//! What extraction knows of a book so far, taken wholly from the events it has kept: the characters it has
//! given ids, the names each carries, the chapters each was seen in, and which turned out to be one.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::text::{locate_name, locate_surname};
use crate::book::ChapterText;
use crate::log::{Entity, EntityKind, Event, EventBody, Name, Position, RelationKind, fact};
use crate::words::reduce;

/// What extraction knows of the book so far: the characters, their names, the merges, and every event kept.
#[derive(Debug, Default)]
pub struct Roster {
    events: Vec<Event>,
    /// In the order introduced, so the one at index `i` is `c{i + 1}`.
    characters: Vec<Character>,
    list_all_survivors: bool,
}

/// A relation the roster holds ([`Roster::held`]), its ends the survivors of the ends it was stated with. For a
/// [directed](RelationKind::directed) kind it runs from `from` to `to`; for the others the two are in no order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Held<'a> {
    pub(crate) from: &'a str,
    pub(crate) to: &'a str,
    pub(crate) kind: RelationKind,
    pub(crate) note: &'a str,
}

impl Held<'_> {
    /// Whether this is the fact a relation of `kind` from `from` to `to` states ([`fact`]).
    pub(crate) fn is_fact(&self, from: &str, kind: RelationKind, to: &str) -> bool {
        fact(self.from, self.kind, self.to) == fact(from, kind, to)
    }
}

/// One id given out, and what its own events say of it. A character merged away keeps its record, and what the
/// roster answers about a character it answers for the survivor ([`Roster::survivor`]), from the records of
/// the survivor and of every character merged into it, but for the name it is shown under, which is the
/// survivor's own.
#[derive(Debug)]
struct Character {
    id: String,
    /// Every name its events gave it, in the order given.
    names: Vec<Name>,
    /// The name it is shown under, as the fold picks it: the name it was introduced under, replaced by a `Named`
    /// name, or by the name a character merged into it was shown under, only when that one outranks it
    /// ([`Name::rank`]), so of two alike the one already shown stays. Only a survivor's is read and kept up to date.
    shown: Name,
    /// The latest chapter an event names it in.
    last: u32,
    /// The character a same-as merged it into, which may have been merged since.
    merged_into: Option<usize>,
}

impl Roster {
    pub fn new() -> Roster {
        Roster::default()
    }

    #[cfg(feature = "collections")]
    pub(super) fn for_groups() -> Self {
        Self { list_all_survivors: true, ..Self::default() }
    }

    /// Every event kept, in order: `seq` runs from 1.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Every id given out, merged ones included, in the order given.
    pub fn entities(&self) -> Vec<Entity> {
        self.characters
            .iter()
            .map(|character| Entity { id: character.id.clone(), kind: EntityKind::Character })
            .collect()
    }

    /// Companions from the accepted events before a provisional group's first call. Each original ID can
    /// contribute context from its own introduction group even if it has since merged into another ID.
    pub(super) fn description_context<'a>(&'a self, listed: &'a [String]) -> Vec<(&'a str, Vec<&'a str>)> {
        if !self.list_all_survivors {
            return Vec::new();
        }

        let mut introductions = HashMap::new();
        let mut occupants: HashMap<_, Vec<_>> = HashMap::new();
        for event in self.events() {
            let block = (event.at.document, event.at.block);
            match &event.body {
                EventBody::Introduced { entity, .. } => {
                    introductions.insert(entity.as_str(), (event.chapter, vec![block]));
                    occupants.entry(block).or_default().push(self.survivor(entity));
                }
                EventBody::Appeared { entity } => {
                    occupants.entry(block).or_default().push(self.survivor(entity));
                }
                EventBody::Alias { entity, .. } => {
                    if let Some((group, blocks)) = introductions.get_mut(entity.as_str())
                        && *group == event.chapter
                    {
                        blocks.push(block);
                    }
                }
                _ => {}
            }
        }

        // Gather every occupant first: reply order need not match who appeared first in a block.
        let mut context: HashMap<_, HashSet<_>> = HashMap::new();
        for (original, (_, blocks)) in introductions {
            let id = self.survivor(original);
            if self.shown_rank(id) == 0 {
                let companions = context.entry(id).or_default();
                for block in blocks {
                    if let Some(others) = occupants.get(&block) {
                        companions.extend(others.iter().copied().filter(|&other| other != id));
                    }
                }
            }
        }

        listed
            .iter()
            .filter_map(|id| {
                let companions = context.get(id.as_str())?;
                let ordered: Vec<_> =
                    listed.iter().map(String::as_str).filter(|other| companions.contains(other)).collect();
                (!ordered.is_empty()).then_some((id.as_str(), ordered))
            })
            .collect()
    }

    /// Listed provisional survivors still unnamed and first introduced in the preceding group.
    pub(super) fn recent_descriptions<'a>(&self, number: u32, listed: &'a [String]) -> Vec<&'a str> {
        if !self.list_all_survivors || number <= 1 {
            return Vec::new();
        }

        let mut introductions: HashMap<_, u32> = HashMap::new();
        for event in self.events() {
            if let EventBody::Introduced { entity, .. } = &event.body {
                introductions
                    .entry(self.survivor(entity))
                    .and_modify(|first| *first = (*first).min(event.chapter))
                    .or_insert(event.chapter);
            }
        }

        listed
            .iter()
            .map(String::as_str)
            .filter(|&id| introductions.get(id) == Some(&(number - 1)) && self.shown_rank(id) == 0)
            .collect()
    }

    /// The ids a prompt for this chapter lists, in id order: each surviving character one of whose names, or a
    /// surname labelled in one of them, stands in the chapter, or that was last seen in one of the two chapters
    /// before it. A merged-away id is never listed; its survivor carries its names and its chapters. A surname
    /// stands in the chapter as `locate_surname` finds it: of more than one letter or syllable, and in its own
    /// case where its script has case.
    ///
    /// A provisional roster keeps every surviving id available across groups, even after a gap in mentions.
    ///
    /// The surname reaches a character the chapter names in a form it has not carried yet: one met as "Mrs.
    /// Marsh" and written "Ada Marsh" here would otherwise go unlisted, and the model would give it a second id.
    pub fn listed(&self, chapter: &ChapterText) -> Vec<String> {
        let number = chapter.number;
        (0..self.characters.len())
            .filter(|&index| self.characters[index].merged_into.is_none())
            .filter(|&root| {
                if self.list_all_survivors {
                    return true;
                }
                let last = self.members(root).map(|member| member.last).max().unwrap_or(0);
                let recent = last < number && number <= last.saturating_add(2);
                recent
                    || self.names(root).any(|name| {
                        let surname = name.surname.as_deref();
                        locate_name(chapter, &name.text).is_some()
                            || surname.is_some_and(|surname| locate_surname(chapter, surname).is_some())
                    })
            })
            .map(|root| self.characters[root].id.clone())
            .collect()
    }

    /// The id that stands for `id`'s character now: `id` itself, or the survivor of the same-as that merged it
    /// away, followed through every later merge.
    pub(crate) fn survivor<'a>(&'a self, id: &'a str) -> &'a str {
        match self.index(id) {
            Some(index) => &self.characters[self.root(index)].id,
            None => id,
        }
    }

    /// The relations the roster holds, as both calls' prompts list them and an overturn is checked against them:
    /// each fact ([`fact`]) stated since the last overturn of it, once, under the note first given since then, in
    /// the order first stated since then.
    ///
    /// Each end is taken for its survivor first ([`Roster::survivor`]), the ends of an overturn too, so a merge does
    /// not drop a relation, and a relation whose two ends are now one character is held by none. An overturn covers
    /// every statement of its fact made before it, as the fold has it: the fact leaves the list until a later
    /// chapter states it again.
    pub(crate) fn held(&self) -> Vec<Held<'_>> {
        // Each overturn's fact, with its place in the log: it covers a statement placed before it.
        let overturns: Vec<(usize, (&str, &str, &str))> = self
            .events
            .iter()
            .enumerate()
            .filter_map(|(index, event)| match &event.body {
                EventBody::Overturned { from, to, kind, .. } => {
                    Some((index, fact(self.survivor(from), *kind, self.survivor(to))))
                }
                _ => None,
            })
            .collect();
        let mut facts = HashSet::new();
        let mut held = Vec::new();
        for (index, event) in self.events.iter().enumerate() {
            let EventBody::Relation { from, to, kind, note } = &event.body else { continue };
            let (from, to) = (self.survivor(from), self.survivor(to));
            let stated = fact(from, *kind, to);
            let covered = overturns.iter().any(|(at, overturned)| *at > index && *overturned == stated);
            if from != to && !covered && facts.insert(stated) {
                held.push(Held { from, to, kind: *kind, note });
            }
        }
        held
    }

    /// The id the next character introduced is given.
    pub(crate) fn next_id(&self) -> String {
        format!("c{}", self.characters.len() + 1)
    }

    /// The surviving character that carries a full name with `name`'s given name and surname, the lowest id when
    /// several do; `None` also when `name` is not a full name.
    pub(crate) fn holder(&self, name: &Name) -> Option<&str> {
        self.holders(name).min().map(|root| self.characters[root].id.as_str())
    }

    /// Whether a surviving character other than `id`'s carries a full name with `name`'s given name and surname.
    pub(crate) fn held_by_other(&self, id: &str, name: &Name) -> bool {
        let own = self.index(id).map(|index| self.root(index));
        self.holders(name).any(|root| Some(root) != own)
    }

    /// Whether `id`'s character carries a name whose text is `text`, compared reduced.
    pub(crate) fn carries(&self, id: &str, text: &str) -> bool {
        let text = reduce(text);
        self.index(id).is_some_and(|index| self.names(self.root(index)).any(|name| reduce(&name.text) == text))
    }

    /// `a` and `b`, two surviving characters, in the order a same-as names them: the one it keeps, then the one
    /// it merges away. It keeps the one shown under the higher-ranked name ([`Name::rank`]), and of two ranked
    /// alike the one introduced first, so "the stranger" joins Tom Reed and not the other way round.
    pub(crate) fn better_named<'a>(&self, a: &'a str, b: &'a str) -> (&'a str, &'a str) {
        let standing = |id: &str| (Reverse(self.shown_rank(id)), self.index(id));
        if standing(b) < standing(a) { (b, a) } else { (a, b) }
    }

    /// The name `id`'s surviving character is shown under now.
    pub(crate) fn shown_name(&self, id: &str) -> Option<&Name> {
        let root = self.root(self.index(id)?);
        Some(&self.characters[root].shown)
    }

    /// The rank of the name `id`'s character is shown under now.
    pub(crate) fn shown_rank(&self, id: &str) -> u8 {
        self.shown_name(id).map_or(0, Name::rank)
    }

    /// The name `id`'s character is shown under now, and every other name it carries, each once: its own and
    /// those of the characters merged into it, the earliest introduced first and each one's in the order given.
    /// `None` for an id never given out.
    pub(crate) fn names_of(&self, id: &str) -> Option<(&str, Vec<&str>)> {
        let root = self.root(self.index(id)?);
        let shown = self.characters[root].shown.text.as_str();
        let mut others: Vec<&str> = Vec::new();
        for name in self.names(root) {
            if name.text != shown && !others.contains(&name.text.as_str()) {
                others.push(&name.text);
            }
        }
        Some((shown, others))
    }

    /// Appends an event of chapter `chapter`, numbered after the last, and takes in what it says. An
    /// `Introduced` event gives out [`Roster::next_id`] and no other id: the character at index `i` is
    /// `c{i + 1}`, so an id given out of turn would be given out again.
    pub(crate) fn push(&mut self, chapter: u32, at: Position, quote: String, body: EventBody) {
        match &body {
            EventBody::Introduced { entity, name } => {
                debug_assert_eq!(*entity, self.next_id(), "an introduction gives out the next id");
                self.characters.push(Character {
                    id: entity.clone(),
                    names: vec![name.clone()],
                    shown: name.clone(),
                    last: chapter,
                    merged_into: None,
                });
            }
            EventBody::Named { entity, name } => self.give(entity, name, true),
            EventBody::Alias { entity, name } => self.give(entity, name, false),
            EventBody::Appeared { .. } | EventBody::Relation { .. } | EventBody::Overturned { .. } => {}
            EventBody::SameAs { entity, other } => {
                if let (Some(survivor), Some(other)) = (self.index(entity), self.index(other)) {
                    let (survivor, other) = (self.root(survivor), self.root(other));
                    if survivor != other {
                        self.characters[other].merged_into = Some(survivor);
                        if self.characters[other].shown.rank() > self.characters[survivor].shown.rank() {
                            self.characters[survivor].shown = self.characters[other].shown.clone();
                        }
                    }
                }
            }
        }
        for id in named_ids(&body) {
            if let Some(index) = self.index(id) {
                let character = &mut self.characters[index];
                character.last = character.last.max(chapter);
            }
        }
        let seq = self.events.last().map_or(1, |event| event.seq + 1);
        self.events.push(Event { seq, chapter, at, quote, body });
    }

    /// Adds `name` to the names of `id`'s own record. A name it may be `shown` under replaces the one its
    /// character is shown under when it outranks that one.
    fn give(&mut self, id: &str, name: &Name, shown: bool) {
        if let Some(index) = self.index(id) {
            let root = self.root(index);
            if shown && name.rank() > self.characters[root].shown.rank() {
                self.characters[root].shown = name.clone();
            }
            self.characters[index].names.push(name.clone());
        }
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.characters.iter().position(|character| character.id == id)
    }

    /// The index of the character that stands for the one at `index` now.
    fn root(&self, mut index: usize) -> usize {
        while let Some(next) = self.characters[index].merged_into {
            index = next;
        }
        index
    }

    /// The characters the one at `root` stands for: itself and every character merged into it.
    fn members(&self, root: usize) -> impl Iterator<Item = &Character> {
        (0..self.characters.len()).filter(move |&index| self.root(index) == root).map(|index| &self.characters[index])
    }

    /// Every name the character at `root` carries, its own and those of the characters merged into it.
    fn names(&self, root: usize) -> impl Iterator<Item = &Name> {
        self.members(root).flat_map(|member| &member.names)
    }

    /// The surviving characters that carry a full name with `name`'s given name and surname, compared reduced; none
    /// when `name` is not a full name.
    fn holders(&self, name: &Name) -> impl Iterator<Item = usize> {
        let wanted = full_name(name);
        (0..self.characters.len())
            .filter(move |&index| {
                wanted.is_some() && self.characters[index].names.iter().any(|carried| full_name(carried) == wanted)
            })
            .map(|index| self.root(index))
    }
}

/// A name's given name and surname, reduced, when it has both.
fn full_name(name: &Name) -> Option<(String, String)> {
    Some((reduce(name.given.as_deref()?), reduce(name.surname.as_deref()?)))
}

/// The ids an event names.
fn named_ids(body: &EventBody) -> Vec<&str> {
    match body {
        EventBody::Introduced { entity, .. }
        | EventBody::Named { entity, .. }
        | EventBody::Alias { entity, .. }
        | EventBody::Appeared { entity } => vec![entity],
        EventBody::Relation { from, to, .. } | EventBody::Overturned { from, to, .. } => vec![from, to],
        EventBody::SameAs { entity, other } => vec![entity, other],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold::Folder;

    fn name(text: &str, given: Option<&str>, surname: Option<&str>) -> Name {
        Name {
            text: text.into(),
            given: given.map(Into::into),
            surname: surname.map(Into::into),
            title: None,
            title_sex: None,
        }
    }

    #[cfg(feature = "collections")]
    mod description_tests {
        use super::*;

        fn push(roster: &mut Roster, group: u32, document: u32, block: u32, body: EventBody) {
            roster.push(group, Position { document, block }, "quote".into(), body);
        }

        fn introduced(id: &str, name: Name) -> EventBody {
            EventBody::Introduced { entity: id.into(), name }
        }

        fn person(id: &str, given: &str) -> EventBody {
            introduced(id, name(given, Some(given), None))
        }

        fn alias(id: &str, text: &str) -> EventBody {
            EventBody::Alias { entity: id.into(), name: name(text, None, None) }
        }

        fn merge(id: &str, other: &str) -> EventBody {
            EventBody::SameAs { entity: id.into(), other: other.into() }
        }

        fn listed(roster: &Roster, number: u32) -> Vec<String> {
            roster.listed(&ChapterText {
                number,
                toc_entry: number,
                title: String::new(),
                documents: 0..0,
                blocks: vec![],
            })
        }

        #[test]
        fn description_context_alias_and_position() {
            for (mut roster, expected) in [(Roster::for_groups(), vec![("c2", vec!["c1"])]), (Roster::new(), vec![])] {
                push(&mut roster, 1, 0, 1, person("c1", "Ada"));
                push(&mut roster, 1, 0, 2, introduced("c2", name("her guide", None, None)));
                push(&mut roster, 1, 0, 4, person("c3", "Bea"));
                push(&mut roster, 1, 0, 5, person("c4", "Cleo"));
                push(&mut roster, 1, 1, 4, alias("c2", "the messenger"));
                push(&mut roster, 1, 1, 4, EventBody::Appeared { entity: "c1".into() });
                push(
                    &mut roster,
                    1,
                    1,
                    4,
                    EventBody::Relation {
                        from: "c2".into(),
                        to: "c4".into(),
                        kind: RelationKind::Friend,
                        note: "friends".into(),
                    },
                );
                push(&mut roster, 2, 1, 5, alias("c2", "the courier"));
                push(&mut roster, 2, 1, 5, person("c5", "Dee"));
                let listed = listed(&roster, 3);
                assert_eq!(listed, ["c1", "c2", "c3", "c4", "c5"]);
                let rows = roster.description_context(&listed);
                assert_eq!(rows, expected);
            }
        }

        #[test]
        fn description_context_merge_order() {
            let mut roster = Roster::for_groups();
            push(&mut roster, 1, 0, 0, person("c1", "Ada"));
            push(&mut roster, 1, 0, 0, person("c2", "Bea"));
            push(&mut roster, 1, 0, 2, person("c3", "Beatrice"));
            push(&mut roster, 1, 0, 1, introduced("c4", name("the guard", None, None)));
            push(&mut roster, 1, 0, 3, introduced("c5", name("the sentry", None, None)));
            for (id, given, block) in
                [("c6", "Cleo", 4), ("c7", "Dee", 5), ("c8", "Eli", 6), ("c9", "Fay", 7), ("c10", "Gus", 3)]
            {
                push(&mut roster, 1, 0, block, person(id, given));
            }
            push(&mut roster, 1, 0, 3, EventBody::Appeared { entity: "c2".into() });
            push(&mut roster, 1, 0, 1, EventBody::Appeared { entity: "c3".into() });
            push(&mut roster, 1, 0, 3, EventBody::Appeared { entity: "c4".into() });
            push(&mut roster, 2, 0, 10, merge("c4", "c5"));
            push(&mut roster, 2, 0, 10, merge("c2", "c3"));
            let listed = listed(&roster, 3);
            let rows = roster.description_context(&listed);
            assert_eq!(rows, vec![("c4", vec!["c2", "c10"])]);
        }

        #[test]
        fn description_context_promotion() {
            for by_merge in [false, true] {
                let mut roster = Roster::for_groups();
                let title = Name { title: Some("Captain".into()), ..name("Captain", None, None) };
                push(&mut roster, 1, 0, 0, introduced("c1", title));
                push(&mut roster, 1, 0, 0, person("c2", "Ada"));
                assert_eq!(roster.description_context(&listed(&roster, 2)), vec![("c1", vec!["c2"])]);

                if by_merge {
                    push(&mut roster, 2, 0, 10, person("c3", "Bea"));
                    push(&mut roster, 2, 0, 10, merge("c3", "c1"));
                    assert_eq!(roster.shown_rank("c3"), 1);
                } else {
                    push(
                        &mut roster,
                        2,
                        0,
                        10,
                        EventBody::Named { entity: "c1".into(), name: name("Bea", Some("Bea"), None) },
                    );
                }
                let listed = listed(&roster, 3);
                let rows = roster.description_context(&listed);
                assert!(rows.is_empty());
            }
        }

        #[test]
        fn description_context_obeys_listed_order_and_membership() {
            let mut roster = Roster::for_groups();
            push(&mut roster, 1, 0, 5, introduced("c1", name("her guide", None, None)));
            push(&mut roster, 1, 0, 2, introduced("c2", name("the cook", None, None)));
            push(&mut roster, 1, 0, 5, person("c3", "Ada"));
            push(&mut roster, 1, 0, 2, person("c4", "Bea"));
            push(&mut roster, 1, 0, 5, person("c5", "Cleo"));
            let mut listed = listed(&roster, 2);
            assert_eq!(listed.pop().as_deref(), Some("c5"));
            let rows = roster.description_context(&listed);
            assert_eq!(rows, vec![("c1", vec!["c3"]), ("c2", vec!["c4"])]);
        }

        #[test]
        fn recent_descriptions_order_and_rank() {
            for (mut roster, provisional) in [(Roster::for_groups(), true), (Roster::new(), false)] {
                push(&mut roster, 1, 0, 0, introduced("c1", name("the guard", None, None)));
                push(&mut roster, 2, 0, 10, EventBody::Appeared { entity: "c1".into() });
                push(&mut roster, 2, 0, 10, alias("c1", "the sentry"));
                let title = Name { title: Some("Captain".into()), ..name("Captain", None, None) };
                push(&mut roster, 2, 0, 11, introduced("c2", title));
                push(&mut roster, 2, 0, 12, introduced("c3", name("the cook", None, None)));
                push(&mut roster, 2, 0, 13, introduced("c4", name("the clerk", None, None)));
                push(
                    &mut roster,
                    2,
                    0,
                    12,
                    EventBody::Named { entity: "c3".into(), name: name("Ada", Some("Ada"), None) },
                );
                push(
                    &mut roster,
                    2,
                    0,
                    13,
                    EventBody::Named { entity: "c4".into(), name: name("Marsh", None, Some("Marsh")) },
                );
                for (id, given, block) in
                    [("c5", "Bea", 14), ("c6", "Cleo", 15), ("c7", "Dee", 16), ("c8", "Eli", 17), ("c9", "Fay", 18)]
                {
                    push(&mut roster, 2, 0, block, person(id, given));
                }
                push(&mut roster, 2, 0, 19, introduced("c10", name("the courier", None, None)));

                let ids = listed(&roster, 3);
                let subset = ["c10".into()];
                if provisional {
                    assert_eq!(roster.recent_descriptions(3, &ids), ["c2", "c10"]);
                    assert_eq!(roster.recent_descriptions(3, &subset), ["c10"]);
                    let third =
                        ChapterText { number: 3, toc_entry: 3, title: String::new(), documents: 0..0, blocks: vec![] };
                    let request = crate::extract::prompt(&roster, &third);
                    assert!(request.contains("Unnamed characters first recorded in the preceding group: c2, c10\n"));
                } else {
                    assert!(roster.recent_descriptions(3, &ids).is_empty());
                    assert!(roster.recent_descriptions(3, &subset).is_empty());
                }
                assert!(roster.recent_descriptions(4, &ids).is_empty());
            }
        }

        #[test]
        fn recent_descriptions_follow_merges() {
            for (first_group, named) in [(2, false), (1, false), (2, true)] {
                for (keep, other) in [("c1", "c2"), ("c2", "c1")] {
                    let mut roster = Roster::for_groups();
                    let first_block = if first_group == 1 { 9 } else { 10 };
                    push(&mut roster, first_group, 0, first_block, introduced("c1", name("the guard", None, None)));
                    let second =
                        if named { person("c2", "Ada") } else { introduced("c2", name("the sentry", None, None)) };
                    push(&mut roster, 2, 0, 11, second);
                    push(&mut roster, 2, 0, 12, merge(keep, other));
                    let ids = listed(&roster, 3);
                    let refs = roster.recent_descriptions(3, &ids);
                    if first_group == 2 && !named {
                        assert_eq!(refs, [keep]);
                    } else {
                        assert!(refs.is_empty());
                    }
                }
            }
        }
    }

    /// A same-as that keeps the worse named of two shows the survivor under the other's name, and a name given
    /// to a character before the merge stays among its other names, as the fold has them.
    #[test]
    fn names_are_the_folds() {
        let mut roster = Roster::new();
        let mut push = |chapter, body| roster.push(chapter, Position { document: 1, block: 0 }, "quote".into(), body);
        push(1, EventBody::Introduced { entity: "c1".into(), name: name("the stranger", None, None) });
        push(1, EventBody::Introduced { entity: "c2".into(), name: name("Tom Reed", Some("Tom"), Some("Reed")) });
        push(1, EventBody::Named { entity: "c1".into(), name: name("Tom", Some("Tom"), None) });
        push(2, EventBody::SameAs { entity: "c1".into(), other: "c2".into() });

        let mut folder = Folder::new();
        folder.start_book("book");
        roster.events().iter().for_each(|event| folder.apply(event));
        let cast = folder.finish();
        let [character] = cast.characters.as_slice() else { panic!("{cast:?}") };
        let aliases: Vec<&str> = character.aliases.iter().map(|alias| alias.text.as_str()).collect();
        assert_eq!(roster.names_of("c1"), Some((character.name.text.as_str(), aliases.clone())));
        assert_eq!(roster.names_of("c2"), Some((character.name.text.as_str(), aliases)));
        assert_eq!(character.name.text, "Tom Reed");
    }

    /// An id given out of turn would leave `next_id` to give it out a second time.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "the next id")]
    fn introduction_gives_out_the_next_id() {
        let name = Name { text: "Pip".into(), given: Some("Pip".into()), surname: None, title: None, title_sex: None };
        let body = EventBody::Introduced { entity: "c2".into(), name };
        Roster::new().push(1, Position { document: 1, block: 0 }, "Pip".into(), body);
    }
}

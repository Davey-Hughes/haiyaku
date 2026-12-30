//! The optional stream of ten-block groups stored alongside a completed story.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::book::{check_reading_order, event_from_row, event_type};
use super::{StoryLayout, schema_version, story_key};
use crate::log::{Event, EventBody, RelationKind, Sex, fact};
use crate::provisional::{GROUP_SIZE, ID_PREFIX, Provisional, group_count, offset};
use crate::{Error, Result};

const FORMAT: u32 = 1;

/// Reads against the same snapshot as the caller's story layout.
pub(crate) fn read_provisional_in(conn: &Connection, layout: &StoryLayout) -> Result<Option<Provisional>> {
    if schema_version(conn)? == Some(3) {
        return Ok(None);
    }
    let key = story_key(&layout.file, &layout.id)?;
    let header = conn
        .query_row("SELECT format, group_size FROM main.haiyaku_provisional WHERE book = ?1", [&key], |row| {
            Ok((row.get::<_, u32>(0)?, row.get::<_, u32>(1)?))
        })
        .optional()
        .map_err(|error| row_error(layout, error.into()))?;
    let Some((format, size)) = header else {
        let stray: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM main.haiyaku_provisional_group WHERE book = ?1)
                 OR EXISTS (SELECT 1 FROM main.haiyaku_provisional_event WHERE book = ?1)",
            [&key],
            |row| row.get(0),
        )?;
        if stray {
            return Err(invalid(layout, "group or event rows have no header"));
        }
        return Ok(None);
    };
    if format != FORMAT || size as usize != GROUP_SIZE {
        return Err(invalid(layout, format!("unsupported format {format} or group size {size}")));
    }
    let has_story: bool =
        conn.query_row("SELECT EXISTS (SELECT 1 FROM main.haiyaku_story WHERE book = ?1)", [&key], |row| row.get(0))?;
    if !has_story {
        return Err(invalid(layout, "header has no story"));
    }

    let mut groups =
        conn.prepare("SELECT number, event_count FROM main.haiyaku_provisional_group WHERE book = ?1 ORDER BY number")?;
    let mut rows = groups.query([&key])?;
    let mut counts = Vec::new();
    while let Some(row) = rows.next()? {
        let number: u32 = row.get(0).map_err(|error| row_error(layout, error.into()))?;
        if number as usize != counts.len() + 1 {
            return Err(invalid(layout, format!("unexpected group number {number}")));
        }
        counts.push(row.get(1).map_err(|error| row_error(layout, error.into()))?);
    }

    let mut statement = conn.prepare(
        "SELECT seq, number AS chapter, document, block, quote, type,
                name_entity, text, given, surname, title, title_sex, appearance_entity,
                from_entity, to_entity, kind, note, same_as_entity, other,
                overturn_from, overturn_to, overturn_kind, overturn_note
         FROM main.haiyaku_provisional_event WHERE book = ?1 ORDER BY seq",
    )?;
    let mut rows = statement.query([&key])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let event = event_from_row(row, &key).map_err(|error| row_error(layout, error))?;
        check_unused_fields(row, layout, &event)?;
        events.push(event);
    }

    let data = Provisional { counts, events };
    validate(conn, layout, &key, &data)?;
    Ok(Some(data))
}

/// Changes the stream in the caller's immediate transaction, after the story and ordinary log are stored.
pub(super) fn replace_in(conn: &Connection, layout: &StoryLayout, data: Option<&Provisional>) -> Result<()> {
    if data.is_none() && schema_version(conn)? == Some(3) {
        return Ok(());
    }
    let key = story_key(&layout.file, &layout.id)?;
    if let Some(data) = data {
        validate(conn, layout, &key, data)?;
    }
    // Include any orphan rows left by a writer that had foreign keys off.
    conn.execute("DELETE FROM main.haiyaku_provisional_event WHERE book = ?1", [&key])?;
    conn.execute("DELETE FROM main.haiyaku_provisional_group WHERE book = ?1", [&key])?;
    conn.execute("DELETE FROM main.haiyaku_provisional WHERE book = ?1", [&key])?;
    let Some(data) = data else { return Ok(()) };

    conn.execute(
        "INSERT INTO main.haiyaku_provisional (book, format, group_size) VALUES (?1, ?2, ?3)",
        params![key, FORMAT, GROUP_SIZE as u32],
    )?;
    let mut group =
        conn.prepare("INSERT INTO main.haiyaku_provisional_group (book, number, event_count) VALUES (?1, ?2, ?3)")?;
    for (index, count) in data.counts.iter().enumerate() {
        group.execute(params![key, index as i64 + 1, count])?;
    }
    insert_events(conn, &key, &data.events)
}

fn invalid(layout: &StoryLayout, reason: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("provisional stream for story {:?}: {reason}", layout.id))
}

fn row_error(layout: &StoryLayout, error: Error) -> Error {
    match error {
        Error::Sqlite(
            rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::FromSqlConversionFailure(..),
        ) => invalid(layout, error),
        other => other,
    }
}

/// Decoding checks required fields; also reject fields that would otherwise be ignored.
fn check_unused_fields(row: &Row<'_>, layout: &StoryLayout, event: &Event) -> Result<()> {
    let types: &[(&[&str], &[&str])] = &[
        (&["introduced", "named", "alias"], &["name_entity", "text", "given", "surname", "title", "title_sex"]),
        (&["appeared"], &["appearance_entity"]),
        (&["relation"], &["from_entity", "to_entity", "kind", "note"]),
        (&["same_as"], &["same_as_entity", "other"]),
        (&["overturned"], &["overturn_from", "overturn_to", "overturn_kind", "overturn_note"]),
    ];
    for &(variants, columns) in types {
        if !variants.contains(&event_type(&event.body)) {
            for &column in columns {
                if row.get_ref(column)?.data_type() != rusqlite::types::Type::Null {
                    return Err(invalid(layout, format!("event {} has an unexpected {column} field", event.seq)));
                }
            }
        }
    }
    Ok(())
}

fn validate(conn: &Connection, layout: &StoryLayout, key: &str, data: &Provisional) -> Result<()> {
    if layout.chapter_starts.len() != 1 {
        return Err(invalid(layout, "expected exactly one chapter"));
    }
    let expected = group_count(offset(layout, &layout.end)?);
    if expected == 0 || data.counts.len() != expected {
        return Err(invalid(layout, format!("invalid group count {}, layout allows {expected}", data.counts.len())));
    }
    check_reading_order(&data.events)?;

    let mut statement = conn.prepare("SELECT id FROM main.haiyaku_entity WHERE book = ?1 AND id GLOB ?2")?;
    let ordinary: HashSet<String> = statement
        .query_map(params![key, format!("{ID_PREFIX}*")], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut roster = Roster::default();
    let mut remaining = data.events.as_slice();
    for (index, &count) in data.counts.iter().enumerate() {
        let number = index + 1;
        let Some((events, rest)) = remaining.split_at_checked(count as usize) else {
            return Err(invalid(
                layout,
                format!("group {number} declares {count} events, only {} remain", remaining.len()),
            ));
        };
        for event in events {
            let wrong_group = || invalid(layout, format!("event {} is outside its recorded group {number}", event.seq));
            if event.chapter as usize != number || event.at == layout.end {
                return Err(wrong_group());
            }
            if offset(layout, &event.at)? / GROUP_SIZE + 1 != number {
                return Err(wrong_group());
            }
            check_body(layout, event, &ordinary, &mut roster)?;
        }
        remaining = rest;
    }
    if !remaining.is_empty() {
        return Err(invalid(layout, "events remain after the declared group counts"));
    }
    Ok(())
}

#[derive(Default)]
struct Roster<'a> {
    introduced: HashSet<&'a str>,
    merged_into: HashMap<&'a str, &'a str>,
    relations: Vec<Claim<'a>>,
}

struct Claim<'a> {
    from: &'a str,
    to: &'a str,
    kind: RelationKind,
    stated: bool,
}

impl<'a> Roster<'a> {
    fn survivor(&self, mut id: &'a str) -> &'a str {
        while let Some(&next) = self.merged_into.get(id) {
            id = next;
        }
        id
    }

    fn related(&self, entity: &str, other: &str) -> bool {
        // Even an overturned relation was recorded between two characters. Its ends follow any intervening merges.
        self.relations.iter().filter(|claim| claim.stated).any(|claim| {
            let ends = (self.survivor(claim.from), self.survivor(claim.to));
            ends == (entity, other) || ends == (other, entity)
        })
    }

    fn active(&self, from: &str, kind: RelationKind, to: &str) -> bool {
        let wanted = fact(from, kind, to);
        // Resolve both statements and overturns through merges so far, then let the latest matching event decide.
        self.relations
            .iter()
            .rev()
            .find(|claim| fact(self.survivor(claim.from), claim.kind, self.survivor(claim.to)) == wanted)
            .is_some_and(|claim| claim.stated)
    }
}

fn check_body<'a>(
    layout: &StoryLayout,
    event: &'a Event,
    ordinary: &HashSet<String>,
    roster: &mut Roster<'a>,
) -> Result<()> {
    let bad_event = |reason: &str| invalid(layout, format!("event {} {reason}", event.seq));
    let check_name = |name: &crate::log::Name| {
        if name.text.trim().is_empty() { Err(bad_event("has an empty name")) } else { Ok(()) }
    };
    let require = |id: &str| {
        if roster.introduced.contains(id) && !roster.merged_into.contains_key(id) {
            Ok(())
        } else {
            Err(invalid(layout, format!("event {} references unknown or merged entity {id:?}", event.seq)))
        }
    };
    if event.quote.trim().is_empty() {
        return Err(bad_event("has an empty evidence quote"));
    }
    match &event.body {
        EventBody::Introduced { entity, name } => {
            check_name(name)?;
            let valid_id = entity.strip_prefix('c').is_some_and(|number| {
                !number.is_empty() && !number.starts_with('0') && number.bytes().all(|byte| byte.is_ascii_digit())
            });
            if !valid_id {
                return Err(bad_event("has an invalid provisional id"));
            }
            if !roster.introduced.insert(entity) {
                return Err(bad_event("introduces an entity twice"));
            }
            if ordinary.contains(&format!("{ID_PREFIX}{entity}")) {
                return Err(bad_event("has a scoped id that collides with an ordinary entity"));
            }
        }
        EventBody::Named { entity, name } | EventBody::Alias { entity, name } => {
            check_name(name)?;
            require(entity)?;
        }
        EventBody::Appeared { entity } => require(entity)?,
        body @ (EventBody::Relation { from, to, kind, .. } | EventBody::Overturned { from, to, kind, .. }) => {
            require(from)?;
            require(to)?;
            if from == to {
                return Err(bad_event("relates an entity to itself"));
            }
            let stated = matches!(body, EventBody::Relation { .. });
            if !stated && !roster.active(from, *kind, to) {
                return Err(bad_event("overturns a fact with no active relation"));
            }
            roster.relations.push(Claim { from, to, kind: *kind, stated });
        }
        EventBody::SameAs { entity, other } => {
            require(entity)?;
            require(other)?;
            if entity == other {
                return Err(bad_event("merges an entity with itself"));
            }
            if roster.related(entity, other) {
                return Err(bad_event("merges related entities"));
            }
            roster.merged_into.insert(other, entity);
        }
    }
    Ok(())
}

fn insert_events(conn: &Connection, key: &str, events: &[Event]) -> Result<()> {
    let mut name = conn.prepare(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, name_entity, text, given, surname, title, title_sex)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    let mut appear = conn.prepare(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, appearance_entity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let mut relate = conn.prepare(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, from_entity, to_entity, kind, note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    let mut merge = conn.prepare(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, same_as_entity, other)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    let mut overturn = conn.prepare(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, overturn_from, overturn_to, overturn_kind, overturn_note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    for event in events {
        let (group, seq, doc, block, ty, quote) =
            (event.chapter, event.seq, event.at.document, event.at.block, event_type(&event.body), &event.quote);
        match &event.body {
            EventBody::Introduced { entity, name: n }
            | EventBody::Named { entity, name: n }
            | EventBody::Alias { entity, name: n } => name.execute(params![
                key,
                group,
                seq,
                doc,
                block,
                ty,
                quote,
                entity,
                n.text,
                n.given,
                n.surname,
                n.title,
                n.title_sex.map(Sex::as_str)
            ])?,
            EventBody::Appeared { entity } => {
                appear.execute(params![key, group, seq, doc, block, ty, quote, entity])?
            }
            EventBody::Relation { from, to, kind, note } => {
                relate.execute(params![key, group, seq, doc, block, ty, quote, from, to, kind.as_str(), note])?
            }
            EventBody::SameAs { entity, other } => {
                merge.execute(params![key, group, seq, doc, block, ty, quote, entity, other])?
            }
            EventBody::Overturned { from, to, kind, note } => {
                overturn.execute(params![key, group, seq, doc, block, ty, quote, from, to, kind.as_str(), note])?
            }
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::TransactionBehavior;

    use super::*;
    use crate::fold::EntityKey;
    use crate::log::{BookLog, BookRecord, Chapter, Document, Entity, EntityKind, Name, Position};
    use crate::provisional::scope_ids;
    use crate::store::collection::write_story_in;
    use crate::store::{
        Link, LinkMethod, Order, Series, SpineLayout, migrate, put_links, put_series, read_book, read_layout,
        read_links, story_key, write_story,
    };

    fn at(block: u32) -> Position {
        Position { document: 0, block }
    }

    fn event(seq: u32, chapter: u32, block: u32, quote: &str, body: EventBody) -> Event {
        Event { seq, chapter, at: at(block), quote: quote.into(), body }
    }

    fn name(text: &str) -> Name {
        Name { text: text.into(), given: None, surname: None, title: None, title_sex: None }
    }

    fn introduce(id: &str, text: &str) -> EventBody {
        EventBody::Introduced { entity: id.into(), name: name(text) }
    }

    fn merge(entity: &str, other: &str) -> EventBody {
        EventBody::SameAs { entity: entity.into(), other: other.into() }
    }

    fn fixture() -> Result<(Connection, StoryLayout, BookLog)> {
        let mut conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&conn)?;
        let layout = StoryLayout {
            file: "a".repeat(64),
            id: "island".into(),
            block_version: 1,
            spine: vec![SpineLayout { path: "island.xhtml".into(), blocks: 34 }],
            chapter_starts: vec![at(2)],
            end: at(33),
        };
        let log = BookLog {
            book: BookRecord {
                sha256: story_key(&layout.file, &layout.id)?,
                title: "The Island".into(),
                language: "en".into(),
                backend: "recorded".into(),
                model: "none".into(),
                prompt_version: 1,
                extracted_at: "2026-12-29T00:00:00Z".into(),
            },
            chapters: vec![Chapter {
                number: 1,
                toc_entry: 0,
                title: "Dawn".into(),
                seconds: 0.0,
                cost_usd: None,
                kept: 1,
                rejected: 0,
            }],
            documents: vec![Document { ordinal: 0, path: "island.xhtml".into(), chapter: None }],
            entities: vec![Entity { id: "ada".into(), kind: EntityKind::Character }],
            events: vec![event(1, 1, 2, "Ada lit the lamp.", introduce("ada", "Ada"))],
        };
        write_story(&mut conn, &layout, &log, false)?;
        Ok((conn, layout, log))
    }

    fn stream() -> Provisional {
        Provisional {
            counts: vec![2, 0, 5],
            events: vec![
                event(1, 1, 7, "Ada ran.", introduce("c1", "Ada")),
                event(2, 1, 2, "Bo waited.", introduce("c2", "Bo")),
                event(3, 3, 24, "The keeper spoke.", introduce("c3", "the keeper")),
                event(
                    4,
                    3,
                    25,
                    "Miss Ada Hill",
                    EventBody::Named {
                        entity: "c1".into(),
                        name: Name {
                            text: "Miss Ada Hill".into(),
                            given: Some("Ada".into()),
                            surname: Some("Hill".into()),
                            title: Some("Miss".into()),
                            title_sex: Some(Sex::Female),
                        },
                    },
                ),
                event(
                    5,
                    3,
                    26,
                    "Ada had helped Bo.",
                    EventBody::Relation {
                        from: "c1".into(),
                        to: "c2".into(),
                        kind: RelationKind::Ally,
                        note: "helped at the quay".into(),
                    },
                ),
                event(
                    6,
                    3,
                    28,
                    "That was just a story.",
                    EventBody::Overturned {
                        from: "c1".into(),
                        to: "c2".into(),
                        kind: RelationKind::Ally,
                        note: "never helped at all".into(),
                    },
                ),
                event(7, 3, 30, "The keeper was Ada.", merge("c3", "c1")),
            ],
        }
    }

    #[test]
    fn round_trips_all_seven_bodies() -> Result<()> {
        let (conn, layout, log) = fixture()?;
        let names = ["haiyaku_provisional", "haiyaku_provisional_group", "haiyaku_provisional_event"];
        for table in names {
            conn.execute_batch(&format!("CREATE TEMP TABLE {table} (note); INSERT INTO temp.{table} VALUES ('mine')"))?;
        }
        let mut expected = stream();
        replace_in(&conn, &layout, Some(&expected))?;
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(expected.clone()));
        assert_eq!(expected.counts, [2, 0, 5]);

        // Three introductions keep the related and merged pairs distinct.
        expected.events[3].body = EventBody::Alias { entity: "c1".into(), name: name("Miss Hill") };
        expected.events[5] = event(6, 3, 28, "Ada spoke again.", EventBody::Appeared { entity: "c1".into() });
        replace_in(&conn, &layout, Some(&expected))?;
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(expected));
        assert_eq!(read_book(&conn, &log.book.sha256)?, log);
        for table in names {
            let note: String = conn.query_row(&format!("SELECT note FROM temp.{table}"), [], |row| row.get(0))?;
            assert_eq!(note, "mine");
        }
        Ok(())
    }

    #[test]
    fn scopes_both_ends_of_every_reference() {
        let mut events = stream().events;
        events.push(event(8, 3, 30, "Miss Hill", EventBody::Alias { entity: "c3".into(), name: name("Miss Hill") }));
        events.push(event(9, 3, 30, "The keeper returned.", EventBody::Appeared { entity: "c3".into() }));
        for event in &mut events {
            scope_ids(&mut event.body);
        }
        let ids: Vec<_> = events
            .iter()
            .map(|event| match &event.body {
                EventBody::Introduced { entity, .. }
                | EventBody::Named { entity, .. }
                | EventBody::Alias { entity, .. }
                | EventBody::Appeared { entity } => (entity.as_str(), ""),
                EventBody::Relation { from, to, .. } | EventBody::Overturned { from, to, .. } => {
                    (from.as_str(), to.as_str())
                }
                EventBody::SameAs { entity, other } => (entity.as_str(), other.as_str()),
            })
            .collect();
        assert_eq!(
            ids,
            [
                ("p:c1", ""),
                ("p:c2", ""),
                ("p:c3", ""),
                ("p:c1", ""),
                ("p:c1", "p:c2"),
                ("p:c1", "p:c2"),
                ("p:c3", "p:c1"),
                ("p:c3", ""),
                ("p:c3", ""),
            ]
        );
    }

    #[test]
    fn missing_is_not_empty() -> Result<()> {
        let (conn, layout, _) = fixture()?;
        assert_eq!(read_provisional_in(&conn, &layout)?, None);
        let empty = Provisional { counts: vec![0, 0, 0], events: vec![] };
        replace_in(&conn, &layout, Some(&empty))?;
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(empty));
        replace_in(&conn, &layout, None)?;
        assert_eq!(read_provisional_in(&conn, &layout)?, None);
        conn.execute_batch("DROP TABLE main.haiyaku_provisional_event")?;
        assert!(read_provisional_in(&conn, &layout).is_err());
        conn.execute("UPDATE main.haiyaku_schema SET version = 3", [])?;
        assert_eq!(read_provisional_in(&conn, &layout)?, None);
        Ok(())
    }

    #[test]
    fn bad_group_is_rejected() -> Result<()> {
        let (damaged, layout, log) = fixture()?;
        replace_in(&damaged, &layout, Some(&stream()))?;
        damaged.pragma_update(None, "foreign_keys", false)?;
        damaged.pragma_update(None, "ignore_check_constraints", true)?;
        let cases = [
            ("orphan header", "DELETE FROM main.haiyaku_story"),
            ("headerless groups", "DELETE FROM main.haiyaku_provisional; DELETE FROM main.haiyaku_provisional_event"),
            ("headerless events", "DELETE FROM main.haiyaku_provisional; DELETE FROM main.haiyaku_provisional_group"),
            ("format", "UPDATE main.haiyaku_provisional SET format = 2"),
            ("group size", "UPDATE main.haiyaku_provisional SET group_size = 11"),
            ("missing empty group", "DELETE FROM main.haiyaku_provisional_group WHERE number = 2"),
            ("noncontiguous group", "UPDATE main.haiyaku_provisional_group SET number = 4 WHERE number = 2"),
            ("lost event", "DELETE FROM main.haiyaku_provisional_event WHERE seq = 7"),
            ("extra event", "UPDATE main.haiyaku_provisional_group SET event_count = 4 WHERE number = 3"),
            ("untrusted count", "UPDATE main.haiyaku_provisional_group SET event_count = 4294967295 WHERE number = 2"),
            ("sequence", "UPDATE main.haiyaku_provisional_event SET seq = 8 WHERE seq = 7"),
            ("wrong group", "UPDATE main.haiyaku_provisional_event SET block = 12 WHERE seq = 2"),
            ("wrong group number", "UPDATE main.haiyaku_provisional_event SET number = 2 WHERE seq = 2"),
            ("exclusive end", "UPDATE main.haiyaku_provisional_event SET block = 33 WHERE seq = 7"),
            ("excluded prefix", "UPDATE main.haiyaku_provisional_event SET block = 1 WHERE seq = 2"),
            (
                "lost introduction",
                "UPDATE main.haiyaku_provisional_event SET appearance_entity = name_entity,
                name_entity = NULL, text = NULL, type = 'appeared' WHERE seq = 1",
            ),
            ("duplicate introduction", "UPDATE main.haiyaku_provisional_event SET name_entity = 'c1' WHERE seq = 2"),
            (
                "reference before introduction",
                "UPDATE main.haiyaku_provisional_event SET appearance_entity = 'c2', name_entity = NULL,
                    text = NULL, type = 'appeared' WHERE seq = 1",
            ),
            ("unknown reference", "UPDATE main.haiyaku_provisional_event SET to_entity = 'c4' WHERE seq = 5"),
            ("self merge", "UPDATE main.haiyaku_provisional_event SET other = 'c3' WHERE seq = 7"),
            (
                "merge already-merged entity",
                "UPDATE main.haiyaku_provisional_group SET event_count = 6 WHERE number = 3;
                 INSERT INTO main.haiyaku_provisional_event
                     (book, number, seq, document, block, quote, type, same_as_entity, other)
                 SELECT book, number, 8, document, block, quote, type, same_as_entity, other
                 FROM main.haiyaku_provisional_event WHERE seq = 7",
            ),
            ("malformed id", "UPDATE main.haiyaku_provisional_event SET name_entity = 'p:c1' WHERE seq = 1"),
            ("stray field", "UPDATE main.haiyaku_provisional_event SET other = 'c2' WHERE seq = 1"),
            ("missing field", "UPDATE main.haiyaku_provisional_event SET note = NULL WHERE seq = 5"),
            ("unknown type", "UPDATE main.haiyaku_provisional_event SET type = 'arrival' WHERE seq = 1"),
            ("unknown sex", "UPDATE main.haiyaku_provisional_event SET title_sex = 'unknown' WHERE seq = 4"),
            ("unknown kind", "UPDATE main.haiyaku_provisional_event SET overturn_kind = 'unknown' WHERE seq = 6"),
            ("wrong field type", "UPDATE main.haiyaku_provisional_event SET quote = x'ff' WHERE seq = 1"),
            ("empty name", "UPDATE main.haiyaku_provisional_event SET text = '' WHERE seq = 1"),
            ("empty quote", "UPDATE main.haiyaku_provisional_event SET quote = '' WHERE seq = 1"),
        ];
        for (fault, sql) in cases {
            damaged.execute_batch("SAVEPOINT fault")?;
            damaged.execute_batch(sql)?;
            assert!(matches!(read_provisional_in(&damaged, &layout), Err(Error::Invalid(_))), "{fault}");
            damaged.execute_batch("ROLLBACK TO fault; RELEASE fault")?;
        }
        let tx = damaged.unchecked_transaction()?;
        tx.execute("INSERT INTO main.haiyaku_entity VALUES (?1, 'p:c1', 'character')", [&log.book.sha256])?;
        assert!(matches!(read_provisional_in(&tx, &layout), Err(Error::Invalid(_))), "scoped id collision");
        tx.rollback()?;
        let mut multi = layout.clone();
        multi.chapter_starts.push(at(12));
        assert!(matches!(read_provisional_in(&damaged, &multi), Err(Error::Invalid(_))), "multiple chapters");
        let mut short = layout;
        short.end = at(12);
        assert!(matches!(read_provisional_in(&damaged, &short), Err(Error::Invalid(_))), "no visible groups");
        Ok(())
    }

    // The last case follows c1 through two merges and c2 through one.
    fn related_merge_cases() -> [(Provisional, &'static str, &'static str); 3] {
        let mut overturned = stream();
        overturned.events.pop();
        overturned.counts[2] -= 1;
        let mut direct = overturned.clone();
        direct.events.pop();
        direct.counts[2] -= 1;
        let mut survivors = stream();
        survivors.events.extend([
            event(8, 3, 30, "The captain spoke.", introduce("c4", "the captain")),
            event(9, 3, 30, "The keeper was the captain.", merge("c4", "c3")),
            event(10, 3, 30, "The porter spoke.", introduce("c5", "the porter")),
            event(11, 3, 30, "The porter was Bo.", merge("c5", "c2")),
        ]);
        survivors.counts[2] += 4;
        [(direct, "c1", "c2"), (overturned, "c2", "c1"), (survivors, "c5", "c4")]
    }

    #[test]
    fn related_merges_are_rejected_on_read() -> Result<()> {
        let (conn, layout, log) = fixture()?;
        for (valid, entity, other) in related_merge_cases() {
            replace_in(&conn, &layout, Some(&valid))?;
            assert_eq!(read_provisional_in(&conn, &layout)?, Some(valid.clone()));
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE main.haiyaku_provisional_group SET event_count = event_count + 1 WHERE book = ?1 AND number = 3",
                [&log.book.sha256],
            )?;
            tx.execute(
                "INSERT INTO main.haiyaku_provisional_event
                 (book, number, seq, document, block, quote, type, same_as_entity, other)
                 VALUES (?1, 3, ?2, 0, 31, 'They were the same person.', 'same_as', ?3, ?4)",
                params![log.book.sha256, valid.events.last().unwrap().seq + 1, entity, other],
            )?;
            assert!(
                matches!(read_provisional_in(&tx, &layout), Err(Error::Invalid(why)) if why.contains("related")),
                "merged {entity} with {other}"
            );
            tx.rollback()?;
        }
        Ok(())
    }

    #[test]
    fn related_merges_are_rejected_on_write() -> Result<()> {
        let (mut conn, layout, log) = fixture()?;
        for (valid, entity, other) in related_merge_cases() {
            write_with_groups(&mut conn, &layout, &log, &valid)?;
            let mut invalid = valid.clone();
            let seq = invalid.events.last().unwrap().seq + 1;
            invalid.events.push(event(seq, 3, 31, "They were the same person.", merge(entity, other)));
            invalid.counts[2] += 1;
            assert!(
                matches!(write_with_groups(&mut conn, &layout, &log, &invalid), Err(Error::Invalid(why)) if why.contains("related")),
                "merged {entity} with {other}"
            );
            assert_eq!(read_provisional_in(&conn, &layout)?, Some(valid));
        }
        Ok(())
    }

    fn write_with_groups(
        conn: &mut Connection,
        layout: &StoryLayout,
        log: &BookLog,
        groups: &Provisional,
    ) -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_story_in(&tx, layout, log, true, Some(groups))?;
        tx.commit()?;
        Ok(())
    }

    #[test]
    fn overturns_without_an_active_fact_are_rejected_on_write() -> Result<()> {
        let (mut conn, layout, log) = fixture()?;
        let mut valid = stream();
        // The statement follows Ada to the keeper; the symmetric fact can be overturned in reverse.
        valid.events[5] = event(6, 3, 28, "The keeper was Ada.", merge("c3", "c1"));
        let overturn = |from: &str, to: &str, kind| EventBody::Overturned {
            from: from.into(),
            to: to.into(),
            kind,
            note: "never helped at all".into(),
        };
        valid.events[6] = event(7, 3, 30, "That was just a story.", overturn("c2", "c3", RelationKind::Ally));
        write_with_groups(&mut conn, &layout, &log, &valid)?;
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(valid.clone()));

        let mut repeated = valid.clone();
        repeated.events.push(event(8, 3, 31, "That was just a story.", valid.events[6].body.clone()));
        repeated.counts[2] += 1;
        let mut wrong_kind = valid.clone();
        wrong_kind.events[6].body = overturn("c2", "c3", RelationKind::Friend);
        let mut wrong_direction = valid.clone();
        let EventBody::Relation { kind, .. } = &mut wrong_direction.events[4].body else { unreachable!() };
        *kind = RelationKind::Mentor;
        wrong_direction.events[6].body = overturn("c2", "c3", RelationKind::Mentor);

        for (label, invalid) in [("repeated", repeated), ("wrong kind", wrong_kind), ("backwards", wrong_direction)] {
            let result = write_with_groups(&mut conn, &layout, &log, &invalid);
            assert!(
                matches!(result, Err(Error::Invalid(ref why)) if why.contains("active relation")),
                "{label}: {result:?}"
            );
            assert_eq!(read_provisional_in(&conn, &layout)?, Some(valid.clone()));
        }
        Ok(())
    }

    #[test]
    fn replacement_follows_log_equality() -> Result<()> {
        let (mut conn, layout, log) = fixture()?;
        let mut next = layout.clone();
        next.file = "b".repeat(64);
        let mut next_log = log.clone();
        next_log.book.sha256 = story_key(&next.file, &next.id)?;
        let groups = stream();
        let mut invalid_new = groups.clone();
        invalid_new.counts.remove(1);
        assert!(matches!(write_with_groups(&mut conn, &next, &next_log, &invalid_new), Err(Error::Invalid(_))));
        assert!(read_layout(&conn, &next.file)?.is_empty());
        assert!(matches!(read_book(&conn, &next_log.book.sha256), Err(Error::NotFound(_))));
        write_with_groups(&mut conn, &next, &next_log, &groups)?;
        assert_eq!(read_provisional_in(&conn, &next)?, Some(groups.clone()));

        let key = &log.book.sha256;
        let next_key = &next_log.book.sha256;
        let series = Series {
            name: "islands".into(),
            title: "Islands".into(),
            orders: vec![Order { name: "published".into(), books: vec![key.clone(), next_key.clone()] }],
        };
        put_series(&mut conn, &series)?;
        let link = Link {
            earlier: EntityKey { book: key.clone(), id: "ada".into() },
            later: EntityKey { book: next_key.clone(), id: "ada".into() },
            method: LinkMethod::Name,
            chapter: 1,
            at: at(2),
        };
        put_links(&mut conn, "islands", "published", std::slice::from_ref(&link), &[log.clone(), next_log])?;

        write_with_groups(&mut conn, &layout, &log, &groups)?;
        for replace in [false, true] {
            write_story(&mut conn, &layout, &log, replace)?;
            assert_eq!(read_provisional_in(&conn, &layout)?, Some(groups.clone()));
        }
        let mut refresh = groups.clone();
        refresh.events[0].quote = "Ada ran onto the quay.".into();
        write_with_groups(&mut conn, &layout, &log, &refresh)?;
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(refresh.clone()));
        assert_eq!(read_links(&conn, "islands", "published")?, std::slice::from_ref(&link));

        let mut changed = log.clone();
        changed.book.title = "A Different Island".into();
        let mut invalid = refresh.clone();
        invalid.events[0].at = at(33);
        assert!(matches!(write_with_groups(&mut conn, &layout, &changed, &invalid), Err(Error::Invalid(_))));
        assert_eq!(read_book(&conn, key)?, log);
        assert_eq!(read_provisional_in(&conn, &layout)?, Some(refresh));
        assert_eq!(read_links(&conn, "islands", "published")?, [link]);

        write_story(&mut conn, &layout, &changed, true)?;
        assert_eq!(read_provisional_in(&conn, &layout)?, None);
        assert!(read_links(&conn, "islands", "published")?.is_empty());
        assert_eq!(read_provisional_in(&conn, &next)?, Some(groups));
        Ok(())
    }
}

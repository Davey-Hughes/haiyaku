//! Collection storage works without EPUB or extraction support.

mod common;

use common::provisional::{ORPHANS, event_rows, group_counts, island, seed, seed_reveals, tap};
use common::stories::{FILE, OTHER_FILE, at, story};
use common::{VERSION_TWO, db, keeper, keepers, keepers_links, keepers_logs, keepers_return, version_one};
use haiyaku::fold::{ChapterRef, EntityKey, fold_book};
use haiyaku::log::{Document, Entity, EntityKind, Event, EventBody, Name, Position, RelationKind};
use haiyaku::store::{
    Link, LinkMethod, Order, Series, SpineLayout, export_book, export_collection, export_series, finished_chapters,
    import_book, import_collection, import_series, migrate, put_links, put_series, read_book, read_layout, read_links,
    read_series, schema_version, series_holding, story_key, write_book, write_story,
};
use haiyaku::{Error, Result, Scope, Tap, cast_at, cast_at_block, characters_named, fold_series, story_at};
use rusqlite::Connection;

#[test]
fn a_tap_uses_only_prior_groups() -> Result<()> {
    let mut conn = db();
    let (layout, mut log) = island();
    // The completed reply uses the same early evidence to record a name and fact that can spoil the ending.
    log.entities.push(Entity { id: "bo".into(), kind: EntityKind::Character });
    log.events.extend([
        Event {
            seq: 2,
            chapter: 1,
            at: at(2),
            quote: "Ada lit the lamp.".into(),
            body: EventBody::Named { entity: "ada".into(), name: named("Ada Storm", "Ada", "Storm") },
        },
        Event {
            seq: 3,
            chapter: 1,
            at: at(12),
            quote: "Bo greeted Ada.".into(),
            body: EventBody::Introduced { entity: "bo".into(), name: named("Bo Storm", "Bo", "Storm") },
        },
        Event {
            seq: 4,
            chapter: 1,
            at: at(12),
            quote: "Bo greeted Ada.".into(),
            body: EventBody::Relation {
                from: "bo".into(),
                to: "ada".into(),
                kind: RelationKind::Family,
                note: "separated twins".into(),
            },
        },
    ]);
    log.chapters[0].kept = 4;
    write_story(&mut conn, &layout, &log, false)?;
    assert_eq!(cast_at_block(&conn, &tap(25), &Scope::Book)?, Some(fold_book(&log, 0)));
    seed(&conn, &log.book.sha256)?;

    for (b, n) in [(2, 0), (11, 0), (12, 1), (21, 1), (22, 2), (25, 2), (12, 1)] {
        let cast = cast_at_block(&conn, &tap(b), &Scope::Book)?.unwrap();
        assert_eq!(cast.characters.len(), n, "physical block {b}");
        assert!(cast.characters.iter().all(|c| c.key.id.starts_with("p:") && c.last.chapter == 1));
        assert_eq!(story_at(&conn, &tap(b))?.unwrap().finished, 0);
        assert!(characters_named(&cast, "Storm").is_empty());
        assert!(cast.relations.iter().flat_map(|r| &r.facts).all(|f| f.kind == RelationKind::Friend));
    }
    assert!(cast_at_block(&conn, &tap(26), &Scope::Book)?.is_none());
    assert!(story_at(&conn, &tap(26))?.is_none());
    assert!(cast_at_block(&conn, &tap(1), &Scope::Book)?.is_none());
    for invalid in [Tap { version: 2, ..tap(12) }, tap(30)] {
        assert!(matches!(story_at(&conn, &invalid), Err(Error::Invalid(_))));
        assert!(matches!(cast_at_block(&conn, &invalid, &Scope::Book), Err(Error::Invalid(_))));
    }
    for missing in [Tap { file: OTHER_FILE, ..tap(12) }, Tap { document: "missing.xhtml", ..tap(12) }] {
        assert!(matches!(story_at(&conn, &missing), Err(Error::NotFound(_))));
        assert!(matches!(cast_at_block(&conn, &missing, &Scope::Book), Err(Error::NotFound(_))));
    }
    assert_eq!(read_book(&conn, &log.book.sha256)?, log);
    let finished = fold_book(&log, 1);
    assert_eq!(finished.characters[0].name.text, "Ada Storm");
    assert_eq!(finished.relations[0].facts[0].note, "separated twins");

    conn.execute_batch(
        "DELETE FROM main.haiyaku_provisional_event WHERE number = 2;
         UPDATE main.haiyaku_provisional_group SET event_count = 0 WHERE number = 2;",
    )?;
    assert_eq!(cast_at_block(&conn, &tap(22), &Scope::Book)?, cast_at_block(&conn, &tap(12), &Scope::Book)?);
    conn.execute("DELETE FROM main.haiyaku_provisional_group WHERE number = 2", [])?;
    assert!(matches!(cast_at_block(&conn, &tap(2), &Scope::Book), Err(Error::Invalid(_))));
    Ok(())
}

#[test]
fn provisional_cast_keeps_series_cutoff() -> Result<()> {
    let mut conn = db();
    let (mut layout, mut log) = story(OTHER_FILE, "island", &[5], 14);
    layout.spine[0] = SpineLayout { path: "first.xhtml".into(), blocks: 14 };
    log.documents[0].path = "first.xhtml".into();
    for (ordinal, path, blocks) in [(1, "empty.xhtml", 0), (2, "last.xhtml", 12)] {
        layout.spine.push(SpineLayout { path: path.into(), blocks });
        log.documents.push(Document { ordinal, path: path.into(), chapter: None });
    }
    layout.end = Position { document: 2, block: 11 };
    write_story(&mut conn, &layout, &log, false)?;
    let key = &log.book.sha256;
    // The first group crosses the empty document and ends just after block 0 of last.xhtml.
    conn.execute("INSERT INTO main.haiyaku_provisional VALUES (?1, 1, 10)", [key])?;
    conn.execute("INSERT INTO main.haiyaku_provisional_group VALUES (?1, 1, 1)", [key])?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, name_entity, text, given)
         VALUES (?1, 1, 1, 2, 0, 'introduced', 'Bo arrived.', 'c1', 'Bo', 'Bo')",
        [key],
    )?;
    let [first, second] = keepers_logs();
    write_book(&mut conn, &first)?;
    write_book(&mut conn, &second)?;
    let mut series = keepers();
    series.orders[0].books.push(key.clone());
    put_series(&mut conn, &series)?;
    let links = keepers_links();
    let logs = [first, second, log.clone()];
    put_links(&mut conn, &series.name, "published", &links, &logs)?;
    let scope = Scope::Series { series: series.name, order: None };
    let base = Tap { file: OTHER_FILE, document: "last.xhtml", ..tap(0) };
    let before = fold_series(&logs, Some(0), &links);
    assert_eq!(cast_at_block(&conn, &base, &scope)?, Some(before.clone()));
    let after = cast_at_block(&conn, &Tap { block: 1, ..base }, &scope)?.unwrap();
    assert_eq!(&after.characters[..before.characters.len()], before.characters);
    assert_eq!(after.characters.len(), before.characters.len() + 1);
    assert_eq!(after.characters.last().unwrap().name.text, "Bo");
    assert_eq!(after.relations, before.relations);
    assert_eq!(after.books, before.books);
    assert_eq!(cast_at_block(&conn, &Tap { block: 11, ..base }, &scope)?, None);
    assert!(matches!(cast_at_block(&conn, &Tap { document: "empty.xhtml", ..base }, &scope), Err(Error::Invalid(_))));
    for book in [OTHER_FILE, key] {
        for document in ["first.xhtml", "empty.xhtml", "last.xhtml"] {
            assert!(matches!(cast_at(&conn, book, document, &scope), Err(Error::NotFound(_))));
            assert!(matches!(finished_chapters(&conn, book, document), Err(Error::NotFound(_))));
        }
    }
    for table in ["haiyaku_provisional", "haiyaku_provisional_group", "haiyaku_provisional_event"] {
        conn.execute_batch(&format!("CREATE TEMP VIEW {table} AS SELECT * FROM main.{table} WHERE 0"))?;
        assert_eq!(cast_at_block(&conn, &Tap { block: 1, ..base }, &scope)?, Some(after.clone()), "{table}");
    }
    Ok(())
}

fn named(text: &str, given: &str, surname: &str) -> Name {
    Name { text: text.into(), given: Some(given.into()), surname: Some(surname.into()), title: None, title_sex: None }
}

#[test]
fn provisional_names_and_links_obey_the_cut() -> Result<()> {
    let mut conn = db();
    let (mut layout, mut log) = story(OTHER_FILE, "island", &[2], 36);
    layout.spine[0].blocks = 36;
    layout.spine.push(SpineLayout { path: "tail.xhtml".into(), blocks: 2 });
    log.documents.push(Document { ordinal: 1, path: "tail.xhtml".into(), chapter: None });
    layout.end = Position { document: 2, block: 0 };
    log.entities[0].id = "c1".into();
    let EventBody::Introduced { entity, .. } = &mut log.events[0].body else { unreachable!() };
    *entity = "c1".into();
    write_story(&mut conn, &layout, &log, false)?;
    let key = log.book.sha256.clone();
    seed_reveals(&conn, &key)?;

    let earlier = keeper();
    write_book(&mut conn, &earlier)?;
    let series = Series {
        name: "coast".into(),
        title: "Coast".into(),
        orders: vec![
            Order { name: "published".into(), books: vec![earlier.book.sha256.clone(), key.clone()] },
            Order { name: "reversed".into(), books: vec![key.clone(), earlier.book.sha256.clone()] },
            Order { name: "other".into(), books: vec![earlier.book.sha256.clone()] },
        ],
    };
    put_series(&mut conn, &series)?;
    let scoped = |id: &str| EntityKey { book: key.clone(), id: id.into() };
    let link = Link {
        earlier: EntityKey { book: earlier.book.sha256.clone(), id: "ada".into() },
        later: scoped("c1"),
        chapter: 1,
        at: at(2),
        method: LinkMethod::Model { quote: "Ada lit the lamp.".into() },
    };
    let logs = [earlier, log];
    put_links(&mut conn, &series.name, "published", std::slice::from_ref(&link), &logs)?;
    let full = fold_series(&logs, Some(1), &[link]);
    assert!(full.characters.iter().any(|c| c.merged.contains(&scoped("c1"))));
    let scope = |order: &str| Scope::Series { series: series.name.clone(), order: Some(order.into()) };
    let tap = |block| Tap { file: OTHER_FILE, ..tap(block) };
    let chapter = ChapterRef { book: key.clone(), chapter: 1 };
    let opening = cast_at_block(&conn, &tap(12), &Scope::Book)?.unwrap();
    assert_eq!(opening.books, std::slice::from_ref(&key));
    assert_eq!(opening.characters[1].name.text, "the visitor");
    assert_eq!(opening.characters[1].name.rank(), 0);
    assert_eq!(characters_named(&opening, "the visitor")[0].character.key, scoped("p:c3"));
    assert!(characters_named(&opening, "the lamplighter").is_empty());
    assert!(characters_named(&opening, "Ada Marsh").is_empty());

    let middle = cast_at_block(&conn, &tap(22), &Scope::Book)?.unwrap();
    assert_eq!(
        characters_named(&middle, "Marsh").iter().map(|m| m.character.key.id.as_str()).collect::<Vec<_>>(),
        ["p:c1", "p:c2"]
    );
    assert_eq!(middle.relations[0].b, scoped("p:c3"));
    assert!(middle.relations[0].facts[0].overturned.is_none());
    assert_eq!(middle.characters.len(), 3);

    let later = cast_at_block(&conn, &tap(32), &Scope::Book)?.unwrap();
    assert_eq!(later.characters.len(), 2);
    assert_eq!(characters_named(&later, "Ada Marsh")[0].character.key, scoped("p:c1"));
    assert_eq!(later.characters[0].merged, [scoped("p:c3")]);
    assert!(characters_named(&later, "the visitor").is_empty());
    assert_eq!(characters_named(&later, "Bowie")[0].character.key, scoped("p:c2"));
    for character in &later.characters {
        assert_eq!(character.first, chapter);
        assert_eq!(character.last, chapter);
    }
    let relation = &later.relations[0];
    assert_eq!((&relation.a, &relation.b), (&scoped("p:c1"), &scoped("p:c2")));
    let fact = &relation.facts[0];
    assert_eq!(fact.from, Some(scoped("p:c2")));
    assert_eq!(fact.quote, "Bo tutored the visitor.");
    assert_eq!(fact.first, chapter);
    assert_eq!(fact.last, chapter);
    assert_eq!(fact.overturned.as_ref().unwrap().at, chapter);
    assert_eq!(fact.overturned.as_ref().unwrap().quote, "Bo never taught her.");
    assert_eq!(cast_at_block(&conn, &tap(12), &Scope::Book)?, Some(opening));

    let published = cast_at_block(&conn, &tap(32), &scope("published"))?.unwrap();
    let earlier = fold_book(&logs[0], 3);
    assert_eq!(&published.characters[..earlier.characters.len()], earlier.characters);
    assert_eq!(&published.characters[earlier.characters.len()..], later.characters);
    assert_eq!(&published.relations[..earlier.relations.len()], earlier.relations);
    assert_eq!(&published.relations[earlier.relations.len()..], later.relations);
    assert_eq!(published.books, [logs[0].book.sha256.clone(), key.clone()]);
    assert_eq!(characters_named(&published, "the keeper")[0].character.key.book, logs[0].book.sha256);
    assert_eq!(cast_at_block(&conn, &tap(32), &scope("reversed"))?, Some(later));
    // On reaching the next book in this order, the earlier collection story uses its completed log.
    let [previous, current] = [logs[1].clone(), logs[0].clone()];
    let after_story = cast_at(&conn, &current.book.sha256, "front.xhtml", &scope("reversed"))?;
    assert_eq!(after_story, fold_series(&[previous, current], Some(0), &[]));
    assert_eq!(after_story.characters[0].key, scoped("c1"));
    for unavailable in [Scope::Series { series: "missing".into(), order: None }, scope("missing"), scope("other")] {
        assert!(matches!(cast_at_block(&conn, &tap(12), &unavailable), Err(Error::NotFound(_))));
        assert_eq!(cast_at_block(&conn, &tap(1), &unavailable)?, None);
    }
    for book in [OTHER_FILE, &key] {
        assert_eq!(cast_at(&conn, book, "tail.xhtml", &scope("published"))?, fold_series(&logs, Some(0), &[]));
        assert_eq!(finished_chapters(&conn, book, "tail.xhtml")?, 0);
        assert!(matches!(cast_at(&conn, book, "plays.xhtml", &Scope::Book), Err(Error::NotFound(_))));
    }

    conn.execute("UPDATE main.haiyaku_provisional_group SET event_count = 4 WHERE book = ?1 AND number = 3", [&key])?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, same_as_entity, other) VALUES
         (?1, 3, 10, 0, 25, 'same_as', 'Bo was Marsh.', 'c1', 'c2')",
        [&key],
    )?;
    assert!(
        matches!(cast_at_block(&conn, &tap(12), &Scope::Book), Err(Error::Invalid(why)) if why.contains("related"))
    );
    Ok(())
}

#[test]
fn stories_follow_the_selected_order() -> Result<()> {
    let mut conn = db();
    let (island, island_log) = story(FILE, "island", &[1, 3], 5);
    let (port, port_log) = story(FILE, "port", &[6, 8], 9);
    let (third, mut third_log) = story(OTHER_FILE, "island", &[2, 4, 7], 9);
    third_log.book.title = "Crossing".into();
    third_log.chapters[1].kept = 1;
    let crossing_quote = "Ada returns from the quay.";
    third_log.events.push(Event {
        seq: 2,
        chapter: 2,
        at: at(5),
        quote: crossing_quote.into(),
        body: EventBody::Appeared { entity: "ada".into() },
    });
    for (layout, log) in [(&island, &island_log), (&port, &port_log), (&third, &third_log)] {
        write_story(&mut conn, layout, log, false)?;
    }
    let island_key = island_log.book.sha256.clone();
    let port_key = port_log.book.sha256.clone();
    let third_key = third_log.book.sha256.clone();
    let series = Series {
        name: "coast".into(),
        title: "Coast".into(),
        orders: vec![
            Order { name: "published".into(), books: vec![island_key.clone(), port_key.clone(), third_key.clone()] },
            Order { name: "reversed".into(), books: vec![port_key.clone(), island_key.clone(), third_key.clone()] },
        ],
    };
    put_series(&mut conn, &series)?;
    let link = Link {
        earlier: EntityKey { book: port_key.clone(), id: "ada".into() },
        later: EntityKey { book: third_key.clone(), id: "ada".into() },
        method: LinkMethod::Model { quote: crossing_quote.into() },
        chapter: 2,
        at: at(5),
    };
    put_links(&mut conn, &series.name, "published", std::slice::from_ref(&link), &[island_log, port_log, third_log])?;
    let published = Scope::Series { series: series.name.clone(), order: None };
    let tap = Tap { file: FILE, document: "plays.xhtml", block: 8, version: 1 };
    let cast = cast_at_block(&conn, &tap, &published)?.unwrap();
    assert_eq!(cast.characters.len(), 2);
    let reversed =
        cast_at_block(&conn, &tap, &Scope::Series { series: series.name, order: Some("reversed".into()) })?.unwrap();
    assert_eq!(reversed, fold_book(&read_book(&conn, &port_key)?, 1));
    {
        let port_key = port_key.clone();
        assert_eq!(cast.books, vec![island_key, port_key]);
    }
    assert_eq!(reversed.books, vec![port_key]);

    let crossing = Tap { file: OTHER_FILE, block: 6, ..tap };
    let before = cast_at_block(&conn, &crossing, &published)?.unwrap();
    assert_eq!(before.books, series.orders[0].books);
    assert_eq!(before.characters.len(), 3);
    assert!(before.characters.iter().any(|character| character.key == link.later));
    let after = cast_at_block(&conn, &Tap { block: 7, ..crossing }, &published)?.unwrap();
    assert_eq!(after.books, before.books);
    assert_eq!(after.characters.len(), 2);
    let linked = after.characters.iter().find(|character| character.key == link.earlier).unwrap();
    assert_eq!(linked.merged, [link.later]);
    assert_eq!(linked.last.book, third_key);
    Ok(())
}

#[test]
fn a_story_link_must_hold_from_a_block_in_its_evidence_chapter() -> Result<()> {
    let mut conn = db();
    let (island, island_log) = story(FILE, "island", &[1, 3], 5);
    let (port, port_log) = story(FILE, "port", &[6, 8], 9);
    write_story(&mut conn, &island, &island_log, false)?;
    write_story(&mut conn, &port, &port_log, false)?;
    let orders = vec![Order {
        name: "published".into(),
        books: vec![island_log.book.sha256.clone(), port_log.book.sha256.clone()],
    }];
    put_series(&mut conn, &Series { name: "coast".into(), title: "Coast".into(), orders })?;
    let link = Link {
        earlier: EntityKey { book: island_log.book.sha256.clone(), id: "ada".into() },
        later: EntityKey { book: port_log.book.sha256.clone(), id: "ada".into() },
        method: LinkMethod::Model { quote: "Ada lit the lamp.".into() },
        chapter: 1,
        at: at(6),
    };
    let logs = [island_log, port_log];
    put_links(&mut conn, "coast", "published", std::slice::from_ref(&link), &logs)?;
    for block in [3, 5, 8, 10] {
        let wrong = Link { at: at(block), ..link.clone() };
        let result = put_links(&mut conn, "coast", "published", &[wrong], &logs);
        assert!(matches!(result, Err(Error::Invalid(message)) if message.contains("port")), "block {block}");
    }
    assert_eq!(read_links(&conn, "coast", "published")?, [link]);
    Ok(())
}

#[test]
fn no_cast_crosses_a_gap() -> Result<()> {
    let mut db = db();
    let (island, mut log) = story(FILE, "island", &[1, 3], 5);
    log.book.title = "The Island".into();
    let (port, port_log) = story(FILE, "port", &[6], 9);
    write_story(&mut db, &island, &log, false)?;
    let tap = Tap { file: FILE, document: "plays.xhtml", block: 6, version: 1 };
    assert_eq!(story_at(&db, &tap)?, None);
    assert_eq!(cast_at_block(&db, &tap, &Scope::Book)?, None);
    write_story(&mut db, &port, &port_log, false)?;

    let mut cuts = Vec::new();
    for block in 0..10 {
        let tap = Tap { block, ..tap };
        cuts.push(story_at(&db, &tap)?.map(|at| at.finished));
        let cast = cast_at_block(&db, &tap, &Scope::Book)?;
        let expected = match block {
            1..=2 => Some(fold_book(&log, 0)),
            3..=4 => Some(fold_book(&log, 1)),
            6..=8 => Some(fold_book(&port_log, 0)),
            _ => None,
        };
        assert_eq!(cast, expected, "block {block}");
    }
    assert_eq!(cuts, [None, Some(0), Some(0), Some(1), Some(1), None, Some(0), Some(0), Some(0), None]);
    let island_at = Tap { block: 3, ..tap };
    let resolved = story_at(&db, &island_at)?.unwrap();
    assert_eq!(resolved.id, "island");
    assert_eq!(resolved.key, log.book.sha256);
    assert_eq!(resolved.title, log.book.title);
    let cast = cast_at_block(&db, &island_at, &Scope::Book)?.unwrap();
    assert_eq!(cast.characters[0].key, EntityKey { book: resolved.key, id: "ada".into() });

    let series = Series {
        name: "plays".into(),
        title: "Plays".into(),
        orders: vec![Order { name: "published".into(), books: vec![log.book.sha256.clone(), port_log.book.sha256] }],
    };
    put_series(&mut db, &series)?;
    let scope = Scope::Series { series: series.name, order: None };
    let cast = cast_at_block(&db, &tap, &scope)?.unwrap();
    assert_eq!(cast.characters.len(), 1);
    assert_eq!(cast.characters[0].key.book, log.book.sha256);
    assert_eq!(cast_at_block(&db, &Tap { block: 5, ..tap }, &scope)?, None);

    for invalid in [Tap { version: 2, ..tap }, Tap { block: 10, ..tap }] {
        assert!(matches!(story_at(&db, &invalid), Err(Error::Invalid(_))));
        assert!(matches!(cast_at_block(&db, &invalid, &Scope::Book), Err(Error::Invalid(_))));
    }
    for missing in [Tap { file: OTHER_FILE, ..tap }, Tap { document: "missing.xhtml", ..tap }] {
        assert!(matches!(story_at(&db, &missing), Err(Error::NotFound(_))));
        assert!(matches!(cast_at_block(&db, &missing, &Scope::Book), Err(Error::NotFound(_))));
    }
    for book in [FILE, &log.book.sha256] {
        assert!(matches!(finished_chapters(&db, book, tap.document), Err(Error::NotFound(_))));
        assert!(matches!(cast_at(&db, book, tap.document, &Scope::Book), Err(Error::NotFound(_))));
    }
    Ok(())
}

#[test]
fn document_only_lookup_requires_the_same_cut_on_every_block() -> Result<()> {
    let mut db = db();
    let (mut layout, mut log) = story(FILE, "island", &[0, 3], 5);
    for (ordinal, path, blocks) in [(1, "empty.xhtml", 0), (2, "uniform.xhtml", 3), (3, "partial.xhtml", 2)] {
        layout.spine.push(SpineLayout { path: path.into(), blocks });
        log.documents.push(Document { ordinal, path: path.into(), chapter: None });
    }
    layout.end = Position { document: 3, block: 1 };
    write_story(&mut db, &layout, &log, false)?;

    let empty = Tap { file: FILE, document: "empty.xhtml", block: 0, version: 1 };
    assert!(matches!(story_at(&db, &empty), Err(Error::Invalid(_))));
    for book in [FILE, &log.book.sha256] {
        for document in ["plays.xhtml", "empty.xhtml", "partial.xhtml", "missing.xhtml"] {
            assert!(matches!(finished_chapters(&db, book, document), Err(Error::NotFound(_))), "{book}: {document}");
            assert!(
                matches!(cast_at(&db, book, document, &Scope::Book), Err(Error::NotFound(_))),
                "{book}: {document}"
            );
        }
        assert_eq!(finished_chapters(&db, book, "uniform.xhtml")?, 1);
        assert_eq!(cast_at(&db, book, "uniform.xhtml", &Scope::Book)?, fold_book(&log, 1));
    }
    Ok(())
}

#[test]
fn casts_ignore_caller_tables_that_shadow_the_library() -> Result<()> {
    let mut db = db();
    let [first, second] = keepers_logs();
    let links = keepers_links();
    for log in [&first, &second] {
        write_book(&mut db, log)?;
    }
    let (mut layout, mut log) = story(OTHER_FILE, "island", &[1, 3], 5);
    layout.spine.push(SpineLayout { path: "ending.xhtml".into(), blocks: 2 });
    log.documents.push(Document { ordinal: 1, path: "ending.xhtml".into(), chapter: None });
    layout.end = Position { document: 2, block: 0 };
    write_story(&mut db, &layout, &log, false)?;
    let mut series = keepers();
    series.orders[0].books.push(log.book.sha256.clone());
    let logs = [first, second, log];
    put_series(&mut db, &series)?;
    put_links(&mut db, &series.name, "published", &links, &logs)?;

    let tap = Tap { file: OTHER_FILE, document: "ending.xhtml", block: 0, version: 1 };
    let scope = Scope::Series { series: series.name, order: None };
    let expected = fold_series(&logs, Some(1), &links);
    let standalone = fold_series(&logs[..2], Some(1), &links);
    for table in [
        "haiyaku_event",
        "haiyaku_name",
        "haiyaku_series",
        "haiyaku_order",
        "haiyaku_order_book",
        "haiyaku_link",
        "haiyaku_document",
    ] {
        db.execute_batch(&format!("CREATE TEMP VIEW {table} AS SELECT * FROM main.{table} WHERE 0"))?;
        let precise = cast_at_block(&db, &tap, &scope);
        let legacy = cast_at(&db, tap.file, tap.document, &scope);
        assert!(
            matches!(&precise, Ok(Some(cast)) if cast == &expected) && matches!(&legacy, Ok(cast) if cast == &expected),
            "shadowed {table}: cast_at_block={precise:?}, cast_at={legacy:?}"
        );
        assert_eq!(cast_at(&db, &logs[1].book.sha256, "c2.xhtml", &scope)?, standalone, "shadowed {table}");
        db.execute_batch(&format!("DROP VIEW temp.{table}"))?;
    }
    Ok(())
}

#[test]
fn replacing_logs_and_series_uses_main_when_the_caller_has_shadow_tables() -> Result<()> {
    let mut db = db();
    let mut logs = keepers_logs();
    let mut series = keepers();
    let links = keepers_links();
    let (layout, mut story_log) = story(OTHER_FILE, "island", &[1, 3], 5);
    for log in &logs {
        write_book(&mut db, log)?;
    }
    write_story(&mut db, &layout, &story_log, false)?;
    put_series(&mut db, &series)?;
    put_links(&mut db, &series.name, "published", &links, &logs)?;
    let tables = [
        "haiyaku_book",
        "haiyaku_chapter",
        "haiyaku_document",
        "haiyaku_entity",
        "haiyaku_event",
        "haiyaku_name",
        "haiyaku_appearance",
        "haiyaku_relation",
        "haiyaku_same_as",
        "haiyaku_overturn",
        "haiyaku_series",
        "haiyaku_order",
        "haiyaku_order_book",
        "haiyaku_link",
    ];
    for table in tables {
        db.execute_batch(&format!("CREATE TEMP TABLE {table} AS SELECT * FROM main.{table} WHERE 0"))?;
    }

    story_log.book.title = "Island at dawn".into();
    write_story(&mut db, &layout, &story_log, true)?;
    assert_eq!(read_book(&db, &story_log.book.sha256)?, story_log);
    assert_eq!(read_links(&db, &series.name, "published")?, links);

    logs[0].book.title = "The Keeper at dawn".into();
    write_book(&mut db, &logs[0])?;
    assert_eq!(read_book(&db, &logs[0].book.sha256)?, logs[0]);
    assert!(read_links(&db, &series.name, "published")?.is_empty());
    put_links(&mut db, &series.name, "published", &links, &logs)?;
    assert_eq!(read_links(&db, &series.name, "published")?, links);

    series.title = "The Keepers at dawn".into();
    assert_eq!(put_series(&mut db, &series)?, 2);
    assert_eq!(read_series(&db, &series.name)?, series);
    assert!(read_links(&db, &series.name, "published")?.is_empty());
    assert_eq!(series_holding(&db, &logs[0].book.sha256)?[0].orders, ["published"]);
    for table in tables {
        let rows: u32 = db.query_row(&format!("SELECT count(*) FROM temp.{table}"), [], |row| row.get(0))?;
        assert_eq!(rows, 0, "{table}");
    }
    Ok(())
}

#[test]
fn story_layout_is_exclusive() -> Result<()> {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let path = dir.path().join("library.db");
    let mut db = Connection::open(&path)?;
    let mut second = Connection::open(&path)?;
    for conn in [&db, &second] {
        conn.pragma_update(None, "foreign_keys", true)?;
    }
    migrate(&db)?;
    let file = FILE.to_owned();
    let (island, log) = story(&file, "island", &[1, 3], 5);
    let (overlap, overlapping_log) = story(&file, "overlap", &[4], 7);
    assert_eq!(log.book.sha256, "6da648d8b8053ae19e0a69166aa87d7b4984db98d2dda9f7e5b14b1cc3000581");

    // Two prepared writes see no conflict yet. The second commit must see the first.
    assert!(read_layout(&db, &file)?.is_empty());
    assert!(read_layout(&second, &file)?.is_empty());
    write_story(&mut db, &island, &log, false)?;
    assert!(matches!(write_story(&mut second, &overlap, &overlapping_log, true), Err(Error::Invalid(_))));
    assert!(matches!(read_book(&db, &overlapping_log.book.sha256), Err(Error::NotFound(_))));
    assert_eq!(read_layout(&second, &file)?, std::slice::from_ref(&island));

    let (port, port_log) = story(&file, "port", &[6], 9);
    write_story(&mut second, &port, &port_log, false)?;
    assert_eq!(read_layout(&db, &file)?.len(), 2);
    assert_eq!(schema_version(&db)?, Some(4));
    let (other_island, other_log) = story(OTHER_FILE, "island", &[1], 5);
    write_story(&mut second, &other_island, &other_log, false)?;
    assert_ne!(other_log.book.sha256, log.book.sha256);
    let (adjacent, adjacent_log) = story(OTHER_FILE, "adjacent", &[5], 9);
    write_story(&mut db, &adjacent, &adjacent_log, false)?;
    assert_eq!(read_layout(&db, OTHER_FILE)?, [other_island, adjacent]);

    write_story(&mut db, &island, &log, false)?;
    let mut renamed = log.clone();
    renamed.book.title = "Island at dawn".into();
    renamed.chapters[1].title = "Daybreak".into();
    let mut moved = island.clone();
    moved.chapter_starts[1] = at(4);
    assert!(matches!(write_story(&mut db, &moved, &renamed, true), Err(Error::Invalid(_))));
    assert!(matches!(write_story(&mut db, &island, &renamed, false), Err(Error::Invalid(_))));
    assert_eq!(read_book(&db, &log.book.sha256)?, log);
    write_story(&mut db, &island, &renamed, true)?;
    assert_eq!(read_book(&db, &renamed.book.sha256)?, renamed);
    assert_eq!(read_book(&db, &port_log.book.sha256)?, port_log);
    assert_eq!(read_layout(&db, &file)?, [island.clone(), port]);

    let mut out_of_range = renamed.clone();
    out_of_range.events[0].at = at(3);
    assert!(matches!(write_story(&mut db, &island, &out_of_range, true), Err(Error::Invalid(_))));
    out_of_range.events[0].chapter = 2;
    out_of_range.events[0].at = at(5);
    assert!(matches!(write_story(&mut db, &island, &out_of_range, true), Err(Error::Invalid(_))));
    let whole = keeper();
    assert!(matches!(write_book(&mut second, &whole), Err(Error::Invalid(_))));
    assert_eq!(read_book(&db, &renamed.book.sha256)?, renamed);
    Ok(())
}

#[test]
fn story_sources_and_log_keys_are_exclusive_in_both_directions() -> Result<()> {
    let mut existing_whole = db();
    let whole = keeper();
    let (island, log) = story(FILE, "island", &[1, 3], 5);
    write_book(&mut existing_whole, &whole)?;
    assert!(matches!(write_story(&mut existing_whole, &island, &log, true), Err(Error::Invalid(_))));
    assert!(read_layout(&existing_whole, FILE)?.is_empty());
    assert_eq!(read_book(&existing_whole, FILE)?, whole);

    let mut impersonator = whole.clone();
    impersonator.book.sha256.clone_from(&log.book.sha256);
    let mut key_taken = db();
    write_book(&mut key_taken, &impersonator)?;
    assert!(matches!(write_story(&mut key_taken, &island, &log, true), Err(Error::Invalid(_))));
    assert_eq!(read_book(&key_taken, &log.book.sha256)?, impersonator);

    let mut collection = db();
    write_story(&mut collection, &island, &log, false)?;
    assert!(matches!(write_book(&mut collection, &impersonator), Err(Error::Invalid(_))));
    // A physical hash cannot occupy another story's log key.
    let (colliding_file, colliding_log) = story(&log.book.sha256, "port", &[6], 9);
    assert!(matches!(write_story(&mut collection, &colliding_file, &colliding_log, true), Err(Error::Invalid(_))));
    // Nor can a derived key occupy another collection's physical hash.
    let mut physical_taken = db();
    write_story(&mut physical_taken, &colliding_file, &colliding_log, false)?;
    assert!(matches!(write_story(&mut physical_taken, &island, &log, true), Err(Error::Invalid(_))));
    assert_eq!(read_book(&collection, &log.book.sha256)?, log);
    assert!(story_key(FILE, "").is_err());
    assert!(story_key(&FILE.to_uppercase(), "island").is_err());
    Ok(())
}

#[test]
fn layout_uses_physical_spine_and_half_open_block_coordinates() -> Result<()> {
    let mut db = db();
    let (mut island, mut log) = story(FILE, "island", &[1, 3], 5);
    island.spine.push(SpineLayout { path: "empty.xhtml".into(), blocks: 0 });
    island.spine.push(SpineLayout { path: "ending.xhtml".into(), blocks: 2 });
    for (ordinal, path) in [(1, "empty.xhtml"), (2, "ending.xhtml")] {
        log.documents.push(haiyaku::log::Document { ordinal, path: path.into(), chapter: None });
    }
    island.end = Position { document: 3, block: 0 };
    log.events[0].chapter = 2;
    log.events[0].at = Position { document: 2, block: 1 };
    log.documents.reverse();
    let mut bad = log.clone();
    bad.events[0].at.block = 2;
    assert!(matches!(write_story(&mut db, &island, &bad, false), Err(Error::Invalid(_))));
    bad = log.clone();
    bad.chapters[1].number = 3;
    assert!(matches!(write_story(&mut db, &island, &bad, false), Err(Error::Invalid(_))));
    bad = log.clone();
    bad.documents[0].ordinal = 3;
    assert!(matches!(write_story(&mut db, &island, &bad, false), Err(Error::Invalid(_))));
    bad = log.clone();
    bad.documents[0].chapter = Some(2);
    assert!(matches!(write_story(&mut db, &island, &bad, false), Err(Error::Invalid(_))));
    bad = log.clone();
    bad.book.sha256 = OTHER_FILE.into();
    assert!(matches!(write_story(&mut db, &island, &bad, false), Err(Error::Invalid(_))));
    let mut bad_layout = island.clone();
    bad_layout.chapter_starts[1] = Position { document: 1, block: 0 };
    assert!(matches!(write_story(&mut db, &bad_layout, &log, false), Err(Error::Invalid(_))));
    bad_layout = island.clone();
    bad_layout.chapter_starts[1] = at(1);
    assert!(matches!(write_story(&mut db, &bad_layout, &log, false), Err(Error::Invalid(_))));
    bad_layout = island.clone();
    bad_layout.end.block = 1;
    assert!(matches!(write_story(&mut db, &bad_layout, &log, false), Err(Error::Invalid(_))));
    bad_layout = island.clone();
    bad_layout.block_version = 2;
    assert!(matches!(write_story(&mut db, &bad_layout, &log, false), Err(Error::Invalid(_))));
    // An event's child row fails after the spine and log writes have started.
    let mut dangling = log.clone();
    dangling.entities.clear();
    assert!(matches!(write_story(&mut db, &island, &dangling, false), Err(Error::Sqlite(_))));
    assert!(read_layout(&db, FILE)?.is_empty());
    assert!(matches!(read_book(&db, &log.book.sha256), Err(Error::NotFound(_))));
    write_story(&mut db, &island, &log, false)?;
    assert_eq!(read_layout(&db, FILE)?, [island]);
    assert_eq!(read_book(&db, &log.book.sha256)?.events[0].at, Position { document: 2, block: 1 });
    let (port, port_log) = story(FILE, "port", &[0], 1);
    assert!(matches!(write_story(&mut db, &port, &port_log, false), Err(Error::Invalid(_))));
    Ok(())
}

#[test]
fn unchanged_story_writes_keep_links_and_replacement_only_drops_its_own() -> Result<()> {
    let mut db = db();
    let (island, mut island_log) = story(FILE, "island", &[1, 3], 5);
    let (port, port_log) = story(FILE, "port", &[6], 9);
    let later = keepers_return();
    write_story(&mut db, &island, &island_log, false)?;
    write_story(&mut db, &port, &port_log, false)?;
    write_book(&mut db, &later)?;
    for (name, earlier) in [("island", &island_log), ("port", &port_log)] {
        let logs = [earlier.clone(), later.clone()];
        let order = Order { name: "published".into(), books: logs.iter().map(|l| l.book.sha256.clone()).collect() };
        put_series(&mut db, &Series { name: name.into(), title: name.into(), orders: vec![order] })?;
        let link = Link {
            later: EntityKey { book: later.book.sha256.clone(), id: "ada".into() },
            earlier: EntityKey { book: earlier.book.sha256.clone(), id: "ada".into() },
            method: LinkMethod::Name,
            chapter: 1,
            at: later.events[0].at.clone(),
        };
        put_links(&mut db, name, "published", &[link], &logs)?;
    }
    for replace in [false, true] {
        write_story(&mut db, &island, &island_log, replace)?;
        assert_eq!(read_links(&db, "island", "published")?.len(), 1);
    }
    island_log.book.title.push('!');
    write_story(&mut db, &island, &island_log, true)?;
    assert!(read_links(&db, "island", "published")?.is_empty());
    assert_eq!(read_links(&db, "port", "published")?.len(), 1);
    Ok(())
}

#[test]
fn standalone_sidecars_do_not_publish_or_overwrite_story_logs() -> Result<()> {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let standalone_path = dir.path().join("standalone.db");
    let story_path = dir.path().join("story.db");
    let mut standalone = db();
    let whole = keeper();
    let earlier = keepers_return();
    write_book(&mut standalone, &earlier)?;
    write_book(&mut standalone, &whole)?;
    let series = Series {
        name: "whole".into(),
        title: "Whole".into(),
        orders: vec![Order { name: "order".into(), books: vec![earlier.book.sha256.clone(), FILE.into()] }],
    };
    put_series(&mut standalone, &series)?;
    export_series(&standalone, "whole", &standalone_path)?;
    let mut target = db();
    let (island, log) = story(FILE, "island", &[1, 3], 5);
    write_story(&mut target, &island, &log, false)?;
    assert!(matches!(import_series(&mut target, &standalone_path), Err(Error::Invalid(_))));
    assert!(matches!(read_book(&target, &earlier.book.sha256), Err(Error::NotFound(_))));
    export_book(&standalone, FILE, &standalone_path)?;
    assert!(matches!(import_book(&mut target, &standalone_path, FILE), Err(Error::Invalid(_))));
    // Even a valid standalone log using a story key must be refused at the destination.
    let mut key_collision = whole;
    key_collision.book.sha256.clone_from(&log.book.sha256);
    write_book(&mut standalone, &key_collision)?;
    export_book(&standalone, &key_collision.book.sha256, &standalone_path)?;
    assert!(matches!(import_book(&mut target, &standalone_path, &log.book.sha256), Err(Error::Invalid(_))));
    let unchanged = std::fs::read(&standalone_path)?;
    assert!(matches!(export_book(&target, &log.book.sha256, &standalone_path), Err(Error::Invalid(_))));
    assert_eq!(std::fs::read(&standalone_path)?, unchanged);

    let mut source = Connection::open(&story_path)?;
    source.pragma_update(None, "foreign_keys", true)?;
    migrate(&source)?;
    write_story(&mut source, &island, &log, false)?;
    put_series(
        &mut source,
        &Series {
            name: "story".into(),
            title: "Story".into(),
            orders: vec![Order { name: "order".into(), books: vec![log.book.sha256.clone()] }],
        },
    )?;
    drop(source);
    assert!(matches!(import_book(&mut db(), &story_path, &log.book.sha256), Err(Error::Invalid(_))));
    assert_eq!(read_book(&target, &log.book.sha256)?, log);
    Ok(())
}

#[test]
fn imports_a_version_two_standalone_sidecar_read_only() -> Result<()> {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let path = dir.path().join("v2.db");
    let source = Connection::open(&path)?;
    let whole = keeper();
    version_one(&source, &whole);
    source.execute_batch(VERSION_TWO)?;
    source.execute("UPDATE main.haiyaku_schema SET version = 2", [])?;
    drop(source);
    let before = std::fs::read(&path)?;

    let mut target = db();
    import_book(&mut target, &path, FILE)?;
    assert_eq!(read_book(&target, FILE)?, whole);
    assert!(read_layout(&target, FILE)?.is_empty());
    assert!(group_counts(&target, FILE)?.is_empty());
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn standalone_export_rejects_provisional_rows_for_its_book() -> Result<()> {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let path = dir.path().join("standalone.db");
    let legacy = Connection::open_in_memory()?;
    let log = keeper();
    version_one(&legacy, &log);
    legacy.execute_batch(VERSION_TWO)?;
    legacy.execute("UPDATE main.haiyaku_schema SET version = 2", [])?;
    export_book(&legacy, FILE, &path)?;
    let mut target = db();
    import_book(&mut target, &path, FILE)?;
    assert_eq!(read_book(&target, FILE)?, log);
    assert_eq!(schema_version(&legacy)?, Some(2));

    for edit in ORPHANS {
        let mut source = db();
        write_book(&mut source, &log)?;
        source.pragma_update(None, "foreign_keys", false)?;
        assert_eq!(source.execute(edit, [OTHER_FILE])?, 1);
        export_book(&source, FILE, &path)?;
        let before = std::fs::read(&path)?;

        assert_eq!(source.execute(edit, [FILE])?, 1);
        let result = export_book(&source, FILE, &path);
        assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains(FILE)), "{edit}: {result:?}");
        assert_eq!(std::fs::read(&path)?, before);
    }
    Ok(())
}

#[test]
fn v3_import_preserves_groups_only_for_identical_logs() -> Result<()> {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let (layout, log) = island();
    let key = &log.book.sha256;
    let mut revised = log.clone();
    revised.book.title = "Island at dawn".into();
    let series = Series {
        name: "coast".into(),
        title: "Coast".into(),
        orders: vec![Order { name: "published".into(), books: vec![key.clone()] }],
    };

    for as_series in [false, true] {
        let mut source = db();
        let mut target = db();
        write_story(&mut target, &layout, &log, false)?;
        seed(&target, key)?;
        let original_events = event_rows(&target, key)?;
        for (incoming, expected_counts) in [(&log, &[1, 2][..]), (&revised, &[][..])] {
            write_story(&mut source, &layout, incoming, true)?;
            let path = dir.path().join("v3.db");
            if as_series {
                put_series(&mut source, &series)?;
                export_series(&source, &series.name, &path)?;
            } else {
                export_collection(&source, FILE, &path)?;
            }
            let file = Connection::open(&path)?;
            file.execute_batch(
                "DROP TABLE main.haiyaku_provisional_event;
                 DROP TABLE main.haiyaku_provisional_group;
                 DROP TABLE main.haiyaku_provisional;
                 UPDATE main.haiyaku_schema SET version = 3;",
            )?;
            drop(file);
            let bytes = std::fs::read(&path)?;
            {
                let reader = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                assert_eq!(cast_at_block(&reader, &tap(22), &Scope::Book)?, Some(fold_book(incoming, 0)));
            }

            if as_series {
                assert_eq!(import_series(&mut target, &path)?, series);
            } else {
                import_collection(&mut target, &path, FILE)?;
            }
            assert_eq!(std::fs::read(&path)?, bytes);
            assert_eq!(read_book(&target, key)?, *incoming);
            assert_eq!(group_counts(&target, key)?, expected_counts);
            let expected_events = if expected_counts.is_empty() { &[][..] } else { &original_events };
            assert_eq!(event_rows(&target, key)?, expected_events);
        }
    }
    Ok(())
}

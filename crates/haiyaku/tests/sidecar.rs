//! Sidecar files: a book, or a series with its books, exported to a file of its own and imported into
//! another database; and the hash of a file.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::provisional::{ORPHANS, event_rows, group_counts, island, seed, seed_at};
use common::stories::{FILE, OTHER_FILE, at, story};
use common::{
    VERSION_TWO, db, keeper, keeper_with_appearance, keepers, keepers_links, keepers_logs, keepers_return, version_one,
};
use haiyaku::fold::EntityKey;
use haiyaku::log::BookLog;
use haiyaku::store::{
    Link, LinkMethod, Order, SCHEMA_VERSION, Series, StoryLayout, export_book, export_collection, export_series,
    import_book, import_collection, import_series, put_links, put_series, read_book, read_layout, read_links,
    read_series, schema_version, sha256_file, write_book, write_story,
};
use haiyaku::{Error, Result};
use rusqlite::Connection;
use tempfile::TempDir;

/// A directory for one test's files. Under target/, so they are never in the system's temporary directory.
fn dir() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// The names of the files in `dir`, in name order.
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn count(conn: &Connection, table: &str) -> u32 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}

/// The hash of `keeper()`.
fn hash() -> String {
    keeper().book.sha256
}

/// `keeper()` exported to `keeper.haiyaku.db` in `dir`.
fn exported(dir: &Path) -> PathBuf {
    let mut source = db();
    write_book(&mut source, &keeper()).unwrap();
    let path = dir.join("keeper.haiyaku.db");
    export_book(&source, &hash(), &path).unwrap();
    path
}

/// A refused import stored nothing in `target`.
fn assert_no_book(target: &Connection) {
    for table in ["haiyaku_book", "haiyaku_chapter", "haiyaku_document", "haiyaku_entity", "haiyaku_event"] {
        assert_eq!(count(target, table), 0, "{table}");
    }
}

/// Both books, [`keepers`] and the links of its order.
fn library() -> Connection {
    let mut library = db();
    write_book(&mut library, &keeper()).unwrap();
    write_book(&mut library, &keepers_return()).unwrap();
    put_series(&mut library, &keepers()).unwrap();
    put_links(&mut library, "keepers", "published", &keepers_links(), &keepers_logs()).unwrap();
    library
}

/// [`keepers`] exported from [`library`] to `keepers.series.haiyaku.db` in `dir`, where the binary would write it.
fn exported_series(dir: &Path) -> PathBuf {
    let path = dir.join("keepers.series.haiyaku.db");
    export_series(&library(), "keepers", &path).unwrap();
    path
}

/// `log` as another extraction of its book left it: the same events, from another run.
fn extracted_again(mut log: BookLog) -> BookLog {
    log.book.extracted_at = "2026-03-01T00:00:00Z".into();
    log
}

/// A database that holds the first book, the second as another extraction left it, and [`keepers`] without
/// links.
fn library_with_another_return() -> Connection {
    let mut library = db();
    write_book(&mut library, &keeper()).unwrap();
    write_book(&mut library, &extracted_again(keepers_return())).unwrap();
    put_series(&mut library, &keepers()).unwrap();
    library
}

#[test]
fn export_then_import() {
    let dir = dir();
    let sidecar = exported(dir.path());

    let mut target = db();
    import_book(&mut target, &sidecar, &hash()).unwrap();
    assert_eq!(read_book(&target, &hash()).unwrap(), keeper());
}

#[test]
fn collection_sidecars_are_atomic() -> Result<()> {
    let dir = dir();
    let partial = dir.path().join("partial.db");
    let complete = dir.path().join("complete.db");
    let (first, original) = story(FILE, "first", &[1, 2], 4);
    let (second, second_log) = story(FILE, "second", &[5, 7], 9);
    let first_key = original.book.sha256.clone();
    let changed = extracted_again(original.clone());
    let mut source = db();
    write_story(&mut source, &first, &original, false)?;
    export_collection(&source, FILE, &partial)?;
    write_story(&mut source, &first, &changed, true)?;
    write_story(&mut source, &second, &second_log, false)?;
    export_collection(&source, FILE, &complete)?;

    let mut db = db();
    assert!(matches!(import_collection(&mut db, &complete, OTHER_FILE), Err(Error::HashMismatch { .. })));
    assert_no_book(&db);
    import_collection(&mut db, &partial, FILE)?;
    assert_eq!(read_layout(&db, FILE)?, std::slice::from_ref(&first));
    assert_eq!(read_book(&db, &first_key)?, original);
    assert!(import_book(&mut db, &partial, &first_key).is_err());
    assert!(export_book(&source, &first_key, &dir.path().join("detached.db")).is_err());

    // Both ranges are valid in isolation, but this stored story blocks the second import.
    let (unrelated, unrelated_log) = story(FILE, "unrelated", &[6], 8);
    write_story(&mut db, &unrelated, &unrelated_log, false)?;
    assert!(
        matches!(import_collection(&mut db, &complete, FILE), Err(Error::Invalid(why)) if why.contains("overlaps"))
    );
    assert_eq!(read_book(&db, &first_key)?, original);
    assert_eq!(read_book(&db, &unrelated_log.book.sha256)?, unrelated_log);

    // Start with the later story, then import just the first; partial imports keep other stories.
    let mut target = common::db();
    write_story(&mut target, &second, &second_log, false)?;
    target.execute_batch("CREATE TEMP TABLE haiyaku_story (unrelated TEXT)")?;
    import_collection(&mut target, &partial, FILE)?;
    for _ in 0..2 {
        import_collection(&mut target, &complete, FILE)?;
        assert_eq!(read_layout(&target, FILE)?, [first.clone(), second.clone()]);
        assert_eq!(read_book(&target, &first_key)?, changed);
        assert_eq!(read_book(&target, &second_log.book.sha256)?, second_log);
    }

    let file = Connection::open(&complete)?;
    file.execute("UPDATE haiyaku_story SET id = 'forged' WHERE id = 'second'", [])?;
    assert!(matches!(import_collection(&mut db, &complete, FILE), Err(Error::Invalid(why)) if why.contains("key")));
    assert_eq!(read_book(&db, &first_key)?, original);
    Ok(())
}

fn two_grouped_stories() -> [(StoryLayout, BookLog); 2] {
    let (mut first, first_log) = island();
    let (mut second, second_log) = story(FILE, "port", &[32], 56);
    second.spine[0].blocks = 60;
    first.spine.clone_from(&second.spine);
    [(first, first_log), (second, second_log)]
}

fn empty_second_group(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM main.haiyaku_provisional_event WHERE book = ?1 AND number = 2", [key])?;
    conn.execute("UPDATE main.haiyaku_provisional_group SET event_count = 0 WHERE book = ?1 AND number = 2", [key])?;
    Ok(())
}

#[test]
fn groups_travel_only_with_members() -> Result<()> {
    let dir = dir();
    let collection_path = dir.path().join("collection.db");
    let series_path = dir.path().join("series.db");
    let [first, second] = two_grouped_stories();
    let included = first.1.book.sha256.clone();
    let excluded = second.1.book.sha256.clone();
    let later = keepers_return();
    let series = Series {
        name: "coast".into(),
        title: "Coast".into(),
        orders: vec![Order { name: "published".into(), books: vec![included.clone(), later.book.sha256.clone()] }],
    };
    let order = &series.orders[0].name;
    let links = [Link {
        earlier: EntityKey { book: included.clone(), id: "ada".into() },
        later: EntityKey { book: later.book.sha256.clone(), id: "ada".into() },
        method: LinkMethod::Name,
        chapter: 1,
        at: later.events[0].at.clone(),
    }];
    let mut source = db();
    for (layout, log) in [&first, &second] {
        write_story(&mut source, layout, log, false)?;
        seed_at(&source, &log.book.sha256, 0, layout.chapter_starts[0].block)?;
    }
    empty_second_group(&source, &excluded)?;
    write_book(&mut source, &later)?;
    put_series(&mut source, &series)?;
    put_links(&mut source, &series.name, order, &links, &[first.1.clone(), later.clone()])?;
    export_collection(&source, FILE, &collection_path)?;
    export_series(&source, &series.name, &series_path)?;

    let series_file = Connection::open(&series_path)?;
    assert_eq!(group_counts(&series_file, &included)?, [1, 2]);
    assert!(group_counts(&series_file, &excluded)?.is_empty());
    assert_eq!(count(&series_file, "haiyaku_provisional"), 1);
    assert_eq!(count(&series_file, "haiyaku_provisional_event"), 3);
    assert_eq!(event_rows(&series_file, &included)?, event_rows(&source, &included)?);

    let mut target = db();
    for _ in 0..2 {
        import_collection(&mut target, &collection_path, FILE)?;
        for (key, counts) in [(&included, [1, 2]), (&excluded, [1, 0])] {
            assert_eq!(group_counts(&target, key)?, counts);
            assert_eq!(event_rows(&target, key)?, event_rows(&source, key)?);
            assert_eq!(read_book(&target, key)?, read_book(&source, key)?);
        }
        // An incoming stream replaces a stale stream even when the ordinary log is unchanged.
        target
            .execute("UPDATE main.haiyaku_provisional_event SET quote = 'Old quote.' WHERE book = ?1", [&included])?;
        assert_eq!(import_series(&mut target, &series_path)?, series);
        assert_eq!(event_rows(&target, &included)?, event_rows(&source, &included)?);
        assert_eq!(event_rows(&target, &excluded)?, event_rows(&source, &excluded)?);
        assert_eq!(read_book(&target, &later.book.sha256)?, later);
        assert_eq!(read_links(&target, &series.name, order)?, links);
    }
    Ok(())
}

#[test]
fn bad_second_member_rolls_back() -> Result<()> {
    let dir = dir();
    let collection_path = dir.path().join("collection.db");
    let series_path = dir.path().join("series.db");
    let damaged_path = dir.path().join("damaged.db");
    let [(first, before), (second, second_log)] = two_grouped_stories();
    let first_key = before.book.sha256.clone();
    let second_key = &second_log.book.sha256;
    let series = "coast".to_owned();
    let order = "published".to_owned();
    let reading_order = Series {
        name: series.clone(),
        title: "Coast".into(),
        orders: vec![Order { name: order.clone(), books: vec![first_key.clone(), second_key.clone()] }],
    };
    let old_links = [Link {
        earlier: EntityKey { book: first_key.clone(), id: "ada".into() },
        later: EntityKey { book: second_key.clone(), id: "ada".into() },
        method: LinkMethod::Name,
        chapter: 1,
        at: second_log.events[0].at.clone(),
    }];
    let mut db = db();
    write_story(&mut db, &first, &before, false)?;
    write_story(&mut db, &second, &second_log, false)?;
    seed(&db, &first_key)?;
    seed_at(&db, second_key, 0, 32)?;
    empty_second_group(&db, second_key)?;
    let old_events = event_rows(&db, &first_key)?;
    put_series(&mut db, &reading_order)?;
    put_links(&mut db, &series, &order, &old_links, &[before.clone(), second_log.clone()])?;

    let mut source = common::db();
    let mut revised = before.clone();
    revised.book.title = "Revised".into();
    write_story(&mut source, &first, &revised, false)?;
    write_story(&mut source, &second, &second_log, false)?;
    put_series(&mut source, &reading_order)?;
    export_collection(&source, FILE, &collection_path)?;
    export_series(&source, &series, &series_path)?;
    // Seed the inputs independently of the transport being tested.
    for path in [&collection_path, &series_path] {
        let file = Connection::open(path)?;
        seed(&file, &first_key)?;
        seed_at(&file, second_key, 0, 32)?;
        empty_second_group(&file, second_key)?;
    }
    for (path, import_series_sidecar) in [(&collection_path, false), (&series_path, true)] {
        for (edit, key) in [
            "DELETE FROM main.haiyaku_provisional_event WHERE book = ?1 AND seq = 1",
            "DELETE FROM main.haiyaku_provisional_group WHERE book = ?1 AND number = 2",
            "DELETE FROM main.haiyaku_provisional WHERE book = ?1",
        ]
        .into_iter()
        .map(|edit| (edit, second_key.as_str()))
        .chain(ORPHANS.map(|edit| (edit, "missing")))
        {
            fs::copy(path, &damaged_path)?;
            let file = Connection::open(&damaged_path)?;
            file.pragma_update(None, "foreign_keys", false)?;
            assert_eq!(file.execute(edit, [key])?, 1);
            if key == second_key {
                let unchanged = fs::read(path)?;
                let result = if import_series_sidecar {
                    export_series(&file, &series, path)
                } else {
                    export_collection(&file, FILE, path)
                };
                assert!(result.is_err(), "{edit}: corrupt export succeeded");
                assert_eq!(fs::read(path)?, unchanged);
            }
            drop(file);
            if import_series_sidecar {
                assert!(import_series(&mut db, &damaged_path).is_err(), "{edit}");
            } else {
                assert!(import_collection(&mut db, &damaged_path, FILE).is_err());
            }
            assert_eq!(read_book(&db, &first_key)?, before);
            assert_eq!(read_links(&db, &series, &order)?, old_links);
            assert_eq!(read_book(&db, second_key)?, second_log);
            assert_eq!(group_counts(&db, second_key)?, [1, 0]);
            assert_eq!(event_rows(&db, &first_key)?, old_events);
        }
    }
    Ok(())
}

#[test]
fn collection_import_rejects_an_overturn_before_its_supporting_merge() -> Result<()> {
    let dir = dir();
    let path = dir.path().join("island.db");
    let (layout, log) = island();
    let key = &log.book.sha256;
    let mut source = db();
    write_story(&mut source, &layout, &log, false)?;
    seed(&source, key)?;
    export_collection(&source, FILE, &path)?;

    let sidecar = Connection::open(&path)?;
    sidecar
        .execute("UPDATE main.haiyaku_provisional_group SET event_count = 5 WHERE book = ?1 AND number = 2", [key])?;
    sidecar.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, quote, type, name_entity, text)
         VALUES (?1, 2, 4, 0, 13, 'Bea arrived.', 'introduced', 'c3', 'Bea')",
        [key],
    )?;
    sidecar.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, quote, type, overturn_from, overturn_to, overturn_kind, overturn_note)
         VALUES (?1, 2, 5, 0, 14, 'Bea had never met Bo.', 'overturned', 'c3', 'c2', 'friend', 'never met')",
        [key],
    )?;
    sidecar.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, quote, type, same_as_entity, other)
         VALUES (?1, 2, 6, 0, 15, 'Bea was Ada.', 'same_as', 'c1', 'c3')",
        [key],
    )?;

    let mut target = db();
    let result = import_collection(&mut target, &path, FILE);
    assert!(matches!(result, Err(Error::Invalid(ref why)) if why.contains("active relation")), "{result:?}");
    assert!(read_layout(&target, FILE)?.is_empty());
    Ok(())
}

#[test]
fn standalone_import_refuses_unrelated_provisional_rows() -> Result<()> {
    let dir = dir();
    let mut target = library();
    for edit in ORPHANS {
        let path = exported(dir.path());
        let source = Connection::open(&path)?;
        source.pragma_update(None, "foreign_keys", false)?;
        source.execute("UPDATE main.haiyaku_book SET title = 'Revised'", [])?;
        source.execute(edit, ["missing"])?;
        drop(source);
        assert!(import_book(&mut target, &path, &hash()).is_err(), "{edit}");
        assert_eq!(read_book(&target, &hash())?, keeper());
        assert_eq!(read_links(&target, "keepers", "published")?, keepers_links());
    }
    Ok(())
}

#[test]
fn series_export_rejects_provisional_rows_for_a_standalone_member() -> Result<()> {
    let dir = dir();
    let path = dir.path().join("series.db");
    let member = hash();
    let mut unrelated = keeper();
    unrelated.book.sha256 = OTHER_FILE.into();
    for edit in ORPHANS {
        let mut source = library();
        write_book(&mut source, &unrelated)?;
        source.pragma_update(None, "foreign_keys", false)?;
        assert_eq!(source.execute(edit, [OTHER_FILE])?, 1);
        export_series(&source, "keepers", &path)?;
        let before = fs::read(&path)?;

        assert_eq!(source.execute(edit, [&member])?, 1);
        let result = export_series(&source, "keepers", &path);
        assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains(&member)), "{edit}: {result:?}");
        assert_eq!(fs::read(&path)?, before);
    }
    Ok(())
}

#[test]
fn series_exports_only_members() -> Result<()> {
    let dir = dir();
    let path = dir.path().join("coast.db");
    let mut source = db();
    let mut db = db();
    let (first, original) = story(FILE, "first", &[1], 3);
    let (second, second_log) = story(FILE, "second", &[4, 6], 8);
    let (unrelated, unrelated_log) = story(FILE, "unrelated", &[8], 9);
    let (other, other_log) = story(OTHER_FILE, "other", &[1], 3);
    let first_key = original.book.sha256.clone();
    let second_key = second_log.book.sha256.clone();
    let ordinary = keepers_return();
    let series = Series {
        name: "coast".into(),
        title: "Coast".into(),
        orders: vec![Order {
            name: "published".into(),
            books: vec![first_key.clone(), second_key.clone(), ordinary.book.sha256.clone()],
        }],
    };
    let order = &series.orders[0].name;
    let old_links = vec![Link {
        earlier: EntityKey { book: first_key.clone(), id: "ada".into() },
        later: EntityKey { book: second_key.clone(), id: "ada".into() },
        method: LinkMethod::Model { quote: "Ada lit the lamp.".into() },
        chapter: 1,
        at: at(4),
    }];
    let logs = [original.clone(), second_log.clone(), ordinary.clone()];
    for library in [&mut source, &mut db] {
        for (layout, log) in
            [(&first, &original), (&second, &second_log), (&unrelated, &unrelated_log), (&other, &other_log)]
        {
            write_story(library, layout, log, false)?;
        }
        write_book(library, &ordinary)?;
        put_series(library, &series)?;
        put_links(library, &series.name, order, &old_links, &logs)?;
    }

    export_series(&source, &series.name, &path)?;
    let sidecar = Connection::open(&path)?;
    assert_eq!(count(&sidecar, "haiyaku_book"), 3);
    assert_eq!(count(&sidecar, "haiyaku_collection"), 1);
    assert_eq!(read_layout(&sidecar, FILE)?, [first.clone(), second]);
    assert_eq!(read_book(&sidecar, &ordinary.book.sha256)?, ordinary);
    drop(sidecar);
    for _ in 0..2 {
        assert_eq!(import_series(&mut db, &path)?, series);
        assert_eq!(read_links(&db, &series.name, order)?, old_links);
        assert_eq!(read_book(&db, &unrelated_log.book.sha256)?, unrelated_log);
        assert_eq!(read_book(&db, &other_log.book.sha256)?, other_log);
    }

    let file = Connection::open(&path)?;
    file.execute("UPDATE haiyaku_book SET title = 'Changed' WHERE sha256 = ?1", [&first_key])?;
    file.execute("UPDATE haiyaku_story SET end_block = 2 WHERE book = ?1", [&second_key])?;
    assert!(import_series(&mut db, &path).is_err());
    assert_eq!(read_book(&db, &first_key)?, original);
    assert_eq!(read_links(&db, &series.name, order)?, old_links);

    file.execute("UPDATE haiyaku_story SET end_block = 8 WHERE book = ?1", [&second_key])?;
    file.pragma_update(None, "foreign_keys", false)?;
    file.execute("DELETE FROM haiyaku_book WHERE sha256 = ?1", [&second_key])?;
    assert!(matches!(import_series(&mut db, &path), Err(Error::Invalid(why)) if why.contains(&second_key)));
    assert_eq!(read_book(&db, &first_key)?, original);
    assert_eq!(read_links(&db, &series.name, order)?, old_links);
    Ok(())
}

#[test]
fn export_holds_the_one_book_and_no_series() {
    let dir = dir();
    let mut source = db();
    write_book(&mut source, &keeper()).unwrap();
    write_book(&mut source, &keepers_return()).unwrap();
    put_series(&mut source, &keepers()).unwrap();
    put_links(&mut source, "keepers", "published", &keepers_links(), &keepers_logs()).unwrap();

    let second = keepers_return().book.sha256;
    let path = dir.path().join("return.haiyaku.db");
    export_book(&source, &second, &path).unwrap();
    // The temporary file the export wrote to is gone, and so is its journal.
    assert_eq!(files(dir.path()), ["return.haiyaku.db"]);

    let sidecar = Connection::open(&path).unwrap();
    assert_eq!(schema_version(&sidecar).unwrap(), Some(SCHEMA_VERSION));
    assert_eq!(read_book(&sidecar, &second).unwrap(), keepers_return());
    assert_eq!(count(&sidecar, "haiyaku_book"), 1);
    for table in [
        "haiyaku_series",
        "haiyaku_order",
        "haiyaku_order_book",
        "haiyaku_link",
        "haiyaku_provisional",
        "haiyaku_provisional_group",
        "haiyaku_provisional_event",
    ] {
        assert_eq!(count(&sidecar, table), 0, "{table}");
    }
}

#[test]
fn import_refuses_an_expected_hash_that_is_not_64_lowercase_hex_digits() {
    let dir = dir();
    let sidecar = exported(dir.path());

    let mut target = db();
    // The first is the sidecar's own hash in the other letter case.
    for expected in [hash().to_uppercase(), "a".repeat(63), format!("{}g", "a".repeat(63))] {
        let result = import_book(&mut target, &sidecar, &expected);
        assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains("64 lowercase hex digits")), "{result:?}");
    }
    assert_no_book(&target);
}

#[test]
fn importing_an_unchanged_book_keeps_its_links() {
    let dir = dir();
    let mut library = db();
    write_book(&mut library, &keeper()).unwrap();
    write_book(&mut library, &keepers_return()).unwrap();
    put_series(&mut library, &keepers()).unwrap();
    put_links(&mut library, "keepers", "published", &keepers_links(), &keepers_logs()).unwrap();

    // As a scan of the library's folder does: every sidecar it finds, changed or not.
    for (name, log) in [("keeper.haiyaku.db", keeper()), ("return.haiyaku.db", keepers_return())] {
        let path = dir.path().join(name);
        export_book(&library, &log.book.sha256, &path).unwrap();
        import_book(&mut library, &path, &log.book.sha256).unwrap();
        assert_eq!(read_links(&library, "keepers", "published").unwrap(), keepers_links(), "{name}");
    }
}

#[test]
fn import_refuses_other_hash() {
    let dir = dir();
    let sidecar = exported(dir.path());
    let other = "c".repeat(64);

    let mut target = db();
    let result = import_book(&mut target, &sidecar, &other);
    assert!(
        matches!(&result, Err(Error::HashMismatch { expected, found }) if *expected == other && *found == hash()),
        "{result:?}"
    );
    assert_no_book(&target);
}

#[test]
fn import_refuses_a_sidecar_with_two_books() {
    let dir = dir();
    let sidecar = exported(dir.path());
    let mut second = Connection::open(&sidecar).unwrap();
    second.pragma_update(None, "foreign_keys", "ON").unwrap();
    write_book(&mut second, &keepers_return()).unwrap();
    drop(second);

    let mut target = db();
    let result = import_book(&mut target, &sidecar, &hash());
    assert!(matches!(&result, Err(Error::HashMismatch { found, .. }) if found == "2 books"), "{result:?}");
    assert_no_book(&target);
}

#[test]
fn import_refuses_newer_schema() {
    let dir = dir();
    let sidecar = exported(dir.path());
    let newer = SCHEMA_VERSION + 1;
    Connection::open(&sidecar).unwrap().execute("UPDATE haiyaku_schema SET version = ?1", [newer]).unwrap();

    let mut target = db();
    let result = import_book(&mut target, &sidecar, &hash());
    assert!(
        matches!(result, Err(Error::SchemaTooNew { found, supported: SCHEMA_VERSION }) if found == newer),
        "{result:?}"
    );
    assert_no_book(&target);
}

#[test]
fn import_leaves_sidecar_untouched() {
    let dir = dir();
    let sidecar = exported(dir.path());
    // As on a read-only share: an import that tried to write would fail here.
    let mut permissions = fs::metadata(&sidecar).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&sidecar, permissions).unwrap();
    let before = fs::read(&sidecar).unwrap();

    import_book(&mut db(), &sidecar, &hash()).unwrap();
    assert!(fs::read(&sidecar).unwrap() == before, "the import changed the sidecar's bytes");
    assert_eq!(files(dir.path()), ["keeper.haiyaku.db"]);
}

// A file from before any table, at version 0. Migrated, it holds no book, which is enough to show that the
// migration ran, and ran on a copy.
#[test]
fn import_migrates_an_older_sidecar_in_memory() {
    let dir = dir();
    let sidecar = dir.path().join("old.haiyaku.db");
    Connection::open(&sidecar)
        .unwrap()
        .execute_batch("CREATE TABLE haiyaku_schema (version INTEGER NOT NULL); INSERT INTO haiyaku_schema VALUES (0)")
        .unwrap();
    let before = fs::read(&sidecar).unwrap();

    let mut target = db();
    let result = import_book(&mut target, &sidecar, &hash());
    // Not SQLite's "no such table": the book was looked for in tables the migration made.
    assert!(matches!(&result, Err(Error::HashMismatch { found, .. }) if found == "no book"), "{result:?}");
    assert!(fs::read(&sidecar).unwrap() == before, "the import changed the sidecar's bytes");
    assert_eq!(files(dir.path()), ["old.haiyaku.db"]);
    assert_no_book(&target);
}

// O6: a sidecar that a haiyaku at schema version 1 wrote, which a migration has to bring to version 2 without
// writing to the file.
#[test]
fn import_migrates_a_version_one_sidecar() {
    let dir = dir();
    let sidecar = dir.path().join("keeper.haiyaku.db");
    let log = keeper_with_appearance();
    let file = Connection::open(&sidecar).unwrap();
    file.pragma_update(None, "foreign_keys", "ON").unwrap();
    version_one(&file, &log);
    drop(file);
    let before = fs::read(&sidecar).unwrap();

    let mut target = db();
    import_book(&mut target, &sidecar, &hash()).unwrap();
    assert_eq!(read_book(&target, &hash()).unwrap(), log);
    assert!(fs::read(&sidecar).unwrap() == before, "the import changed the sidecar's bytes");
    assert_eq!(files(dir.path()), ["keeper.haiyaku.db"]);
}

#[test]
fn imports_v1_and_v2_series_without_rewriting_them() -> Result<()> {
    let dir = dir();
    let log = keeper_with_appearance();
    let series = Series {
        name: "keepers".into(),
        title: "Keepers".into(),
        orders: vec![Order { name: "published".into(), books: vec![log.book.sha256.clone()] }],
    };
    for version in [1, 2] {
        let path = dir.path().join(format!("v{version}.db"));
        let mut source = Connection::open(&path)?;
        source.pragma_update(None, "foreign_keys", true)?;
        version_one(&source, &log);
        if version == 2 {
            source.execute_batch(VERSION_TWO)?;
            source.execute("UPDATE main.haiyaku_schema SET version = 2", [])?;
        }
        put_series(&mut source, &series)?;
        drop(source);
        let before = fs::read(&path)?;
        let mut target = db();
        assert_eq!(import_series(&mut target, &path)?, series);
        assert_eq!(read_book(&target, &log.book.sha256)?, log);
        if version == 2 {
            let copy = dir.path().join("v2-export.db");
            let legacy = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            export_series(&legacy, &series.name, &copy)?;
            let mut target = db();
            assert_eq!(import_series(&mut target, &copy)?, series);
            assert_eq!(read_book(&target, &log.book.sha256)?, log);
        }
        assert_eq!(fs::read(&path)?, before);
    }
    Ok(())
}

#[test]
fn import_refuses_a_database_that_is_not_a_sidecar() {
    let dir = dir();
    let notes = dir.path().join("notes.db");
    Connection::open(&notes).unwrap().execute_batch("CREATE TABLE note (text TEXT NOT NULL)").unwrap();

    let mut target = db();
    let result = import_book(&mut target, &notes, &hash());
    assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains("not a haiyaku sidecar")), "{result:?}");
    assert_no_book(&target);
}

#[test]
fn import_refuses_a_file_that_is_not_a_database() {
    let dir = dir();
    let letter = dir.path().join("letter.txt");
    fs::write(&letter, "Dear Ada, the lamp is out again.").unwrap();

    let mut target = db();
    let result = import_book(&mut target, &letter, &hash());
    assert!(matches!(result, Err(Error::Sqlite(_))), "{result:?}");
    assert_no_book(&target);
}

// A connection that could write would make the missing file, an empty database, where the sidecar should be.
#[test]
fn import_of_a_missing_sidecar_creates_no_file() {
    let dir = dir();
    let mut target = db();
    let result = import_book(&mut target, &dir.path().join("gone.haiyaku.db"), &hash());
    assert!(matches!(result, Err(Error::Sqlite(_))), "{result:?}");
    assert!(files(dir.path()).is_empty());
    assert_no_book(&target);
}

#[test]
fn export_replaces_existing_file() {
    let dir = dir();
    let mut source = db();
    write_book(&mut source, &keeper()).unwrap();
    let path = dir.path().join("keeper.haiyaku.db");
    export_book(&source, &hash(), &path).unwrap();

    let mut retitled = keeper();
    retitled.book.title = "The Lighthouse Keeper, Revised".into();
    write_book(&mut source, &retitled).unwrap();
    export_book(&source, &hash(), &path).unwrap();
    assert_eq!(files(dir.path()), ["keeper.haiyaku.db"]);

    let mut target = db();
    import_book(&mut target, &path, &hash()).unwrap();
    assert_eq!(read_book(&target, &hash()).unwrap(), retitled);
}

#[test]
fn export_unknown_book_writes_nothing() {
    let dir = dir();
    let unknown = "c".repeat(64);
    let result = export_book(&db(), &unknown, &dir.path().join("nobody.haiyaku.db"));
    assert!(matches!(&result, Err(Error::NotFound(what)) if what.contains(&unknown)), "{result:?}");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn failed_export_leaves_no_temporary_file() {
    let dir = dir();
    let mut source = db();
    write_book(&mut source, &keeper()).unwrap();
    // A directory is in the way, so the rename at the end fails.
    let taken = dir.path().join("keeper.haiyaku.db");
    fs::create_dir(&taken).unwrap();

    let result = export_book(&source, &hash(), &taken);
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
    assert_eq!(files(dir.path()), ["keeper.haiyaku.db"]);
    assert!(taken.is_dir());
}

#[test]
fn series_sidecar_round_trips() {
    let dir = dir();
    let source = library();
    let sidecar = dir.path().join("keepers.series.haiyaku.db");
    export_series(&source, "keepers", &sidecar).unwrap();
    // The temporary file the export wrote to is gone, and so is its journal.
    assert_eq!(files(dir.path()), ["keepers.series.haiyaku.db"]);

    let mut target = db();
    assert_eq!(import_series(&mut target, &sidecar).unwrap(), keepers());
    assert_eq!(read_series(&target, "keepers").unwrap(), read_series(&source, "keepers").unwrap());
    assert_eq!(
        read_links(&target, "keepers", "published").unwrap(),
        read_links(&source, "keepers", "published").unwrap()
    );
    for sha256 in [keeper().book.sha256, keepers_return().book.sha256] {
        assert_eq!(read_book(&target, &sha256).unwrap(), read_book(&source, &sha256).unwrap());
    }
}

#[test]
fn series_import_replaces_a_differing_log_and_keeps_the_sidecars_links() {
    let dir = dir();
    let sidecar = exported_series(dir.path());

    let mut target = library_with_another_return();
    import_series(&mut target, &sidecar).unwrap();
    assert_eq!(read_book(&target, &keepers_return().book.sha256).unwrap(), keepers_return());
    assert_eq!(read_links(&target, "keepers", "published").unwrap(), keepers_links());
}

#[test]
fn book_sidecar_imported_after_drops_that_books_links() {
    let dir = dir();
    let sidecar = exported_series(dir.path());
    let mut target = library_with_another_return();
    import_series(&mut target, &sidecar).unwrap();

    let differing = extracted_again(keepers_return());
    let mut elsewhere = db();
    write_book(&mut elsewhere, &differing).unwrap();
    let book_sidecar = dir.path().join("return.haiyaku.db");
    export_book(&elsewhere, &differing.book.sha256, &book_sidecar).unwrap();

    import_book(&mut target, &book_sidecar, &differing.book.sha256).unwrap();
    assert_eq!(read_book(&target, &differing.book.sha256).unwrap(), differing);
    // Both links name the second book: the ids they hold need not mean the same characters in its new log.
    assert_eq!(read_links(&target, "keepers", "published").unwrap(), []);
    assert_eq!(read_series(&target, "keepers").unwrap(), keepers());
}

// The links are refused after both books have been written, and those writes dropped the links of another
// series: the rollback has to take all of it back.
#[test]
fn failed_series_import_changes_nothing() {
    let dir = dir();
    let sidecar = exported_series(dir.path());
    // As by hand, past the export's checks: the old sailor's link moved to chapter 2's document while it still
    // holds from chapter 3.
    let file = Connection::open(&sidecar).unwrap();
    file.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let moved = file.execute("UPDATE haiyaku_link SET document = 2 WHERE later_entity = 'sailor'", []).unwrap();
    assert_eq!(moved, 1);
    drop(file);

    let mut target = db();
    let (first, second) = (extracted_again(keeper()), extracted_again(keepers_return()));
    write_book(&mut target, &first).unwrap();
    write_book(&mut target, &second).unwrap();
    let lighthouse =
        Series { name: "lighthouse".into(), title: "The Lighthouse Books".into(), orders: keepers().orders };
    put_series(&mut target, &lighthouse).unwrap();
    put_links(&mut target, "lighthouse", "published", &keepers_links(), &[first.clone(), second.clone()]).unwrap();

    let result = import_series(&mut target, &sidecar);
    assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains("document 2")), "{result:?}");
    assert_eq!(read_book(&target, &first.book.sha256).unwrap(), first);
    assert_eq!(read_book(&target, &second.book.sha256).unwrap(), second);
    assert_eq!(read_series(&target, "lighthouse").unwrap(), lighthouse);
    assert_eq!(read_links(&target, "lighthouse", "published").unwrap(), keepers_links());
    assert!(matches!(read_series(&target, "keepers"), Err(Error::NotFound(_))));
    assert_eq!(count(&target, "haiyaku_link"), 2);
}

#[test]
fn series_import_refuses_orphan_order_rows() -> Result<()> {
    let dir = dir();
    for (table, edit) in [
        ("haiyaku_link", "UPDATE main.haiyaku_link SET order_name = 'missing'"),
        (
            "haiyaku_order_book",
            "INSERT INTO main.haiyaku_order_book
             SELECT series, 'missing', position, book FROM main.haiyaku_order_book",
        ),
        ("haiyaku_order", "INSERT INTO main.haiyaku_order VALUES ('missing', 'published', 0)"),
    ] {
        let path = dir.path().join(format!("{table}.db"));
        export_series(&library(), "keepers", &path)?;
        let source = Connection::open(&path)?;
        source.pragma_update(None, "foreign_keys", false)?;
        source.execute(edit, [])?;
        drop(source);

        let mut target = library();
        let original = keeper();
        let old_links = read_links(&target, "keepers", "published")?;
        target.execute_batch("CREATE TEMP TABLE haiyaku_order (unrelated TEXT)")?;
        let result = import_series(&mut target, &path);
        assert_eq!(read_links(&target, "keepers", "published")?, old_links, "{table}: {result:?}");
        assert_eq!(read_book(&target, &original.book.sha256)?, original);
        assert_eq!(read_series(&target, "keepers")?, keepers());
        assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains(table)), "{result:?}");
    }
    Ok(())
}

#[test]
fn import_refuses_a_sidecar_without_one_series() {
    let dir = dir();
    let book_sidecar = exported(dir.path());
    let two_series = exported_series(dir.path());
    let mut second = Connection::open(&two_series).unwrap();
    second.pragma_update(None, "foreign_keys", "ON").unwrap();
    put_series(&mut second, &Series { name: "lighthouse".into(), ..keepers() }).unwrap();
    drop(second);

    let mut target = db();
    for (sidecar, held) in [(&book_sidecar, "0 series"), (&two_series, "2 series")] {
        let result = import_series(&mut target, sidecar);
        let named = sidecar.display().to_string();
        assert!(
            matches!(&result, Err(Error::Invalid(why)) if why.contains(&named) && why.contains(held)),
            "{result:?}"
        );
    }
    assert_no_book(&target);
}

// Only a file written with its foreign keys off can list a book it does not hold.
#[test]
fn import_refuses_a_series_sidecar_without_a_book_it_lists() {
    let dir = dir();
    let sidecar = exported_series(dir.path());
    let second = keepers_return().book.sha256;
    let file = Connection::open(&sidecar).unwrap();
    file.pragma_update(None, "foreign_keys", "OFF").unwrap();
    file.execute("DELETE FROM haiyaku_book WHERE sha256 = ?1", [&second]).unwrap();
    drop(file);

    let mut target = db();
    let result = import_series(&mut target, &sidecar);
    let named = sidecar.display().to_string();
    assert!(matches!(&result, Err(Error::Invalid(why)) if why.contains(&named) && why.contains(&second)), "{result:?}");
    assert_no_book(&target);
}

#[test]
fn series_import_requires_foreign_keys() {
    let dir = dir();
    let sidecar = exported_series(dir.path());

    let mut target = db();
    target.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let result = import_series(&mut target, &sidecar);
    assert!(matches!(result, Err(Error::ForeignKeysOff)), "{result:?}");
    assert_no_book(&target);
}

#[test]
fn export_of_an_unknown_series_writes_nothing() {
    let dir = dir();
    let result = export_series(&library(), "nobody", &dir.path().join("nobody.haiyaku.db"));
    assert!(matches!(&result, Err(Error::NotFound(what)) if what == "series nobody"), "{result:?}");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn sha256_of_abc() {
    let dir = dir();
    let path = dir.path().join("abc.txt");
    fs::write(&path, "abc").unwrap();
    assert_eq!(sha256_file(&path).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

// FIPS 180's long test vector: a file that takes more than one read to hash.
#[test]
fn sha256_of_a_million_a() {
    let dir = dir();
    let path = dir.path().join("a.txt");
    fs::write(&path, "a".repeat(1_000_000)).unwrap();
    assert_eq!(sha256_file(&path).unwrap(), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn sha256_of_a_missing_file_is_an_io_error() {
    let dir = dir();
    assert!(matches!(sha256_file(&dir.path().join("gone.epub")), Err(Error::Io(_))));
}

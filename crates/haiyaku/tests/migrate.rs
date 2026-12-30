//! The schema and its migration runner through the public API, on in-memory databases.

mod common;

use common::provisional::{island, seed};
use common::stories::OTHER_FILE;
use common::{VERSION_TWO, keeper_with_appearance, version_one};
use haiyaku::Error;
use haiyaku::log::BookLog;
use haiyaku::store::{
    SCHEMA_VERSION, StoryLayout, migrate, read_book, read_layout, read_links, read_series, schema_version, story_key,
    write_story,
};
use rusqlite::Connection;

/// In name order, as `tables` returns them.
const TABLES: [&str; 22] = [
    "haiyaku_appearance",
    "haiyaku_book",
    "haiyaku_chapter",
    "haiyaku_collection",
    "haiyaku_collection_document",
    "haiyaku_document",
    "haiyaku_entity",
    "haiyaku_event",
    "haiyaku_link",
    "haiyaku_name",
    "haiyaku_order",
    "haiyaku_order_book",
    "haiyaku_overturn",
    "haiyaku_provisional",
    "haiyaku_provisional_event",
    "haiyaku_provisional_group",
    "haiyaku_relation",
    "haiyaku_same_as",
    "haiyaku_schema",
    "haiyaku_series",
    "haiyaku_story",
    "haiyaku_story_chapter",
];

const KEEPER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const RETURN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// The tables of the connection's main database.
fn tables(conn: &Connection) -> Vec<String> {
    let mut stmt = conn.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' ORDER BY name").unwrap();
    stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn count(conn: &Connection, table: &str) -> u32 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}

/// The table of each row whose foreign key finds no parent.
fn dangling(conn: &Connection) -> Vec<String> {
    let mut stmt = conn.prepare("PRAGMA main.foreign_key_check").unwrap();
    stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn foreign_keys(conn: &Connection) -> bool {
    conn.pragma_query_value(None, "foreign_keys", |row| row.get(0)).unwrap()
}

fn migration_story() -> (StoryLayout, BookLog) {
    let (mut layout, mut log) = island();
    layout.file = OTHER_FILE.into();
    log.book.sha256 = story_key(&layout.file, &layout.id).unwrap();
    (layout, log)
}

/// A current database with two invented books, a reading order and a link.
fn filled() -> Connection {
    let conn = filled_v2();
    migrate(&conn).unwrap();
    conn
}

/// A database made at v2, with rows for every v2 table, including an overturned event.
fn filled_v2() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn.execute_batch(include_str!("../src/store/schema/001_initial.sql")).unwrap();
    conn.execute_batch(VERSION_TWO).unwrap();
    conn.execute_batch(
        "CREATE TABLE main.haiyaku_schema (version INTEGER NOT NULL); INSERT INTO main.haiyaku_schema VALUES (2)",
    )
    .unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO haiyaku_book VALUES
            ('{KEEPER}', 'The Keeper', 'en', 'recorded', 'none', 1, '2026-01-01T00:00:00Z'),
            ('{RETURN}', 'The Keeper''s Return', 'en', 'recorded', 'none', 1, '2026-01-02T00:00:00Z');
         INSERT INTO haiyaku_chapter VALUES
            ('{KEEPER}', 1, 0, 'The Lamp', 1.5, NULL, 4, 0),
            ('{RETURN}', 1, 0, 'The Boat', 2.0, 0.01, 1, 1);
         INSERT INTO haiyaku_document VALUES
            ('{KEEPER}', 0, 'cover.xhtml', NULL),
            ('{KEEPER}', 1, 'ch1.xhtml', 1),
            ('{RETURN}', 0, 'ch1.xhtml', 1);
         INSERT INTO haiyaku_entity VALUES
            ('{KEEPER}', 'ada', 'character'),
            ('{KEEPER}', 'tom', 'character'),
            ('{RETURN}', 'ada', 'character');
         INSERT INTO haiyaku_event VALUES
            ('{KEEPER}', 1, 1, 1, 0, 'introduced', 'Ada lit the lamp.'),
            ('{KEEPER}', 2, 1, 1, 0, 'appeared', 'Ada lit the lamp.'),
            ('{KEEPER}', 3, 1, 1, 2, 'relation', 'Tom had rowed with her since spring.'),
            ('{KEEPER}', 4, 1, 1, 5, 'same_as', 'The rower was Tom.'),
            ('{KEEPER}', 5, 1, 1, 6, 'overturned', 'Tom had never once rowed with her.');
         INSERT INTO haiyaku_name VALUES ('{KEEPER}', 1, 'ada', 'Miss Ada', 'Ada', NULL, 'Miss', 'female');
         INSERT INTO haiyaku_appearance VALUES ('{KEEPER}', 2, 'ada');
         INSERT INTO haiyaku_relation VALUES ('{KEEPER}', 3, 'ada', 'tom', 'friend', 'they row together');
         INSERT INTO haiyaku_same_as VALUES ('{KEEPER}', 4, 'ada', 'tom');
         INSERT INTO haiyaku_overturn VALUES ('{KEEPER}', 5, 'ada', 'tom', 'friend', 'they never rowed together');
         INSERT INTO haiyaku_series VALUES ('keepers', 'The Keepers');
         INSERT INTO haiyaku_order VALUES ('keepers', 'published', 0);
         INSERT INTO haiyaku_order_book VALUES
            ('keepers', 'published', 0, '{KEEPER}'),
            ('keepers', 'published', 1, '{RETURN}');
         INSERT INTO haiyaku_link VALUES
            ('keepers', 'published', '{RETURN}', 'ada', '{KEEPER}', 'ada', 'name', NULL, 1, 0, 0);"
    ))
    .unwrap();
    conn
}

#[test]
fn migrate_creates_every_table() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    assert_eq!(tables(&conn), TABLES);
    assert_eq!(SCHEMA_VERSION, 4);
}

#[test]
fn migrate_twice_is_a_no_op() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn).unwrap();
    migrate(&conn).unwrap();
    assert_eq!(tables(&conn), TABLES);
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    assert_eq!(count(&conn, "haiyaku_schema"), 1);
}

#[test]
fn migrate_leaves_user_version_alone() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", 31).unwrap();
    migrate(&conn).unwrap();
    let user_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(user_version, 31);
}

#[test]
fn migrate_leaves_foreign_keys_as_set() {
    for on in [true, false] {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", on).unwrap();
        migrate(&conn).unwrap();
        assert_eq!(tables(&conn), TABLES);
        assert_eq!(foreign_keys(&conn), on);
    }
}

#[test]
fn newer_schema_is_refused() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn).unwrap();
    conn.execute("UPDATE haiyaku_schema SET version = 5", []).unwrap();
    assert!(matches!(migrate(&conn), Err(Error::SchemaTooNew { found: 5, supported: 4 })));
    assert_eq!(schema_version(&conn).unwrap(), Some(5));
}

#[test]
fn migrate_in_a_rolled_back_transaction_leaves_no_tables() {
    let conn = Connection::open_in_memory().unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    migrate(&tx).unwrap();
    assert_eq!(schema_version(&tx).unwrap(), Some(4));
    tx.rollback().unwrap();
    assert!(tables(&conn).is_empty());
    assert_eq!(schema_version(&conn).unwrap(), None);
}

#[test]
fn migrate_in_a_committed_transaction_stays() {
    let conn = Connection::open_in_memory().unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    migrate(&tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(tables(&conn), TABLES);
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
}

#[test]
fn up_to_date_database_takes_no_write_lock() {
    // Under target/, so the file is never in the system's temporary directory.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let path = dir.path().join("current.db");
    let writer = Connection::open(&path).unwrap();
    migrate(&writer).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();

    let other = Connection::open(&path).unwrap();
    // Fail at once on the writer's lock rather than wait for it.
    other.busy_timeout(std::time::Duration::ZERO).unwrap();
    migrate(&other).unwrap();
    assert_eq!(schema_version(&other).unwrap(), Some(4));
}

#[test]
fn migrate_looks_only_at_the_main_database() {
    // Under target/, so the file is never in the system's temporary directory.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let side = dir.path().join("side.db");
    migrate(&Connection::open(&side).unwrap()).unwrap();

    // A database with no haiyaku tables of its own and a migrated one attached to it, as a sidecar might be.
    let conn = Connection::open_in_memory().unwrap();
    conn.execute("ATTACH DATABASE ?1 AS side", [side.to_str().unwrap()]).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), None);
    migrate(&conn).unwrap();
    assert_eq!(tables(&conn), TABLES);
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    assert_eq!(count(&conn, "main.haiyaku_schema"), 1);
    assert_eq!(count(&conn, "side.haiyaku_schema"), 1);
}

#[test]
fn a_temporary_table_of_the_name_is_not_the_schema() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TEMP TABLE haiyaku_schema (version INTEGER NOT NULL);
         INSERT INTO temp.haiyaku_schema VALUES (9)",
    )
    .unwrap();
    assert_eq!(schema_version(&conn).unwrap(), None);
    migrate(&conn).unwrap();
    assert_eq!(tables(&conn), TABLES);
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    // The version went into the main database's table and left the temporary one alone.
    let temporary: u32 = conn.query_row("SELECT version FROM temp.haiyaku_schema", [], |row| row.get(0)).unwrap();
    assert_eq!(temporary, 9);
}

#[test]
fn schema_table_without_its_row_is_refused() {
    let conn = Connection::open_in_memory().unwrap();
    migrate(&conn).unwrap();
    conn.execute("DELETE FROM haiyaku_schema", []).unwrap();
    assert!(matches!(migrate(&conn), Err(Error::Invalid(why)) if why.contains("haiyaku_schema")));
    assert!(matches!(schema_version(&conn), Err(Error::Invalid(why)) if why.contains("haiyaku_schema")));
    assert_eq!(tables(&conn), TABLES);
}

#[test]
fn fresh_connection_has_no_version() {
    let conn = Connection::open_in_memory().unwrap();
    assert_eq!(schema_version(&conn).unwrap(), None);
    assert!(tables(&conn).is_empty());
}

// SQLite checks that a foreign key names a real key of its parent only when a row is written, so a
// mistyped reference in the schema passes `migrate` and shows here.
#[test]
fn every_table_takes_a_row_with_foreign_keys_on() {
    let mut conn = filled();
    let (layout, log) = migration_story();
    write_story(&mut conn, &layout, &log, false).unwrap();
    seed(&conn, &log.book.sha256).unwrap();
    for table in TABLES {
        assert!(count(&conn, table) > 0, "{table} is empty");
    }
    assert!(dangling(&conn).is_empty());
    conn.execute("DELETE FROM main.haiyaku_provisional WHERE book = ?1", [&log.book.sha256]).unwrap();
    assert_eq!(count(&conn, "main.haiyaku_provisional_group"), 0);
    assert_eq!(count(&conn, "main.haiyaku_provisional_event"), 0);
}

#[test]
fn relation_to_an_entity_never_introduced_is_refused() {
    let conn = filled();
    conn.execute(
        "INSERT INTO haiyaku_event VALUES (?1, 6, 1, 1, 7, 'relation', 'She wrote to the harbour master.')",
        [KEEPER],
    )
    .unwrap();
    let dangling = conn
        .execute(
            "INSERT INTO haiyaku_relation VALUES (?1, 6, 'ada', 'harbour-master', 'acquaintance', 'she writes to him')",
            [KEEPER],
        )
        .unwrap_err();
    // The extended code: the plain one is also what a failed CHECK returns.
    assert_eq!(dangling.sqlite_error().map(|e| e.extended_code), Some(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY));
    assert_eq!(count(&conn, "haiyaku_relation"), 1);
}

/// A new database that stores its text in `encoding`, migrated.
fn migrated_in(encoding: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    // Before the first table: a database keeps the encoding it was created with.
    conn.pragma_update(None, "encoding", encoding).unwrap();
    migrate(&conn).unwrap();
    assert_eq!(conn.pragma_query_value(None, "encoding", |row| row.get::<_, String>(0)).unwrap(), encoding);
    conn
}

// `write_book` refuses such a hash before the schema sees it, so the rows here are written past it. In both
// encodings: the database is the caller's, and a check that measures the stored text holds in one alone.
#[test]
fn book_hash_that_is_not_64_lowercase_hex_digits_is_refused() {
    for encoding in ["UTF-8", "UTF-16le"] {
        book_hash_is_checked(&migrated_in(encoding), encoding);
    }
}

fn book_hash_is_checked(conn: &Connection, encoding: &str) {
    let insert =
        "INSERT INTO haiyaku_book VALUES (?1, 'The Lamp', 'en', 'recorded', 'none', 1, '2026-01-03T00:00:00Z')";
    let hashes = [
        "c".repeat(63),
        "c".repeat(65),
        "C".repeat(64),
        KEEPER.to_uppercase(),
        format!("{}g", "c".repeat(63)),
        // 64 characters that are not hex digits.
        "é".repeat(64),
        String::new(),
        // More after the 64 digits, behind a NUL: length() and GLOB read a text no further than that.
        format!("{}\0", "c".repeat(64)),
        format!("{}\0g", "c".repeat(64)),
        // 64 characters with a NUL among them, and no hex digits after it.
        format!("ccc\0{}", "C".repeat(60)),
        format!("{}\0", "c".repeat(63)),
    ];
    let check = Some(rusqlite::ffi::SQLITE_CONSTRAINT_CHECK);
    for sha256 in hashes {
        let refused = conn.execute(insert, [&sha256]).map_err(|e| e.sqlite_error().map(|e| e.extended_code));
        assert_eq!(refused, Err(check), "{encoding}: {sha256:?}");
    }
    // The 64 digits as a BLOB, which a lookup by the hash as text would never find.
    let blob = conn.execute(insert, ["c".repeat(64).into_bytes()]);
    assert_eq!(blob.map_err(|e| e.sqlite_error().map(|e| e.extended_code)), Err(check), "{encoding}: a BLOB");
    assert_eq!(count(conn, "haiyaku_book"), 0, "{encoding}");
    // Every digit the check has to let through.
    let taken = conn.execute(insert, ["0123456789abcdef".repeat(4)]);
    assert_eq!(taken, Ok(1), "{encoding}");
}

#[test]
fn deleting_events_takes_their_child_rows() {
    let conn = filled();
    conn.execute("DELETE FROM haiyaku_event WHERE book = ?1", [KEEPER]).unwrap();
    for table in ["haiyaku_name", "haiyaku_appearance", "haiyaku_relation", "haiyaku_same_as", "haiyaku_overturn"] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
}

#[test]
fn deleting_a_series_takes_its_orders_and_links() {
    let conn = filled();
    conn.execute("DELETE FROM haiyaku_series WHERE name = 'keepers'", []).unwrap();
    for table in ["haiyaku_order", "haiyaku_order_book", "haiyaku_link"] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
    assert_eq!(count(&conn, "haiyaku_book"), 2);
}

/// A database that version 1 of the schema made, holding a book with an event of every type that version
/// stores, with foreign keys on or off as `on` says.
fn version_one_db(on: bool) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", on).unwrap();
    version_one(&conn, &keeper_with_appearance());
    conn
}

// Migration 002 makes the events table again. With foreign keys on, dropping it takes the rows of its child
// tables by cascade, and the migration cannot turn them off: inside a transaction the pragma does nothing.
#[test]
fn version_one_migrates_keeping_every_row() {
    let log = keeper_with_appearance();
    for on in [true, false] {
        let conn = version_one_db(on);
        migrate(&conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), Some(4), "foreign keys on: {on}");
        assert_eq!(tables(&conn), TABLES, "foreign keys on: {on}");
        assert_eq!(read_book(&conn, &log.book.sha256).unwrap(), log, "foreign keys on: {on}");
        assert_eq!(dangling(&conn), Vec::<String>::new(), "foreign keys on: {on}");
        assert_eq!(foreign_keys(&conn), on);
    }
}

#[test]
fn version_one_migrates_inside_a_callers_transaction() {
    let log = keeper_with_appearance();
    for on in [true, false] {
        let conn = version_one_db(on);
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch("COMMIT").unwrap();
        assert_eq!(schema_version(&conn).unwrap(), Some(4), "foreign keys on: {on}");
        assert_eq!(tables(&conn), TABLES, "foreign keys on: {on}");
        assert_eq!(read_book(&conn, &log.book.sha256).unwrap(), log, "foreign keys on: {on}");
        assert_eq!(dangling(&conn), Vec::<String>::new(), "foreign keys on: {on}");
    }
}

// A bare table name finds a temporary table of that name before the main database's, and migration 002
// drops and fills the tables it makes again by name.
#[test]
fn version_one_migration_leaves_temporary_tables_of_its_names_alone() {
    let log = keeper_with_appearance();
    let conn = version_one_db(true);
    let names = [
        "haiyaku_event",
        "haiyaku_name",
        "haiyaku_appearance",
        "haiyaku_relation",
        "haiyaku_same_as",
        "haiyaku_overturn",
    ];
    for name in names {
        conn.execute_batch(&format!("CREATE TEMP TABLE {name} (note TEXT); INSERT INTO temp.{name} VALUES ('mine')"))
            .unwrap();
    }
    migrate(&conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    assert_eq!(tables(&conn), TABLES);
    for name in names {
        let notes: Vec<String> = conn
            .prepare(&format!("SELECT note FROM temp.{name}"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(notes, ["mine"], "{name}");
        // Out of the way of the reads below, which name the tables bare.
        conn.execute_batch(&format!("DROP TABLE temp.{name}")).unwrap();
    }
    assert_eq!(read_book(&conn, &log.book.sha256).unwrap(), log);
    assert_eq!(dangling(&conn), Vec::<String>::new());
}

#[test]
fn version_two_migrates_without_changing_standalone_logs_or_links() {
    let conn = filled_v2();
    let logs = [KEEPER, RETURN].map(|key| read_book(&conn, key).unwrap());
    let series = read_series(&conn, "keepers").unwrap();
    let links = read_links(&conn, "keepers", "published").unwrap();
    let v2_tables = tables(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    migrate(&tx).unwrap();
    assert_eq!(schema_version(&tx).unwrap(), Some(4));
    tx.rollback().unwrap();
    assert_eq!(schema_version(&conn).unwrap(), Some(2));
    assert_eq!(tables(&conn), v2_tables);

    migrate(&conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), Some(4));
    assert_eq!(tables(&conn), TABLES);
    assert_eq!([KEEPER, RETURN].map(|key| read_book(&conn, key).unwrap()), logs);
    assert_eq!(read_series(&conn, "keepers").unwrap(), series);
    assert_eq!(read_links(&conn, "keepers", "published").unwrap(), links);
    assert!(read_layout(&conn, KEEPER).unwrap().is_empty());
    assert!(dangling(&conn).is_empty());
    assert!(foreign_keys(&conn));
}

#[test]
fn v3_migrates_without_inventing_groups() -> haiyaku::Result<()> {
    let mut conn = filled_v2();
    conn.execute_batch(include_str!("../src/store/schema/003_collections.sql"))?;
    conn.execute("UPDATE main.haiyaku_schema SET version = 3", [])?;
    let (layout, log) = migration_story();
    let key = log.book.sha256.clone();
    write_story(&mut conn, &layout, &log, false)?;
    let original = read_book(&conn, &key)?;
    assert_eq!(schema_version(&conn)?, Some(3));
    assert_eq!(read_layout(&conn, &layout.file)?, std::slice::from_ref(&layout));

    migrate(&conn)?;
    assert_eq!(schema_version(&conn)?, Some(4));
    assert_eq!(count(&conn, "haiyaku_provisional"), 0);
    assert_eq!(read_book(&conn, &key)?, original);
    assert_eq!(read_layout(&conn, &layout.file)?, [layout]);
    assert!(dangling(&conn).is_empty());
    Ok(())
}

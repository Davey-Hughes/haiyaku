//! An invented provisional stream, written independently of extraction.

use haiyaku::log::BookLog;
use haiyaku::store::StoryLayout;
use haiyaku::{Result, Tap};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::stories::{FILE, story};

pub fn island() -> (StoryLayout, BookLog) {
    let (mut layout, log) = story(FILE, "island", &[2], 26);
    layout.spine[0].blocks = 30;
    (layout, log)
}

pub fn tap(block: u32) -> Tap<'static> {
    Tap { file: FILE, document: "plays.xhtml", block, version: 1 }
}

pub fn seed(conn: &Connection, key: &str) -> Result<()> {
    seed_at(conn, key, 0, 2)
}

pub fn seed_at(conn: &Connection, key: &str, document: u32, start: u32) -> Result<()> {
    conn.execute("INSERT INTO main.haiyaku_provisional VALUES (?1, 1, 10)", [key])?;
    conn.execute("INSERT INTO main.haiyaku_provisional_group VALUES (?1, 1, 1), (?1, 2, 2)", [key])?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, quote, type, name_entity, text, given) VALUES
         (?1, 1, 1, ?2, ?3, 'Ada lit the lamp.', 'introduced', 'c1', 'Ada', 'Ada'),
         (?1, 2, 2, ?2, ?3 + 10, 'Bo greeted Ada.', 'introduced', 'c2', 'Bo', 'Bo')",
        (key, document, start),
    )?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, quote, type, from_entity, to_entity, kind, note) VALUES
         (?1, 2, 3, ?2, ?3 + 10, 'Bo greeted her old friend Ada.', 'relation', 'c2', 'c1', 'friend', 'old friends')",
        (key, document, start),
    )?;
    Ok(())
}

pub fn seed_reveals(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("INSERT INTO main.haiyaku_provisional VALUES (?1, 1, 10)", [key])?;
    conn.execute("INSERT INTO main.haiyaku_provisional_group VALUES (?1, 1, 3), (?1, 2, 3), (?1, 3, 3)", [key])?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, name_entity, text, given, surname) VALUES
         (?1, 1, 1, 0, 2, 'introduced', 'Marsh lit the lamp.', 'c1', 'Marsh', NULL, 'Marsh'),
         (?1, 1, 2, 0, 3, 'alias', 'They called Marsh the lamplighter.', 'c1', 'the lamplighter', NULL, NULL),
         (?1, 1, 3, 0, 4, 'introduced', 'The visitor stepped out.', 'c3', 'the visitor', NULL, NULL),
         (?1, 2, 4, 0, 12, 'introduced', 'Bo Marsh arrived.', 'c2', 'Bo Marsh', 'Bo', 'Marsh'),
         (?1, 2, 5, 0, 13, 'alias', 'Call me Bowie, he said.', 'c2', 'Bowie', 'Bowie', NULL),
         (?1, 3, 7, 0, 22, 'named', 'Her name was Ada Marsh.', 'c1', 'Ada Marsh', 'Ada', 'Marsh')",
        [key],
    )?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, from_entity, to_entity, kind, note) VALUES
         (?1, 2, 6, 0, 14, 'relation', 'Bo tutored the visitor.', 'c2', 'c3', 'mentor', 'tutored the visitor')",
        [key],
    )?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, same_as_entity, other) VALUES
         (?1, 3, 8, 0, 23, 'same_as', 'Marsh was the visitor.', 'c1', 'c3')",
        [key],
    )?;
    conn.execute(
        "INSERT INTO main.haiyaku_provisional_event
         (book, number, seq, document, block, type, quote, overturn_from, overturn_to, overturn_kind, overturn_note) VALUES
         (?1, 3, 9, 0, 24, 'overturned', 'Bo never taught her.', 'c2', 'c1', 'mentor', 'never taught her')",
        [key],
    )?;
    Ok(())
}

pub fn group_counts(conn: &Connection, key: &str) -> Result<Vec<u32>> {
    let mut statement =
        conn.prepare("SELECT event_count FROM main.haiyaku_provisional_group WHERE book = ?1 ORDER BY number")?;
    Ok(statement.query_map([key], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub fn event_rows(conn: &Connection, key: &str) -> Result<Vec<Vec<Value>>> {
    let mut statement = conn.prepare("SELECT * FROM main.haiyaku_provisional_event WHERE book = ?1 ORDER BY seq")?;
    let columns = statement.column_count();
    Ok(statement
        .query_map([key], |row| (0..columns).map(|column| row.get(column)).collect())?
        .collect::<rusqlite::Result<_>>()?)
}

pub const ORPHANS: [&str; 3] = [
    "INSERT INTO main.haiyaku_provisional VALUES (?1, 1, 10)",
    "INSERT INTO main.haiyaku_provisional_group VALUES (?1, 1, 0)",
    "INSERT INTO main.haiyaku_provisional_event (book, number, seq, document, block, quote, type, appearance_entity)
     VALUES (?1, 1, 1, 0, 0, 'Ada lit the lamp.', 'appeared', 'c1')",
];

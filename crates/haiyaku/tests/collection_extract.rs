#![cfg(all(feature = "collections", feature = "extract"))]

mod common;

use std::sync::Mutex;

use common::collection::plays;
use common::stories::{at, story};
use haiyaku::collections::{Choice, Edit, Editor, Target};
use haiyaku::extract::{BatchOptions, Progress, extract_selection};
use haiyaku::llm::{Backend, Replay, Reply, Request};
use haiyaku::store::{migrate, read_book, read_layout, story_key, write_story};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

const AT: &str = "2026-12-28T00:00:00Z";
const ISLAND_QUOTE: &str = "Ada Marsh lights a lamp.";
const PORT_QUOTE: &str = "Ada Quinn waits at the quay.";

struct RecordingReplay<F> {
    replay: Replay,
    calls: Mutex<Vec<String>>,
    before: F,
}

impl<F> std::fmt::Debug for RecordingReplay<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingReplay").field("replay", &self.replay).finish_non_exhaustive()
    }
}

impl<F> RecordingReplay<F> {
    fn new(replies: &[Value], before: F) -> Self {
        Self { replay: Replay::new(replies.iter().map(Value::to_string).collect()), calls: Mutex::default(), before }
    }
}

impl<F: Fn() + Sync> Backend for RecordingReplay<F> {
    fn name(&self) -> &str {
        self.replay.name()
    }

    fn model(&self) -> &str {
        self.replay.model()
    }

    fn endpoint(&self) -> &str {
        self.replay.endpoint()
    }

    fn call(&self, request: &Request<'_>) -> haiyaku::Result<Reply> {
        self.calls.lock().unwrap().push(request.user.to_owned());
        (self.before)();
        self.replay.call(request)
    }
}

fn introduction(surname: &str, evidence: &str) -> Value {
    let aliases =
        if surname == "Marsh" { vec![common::epub::name("Ada", Some("Ada"), None, None, None)] } else { vec![] };
    json!({"characters": [
        {
            "ref": "new1",
            "name": common::epub::name(&format!("Ada {surname}"), Some("Ada"), Some(surname), None, None),
            "aliases": aliases,
            "evidence": evidence
        },
        { "ref": "new2", "evidence": format!("Ungrounded evidence for {surname}.") }
    ]})
}

#[test]
fn selection_resumes_after_port_fails() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island = draft.stories[0].id.clone();
    let port = draft.stories[1].id.clone();
    draft.apply(Edit::Accept { id: port.clone() })?;
    let selection = editor.select(&draft, Choice::All)?;
    let options = BatchOptions { cache: Some(dir.path()), extracted_at: AT, replace: false };
    let mut conn = common::db();
    let file = &editor.book().sha256;
    let island_key = story_key(file, &island)?;
    let port_key = story_key(file, &port)?;

    let mut invalid = draft.clone();
    invalid.stories[1].chapters[0].start = Target::Missing;
    assert!(editor.select(&invalid, Choice::All).is_err());
    let (old_layout, old_log) = story(file, &port, &[7], 9);
    let mut conflict = common::db();
    write_story(&mut conflict, &old_layout, &old_log, false)?;
    let denied = RecordingReplay::new(&[], || {});
    assert!(extract_selection(&mut conflict, &selection, &denied, &options, &mut |_| {}).is_err());
    let calls = denied.calls.into_inner().unwrap();
    assert_eq!(calls.len(), 0);

    let first = RecordingReplay::new(
        &[introduction("Marsh", ISLAND_QUOTE), json!({}), json!({}), json!({}), introduction("Quinn", PORT_QUOTE)],
        || {},
    );
    let mut completed = Vec::new();
    let mut chapters = Vec::new();
    let failed = extract_selection(&mut conn, &selection, &first, &options, &mut |progress| match progress {
        Progress::Chapter { id, chapter } => chapters.push((id.to_owned(), chapter.number)),
        Progress::Completed { id } => completed.push(id.to_owned()),
        Progress::Skipped { id } => panic!("unexpected skip of {id}"),
    });
    assert!(failed.unwrap_err().to_string().contains(&port));
    assert_eq!(completed, [island.as_str()]);
    assert_eq!(chapters, [(island.clone(), 1), (island.clone(), 2)]);
    assert_eq!(read_layout(&conn, file)?.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), [island.as_str()]);
    let island_log = read_book(&conn, &island_key)?;
    assert_eq!(island_log.events[0].at, at(2));
    assert_eq!(island_log.events[0].chapter, 1);
    assert_eq!(island_log.events[0].quote, ISLAND_QUOTE);
    assert_eq!(island_log.chapters.iter().map(|row| (row.number, row.toc_entry)).collect::<Vec<_>>(), [(1, 1), (2, 2)]);

    let calls = first.calls.into_inner().unwrap();
    assert_eq!(calls.len(), 7);
    // The Island roster contains an alias that would match in Port if carried across.
    assert!(calls[1].contains("Ada Marsh | Ada"), "{}", calls[1]);
    assert!(calls[4].contains("Characters so far (ref | name | other names):\n(none yet)"));
    for (index, prompt) in calls.iter().enumerate() {
        let wanted = match index {
            0 | 1 => ISLAND_QUOTE,
            2 | 3 => "The tide cuts off the path.",
            _ => PORT_QUOTE,
        };
        assert!(prompt.contains(wanted), "{prompt}");
        for unwanted in ["Introduction", "Intermission", "Notes on the plays."] {
            assert!(!prompt.contains(unwanted), "{prompt}");
        }
        if index < 4 {
            assert!(!prompt.contains("Ada Quinn"), "{prompt}");
        } else {
            assert!(!prompt.contains("Ada Marsh"), "{prompt}");
        }
    }

    let second = RecordingReplay::new(&[json!({})], || {});
    let report = extract_selection(&mut conn, &selection, &second, &options, &mut |_| {})?;
    assert_eq!(report.skipped, [island]);
    assert_eq!(second.calls.into_inner().unwrap().len(), 1);
    let port_log = read_book(&conn, &port_key)?;
    assert_eq!(port_log.events[0].at, at(7));
    assert_eq!(port_log.events[0].chapter, 1);
    assert_eq!(port_log.events[0].quote, PORT_QUOTE);
    assert_eq!((port_log.chapters[0].number, port_log.chapters[0].toc_entry), (1, 1));
    assert_eq!(read_book(&conn, &island_key)?, island_log);
    for (key, count, surname) in [(&island_key, 4, "Marsh"), (&port_key, 2, "Quinn")] {
        assert_eq!(std::fs::read_dir(dir.path().join(key).join("replies"))?.count(), count);
        let rejected = std::fs::read_to_string(dir.path().join(key).join("rejected/001.json"))?;
        assert!(rejected.contains(&format!("Ungrounded evidence for {surname}.")), "{rejected}");
    }
    assert!(!dir.path().join(file).exists());
    Ok(())
}

#[test]
fn batch_skips_a_story_committed_by_another_connection_during_a_call() -> haiyaku::Result<()> {
    for timestamp in ["2026-12-28T00:00:01Z", AT] {
        let dir = TempDir::new()?;
        let editor = Editor::open(&plays(dir.path()))?;
        let mut draft = editor.propose();
        let island = draft.stories[0].id.clone();
        let port = draft.stories[1].id.clone();
        draft.apply(Edit::Accept { id: port.clone() })?;
        let all = editor.select(&draft, Choice::All)?;
        let one = editor.select(&draft, Choice::One(island.clone()))?;
        let file = &editor.book().sha256;
        let island_key = story_key(file, &island)?;
        let path = dir.path().join("library.db");
        let mut conn = Connection::open(&path)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&conn)?;
        let concurrent = Connection::open(&path)?;
        concurrent.pragma_update(None, "foreign_keys", true)?;
        let writer = Mutex::new(Some(concurrent));
        let saved = Mutex::new(None);
        let replay = RecordingReplay::new(&[(); 6].map(|()| json!({})), || {
            if let Some(mut writer) = writer.lock().unwrap().take() {
                let options = BatchOptions { cache: None, extracted_at: timestamp, replace: false };
                let replies = Replay::new(vec!["{}".into(); 4]);
                extract_selection(&mut writer, &one, &replies, &options, &mut |_| {}).unwrap();
                *saved.lock().unwrap() = Some(read_book(&writer, &island_key).unwrap());
            }
        });

        let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
        let mut finished = Vec::new();
        let result = extract_selection(&mut conn, &all, &replay, &options, &mut |progress| match progress {
            Progress::Completed { id } => finished.push((id.to_owned(), "completed")),
            Progress::Skipped { id } => finished.push((id.to_owned(), "skipped")),
            Progress::Chapter { .. } => {}
        });
        let report = result.unwrap_or_else(|error| panic!("writer at {timestamp}: {error}"));
        assert_eq!(report.skipped, [island.as_str()]);
        assert_eq!(report.ready, [port.as_str()]);
        assert_eq!(finished, [(island.clone(), "skipped"), (port.clone(), "completed")]);
        assert_eq!(read_book(&conn, &island_key)?, saved.into_inner().unwrap().unwrap());
        assert_eq!(read_book(&conn, &story_key(file, &port)?)?.book.extracted_at, AT);
    }
    Ok(())
}

#[test]
fn overlapping_write_during_a_call_does_not_change_the_concurrent_log() -> haiyaku::Result<()> {
    concurrent_story_blocks_commit(2, 4)
}

#[test]
fn commit_rechecks_an_unselected_story_added_during_a_call() -> haiyaku::Result<()> {
    // This concurrent story is outside the selected range, so write_story alone would allow the write.
    concurrent_story_blocks_commit(6, 9)
}

fn concurrent_story_blocks_commit(start: u32, end: u32) -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let draft = editor.propose();
    let island = &draft.stories[0].id;
    let selection = editor.select(&draft, Choice::One(island.clone()))?;
    let path = dir.path().join("library.db");
    let mut conn = Connection::open(&path)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrate(&conn)?;
    let concurrent = Connection::open(&path)?;
    concurrent.pragma_update(None, "foreign_keys", true)?;
    let file = &editor.book().sha256;
    let (layout, log) = story(file, "concurrent", &[start], end);
    let writer = Mutex::new(Some(concurrent));
    let replay = RecordingReplay::new(&[json!({}), json!({}), json!({}), json!({})], || {
        if let Some(mut writer) = writer.lock().unwrap().take() {
            write_story(&mut writer, &layout, &log, false).unwrap();
        }
    });
    let options = BatchOptions { cache: None, extracted_at: AT, replace: true };
    let result = extract_selection(&mut conn, &selection, &replay, &options, &mut |_| {});
    assert!(result.is_err());
    assert_eq!(read_layout(&conn, file)?, [layout]);
    assert_eq!(read_book(&conn, &log.book.sha256)?, log);
    assert!(read_book(&conn, &story_key(file, island)?).is_err());
    Ok(())
}

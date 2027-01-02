#![cfg(all(feature = "collections", feature = "extract"))]

mod common;

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::collection::{
    BRIDGE_QUOTE, FRIEND_QUOTE, LANTERN_QUOTE, REVERSAL_QUOTE, outlined_book, plays, single_chapter,
    single_chapter_with_ending, split_chapter, two_long_stories,
};
use common::stories::{at, story};
use haiyaku::collections::{ChapterDraft, Choice, Decision, Edit, Editor, Target};
use haiyaku::extract::{BatchOptions, Progress, extract_selection, extract_selection_with_groups};
use haiyaku::fold::Cast;
use haiyaku::llm::{Backend, Replay, Reply, Request};
use haiyaku::store::{
    Order, Series, export_collection, export_series, import_collection, import_series, migrate, put_series, read_book,
    read_events, read_layout, story_key, write_story,
};
use haiyaku::{
    NamePart, Scope, Tap, TapMatches, cast_at_block, characters_named, characters_named_at, fold_series, story_at,
};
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
        let mut reply = self.replay.call(request)?;
        reply.seconds = 1.25;
        reply.cost_usd = Some(0.125);
        Ok(reply)
    }
}

fn tap(file: &str, block: u32) -> Tap<'_> {
    Tap { file, document: "plays.xhtml", block, version: 1 }
}

#[test]
fn only_a_usable_group_in_one_kept_chapter_runs_cold_or_warm() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    for (last_blocks, expected_group) in [(4, None), (5, Some(0..10))] {
        let editor = Editor::open(&split_chapter(dir.path(), last_blocks))?;
        let mut draft = editor.propose();
        let mut prefix = draft.stories.remove(0).chapters.remove(0);
        prefix.decision = Decision::Excluded;
        let id = draft.stories[0].id.clone();
        draft.apply(Edit::Accept { id: id.clone() })?;
        draft.stories[0].chapters.insert(0, prefix);
        let selection = editor.select(&draft, Choice::All)?;
        let expected_groups = expected_group.as_slice();
        assert_eq!(selection.estimated_calls(&id), Some(2 + 2 * expected_groups.len()));
        let replies = vec![json!({}); 2 + 2 * expected_groups.len()];
        check_cold_and_warm(&editor, &selection, &replies, expected_groups, dir.path())?;
    }

    let editor = Editor::open(&single_chapter(dir.path(), 21))?;
    let mut draft = editor.propose();
    let id = draft.stories[0].id.clone();
    draft.apply(Edit::Accept { id: id.clone() })?;
    draft.apply(Edit::InsertChapter {
        story: id,
        before: None,
        chapter: ChapterDraft {
            id: "night".into(),
            title: "Night".into(),
            start: Target::Block { path: "plays.xhtml".into(), block: 11 },
            decision: Decision::Kept,
        },
    })?;
    let selection = editor.select(&draft, Choice::All)?;
    check_cold_and_warm(&editor, &selection, &[(); 4].map(|()| json!({})), &[], dir.path())
}

fn check_cold_and_warm(
    editor: &Editor,
    selection: &haiyaku::collections::Selection<'_>,
    replies: &[Value],
    expected_groups: &[std::ops::Range<usize>],
    cache: &std::path::Path,
) -> haiyaku::Result<()> {
    let id = &selection.stories()[0].id;
    let key = story_key(&editor.book().sha256, id)?;
    let mut db = common::db();
    for replace in [false, true] {
        let backend = RecordingReplay::new(if replace { &[] } else { replies }, || {});
        let options = BatchOptions { cache: Some(cache), extracted_at: AT, replace };
        let mut ranges = Vec::new();
        let report =
            extract_selection_with_groups(&mut db, selection, &backend, &options, &mut |_| {}, &mut |group| {
                ranges.push(group.blocks);
            })?;
        assert_eq!(report.ready, [id.as_str()]);
        assert_eq!(ranges, expected_groups);
        assert_eq!(backend.calls.into_inner().unwrap().len(), if replace { 0 } else { replies.len() });
        assert_eq!(read_book(&db, &key)?.chapters.len(), selection.stories()[0].chapters.len());
        assert_eq!(cache.join(&key).join("provisional").is_dir(), !expected_groups.is_empty());
    }
    Ok(())
}

fn omit_story_key(mut cast: Cast) -> Cast {
    cast.books.clear();
    for character in &mut cast.characters {
        character.key.book.clear();
        character.first.book.clear();
        character.last.book.clear();
        assert!(character.merged.is_empty());
    }
    for relation in &mut cast.relations {
        relation.a.book.clear();
        relation.b.book.clear();
        for fact in &mut relation.facts {
            assert!(fact.from.is_none());
            fact.first.book.clear();
            fact.last.book.clear();
            if let Some(overturned) = &mut fact.overturned {
                overturned.at.book.clear();
            }
        }
    }
    cast
}

#[test]
fn single_chapter_commits_both_streams() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let mut prior = None;
    for (ending, name) in [("Secret heir arrives at dusk.", "Secret heir"), ("The ferryman returns.", "The ferryman")] {
        let editor = Editor::open(&single_chapter_with_ending(dir.path(), 21, ending))?;
        let mut draft = editor.propose();
        let id = draft.stories[0].id.clone();
        draft.apply(Edit::Accept { id: id.clone() })?;
        let selection = editor.select(&draft, Choice::All)?;
        let file = &editor.book().sha256;
        let key = story_key(file, &id)?;
        let tap = |block| tap(file, block);
        let mut group_one = introduction("Marsh", LANTERN_QUOTE);
        group_one["characters"][1] = introduction("Quinn", BRIDGE_QUOTE)["characters"][0].clone();
        group_one["characters"][1]["ref"] = json!("new2");
        let ordinary = json!({"characters": [
            {"ref": "new1", "name": common::epub::name(name, None, None, None, None), "aliases": [], "evidence": ending},
            {"ref": "new2", "name": common::epub::name("Ada Marsh", Some("Ada"), Some("Marsh"), None, None),
                "aliases": [], "evidence": LANTERN_QUOTE}
        ], "relations": [{"from": "new1", "to": "new2", "kind": "friend", "note": format!("{name} was her friend"),
            "evidence": LANTERN_QUOTE}]});
        let replies = [
            ordinary,
            json!({}),
            group_one,
            json!({"relations": [{"from": "c1", "to": "c2", "kind": "friend", "note": "They were friends.",
                "evidence": FRIEND_QUOTE}]}),
            json!({}),
            json!({"overturned": [{"from": "c1", "to": "c2", "kind": "friend", "note": "They were never friends.",
                "evidence": REVERSAL_QUOTE}]}),
        ];
        let replay = RecordingReplay::new(&replies, || {});
        let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
        let mut db = common::db();
        let progress = RefCell::new(Vec::new());
        let mut group_ranges = Vec::new();
        let result = extract_selection_with_groups(
            &mut db,
            &selection,
            &replay,
            &options,
            &mut |event| match event {
                Progress::Chapter { id: story, chapter } => {
                    assert_eq!(story, id);
                    assert_eq!(
                        (chapter.number, chapter.toc_entry, chapter.cost_usd, chapter.seconds),
                        (1, 1, Some(0.25), 2.5)
                    );
                    progress.borrow_mut().push("chapter");
                }
                Progress::Completed { id: story } => {
                    assert_eq!(story, id);
                    progress.borrow_mut().push("completed");
                }
                Progress::Skipped { .. } => panic!("unexpected skip"),
            },
            &mut |group| {
                assert_eq!(group.id, id);
                assert_eq!(group.number as usize, group_ranges.len() + 1);
                assert_eq!((group.seconds, group.cost_usd, group.rejected), (2.5, Some(0.25), 0));
                assert_eq!(group.kept, if group.number == 1 { 3 } else { 1 });
                group_ranges.push(group.blocks);
                progress.borrow_mut().push("group");
            },
        )?;
        assert_eq!(result.ready, [id.as_str()]);
        assert_eq!(group_ranges, [0..10, 10..20]);
        assert_eq!(progress.into_inner(), ["chapter", "group", "group", "completed"]);
        let calls = replay.calls.into_inner().unwrap();
        assert_eq!(calls.len(), 6);
        assert!(calls[..2].iter().all(|prompt| prompt.contains(ending)));
        assert!(calls[2..].iter().all(|prompt| !prompt.contains(ending)));

        let log = read_book(&db, &key)?;
        assert_eq!(log.chapters.len(), 1);
        assert_eq!(log.chapters[0].cost_usd, Some(0.25));
        assert_eq!(read_events(&db, &key, None)?, log.events);
        assert_eq!(log.events.len(), 3);
        let finished = fold_series(std::slice::from_ref(&log), Some(1), &[]);
        assert_eq!(characters_named(&finished, name).len(), 1);
        assert_eq!(finished.relations[0].facts[0].quote, LANTERN_QUOTE);
        assert!(finished.relations[0].facts[0].note.contains(name));
        assert!(finished.characters.iter().all(|character| !character.key.id.starts_with("p:")));

        let mut wrapper = common::db();
        let replay = RecordingReplay::new(&replies, || {});
        assert_eq!(extract_selection(&mut wrapper, &selection, &replay, &options, &mut |_| {})?, result);
        assert_eq!(replay.calls.into_inner().unwrap(), calls);
        assert_eq!(read_book(&wrapper, &key)?, log);

        let series = Series {
            name: "coast".into(),
            title: "Coast".into(),
            orders: vec![Order { name: "published".into(), books: vec![key.clone()] }],
        };
        put_series(&mut db, &series)?;
        let collection_path = dir.path().join(format!("{file}-collection.db"));
        let series_path = dir.path().join(format!("{file}-series.db"));
        export_collection(&db, file, &collection_path)?;
        export_series(&db, &series.name, &series_path)?;
        let mut collection = common::db();
        let mut series_db = common::db();
        import_collection(&mut collection, &collection_path, file)?;
        assert_eq!(import_series(&mut series_db, &series_path)?, series);

        let mut casts = Vec::new();
        for block in 0..21 {
            assert_eq!(story_at(&db, &tap(block))?.unwrap().finished, 0);
            let early_cast = cast_at_block(&db, &tap(block), &Scope::Book)?.unwrap();
            assert!(characters_named(&early_cast, "Secret heir").is_empty());
            if block < 10 {
                assert!(early_cast.characters.is_empty());
                assert!(early_cast.relations.is_empty());
            } else {
                assert_eq!(early_cast.characters.len(), 2);
                assert_eq!(characters_named(&early_cast, "Ada Marsh").len(), 1);
                assert!(early_cast.characters.iter().all(|character| character.key.id.starts_with("p:")
                    && character.first.chapter == 1
                    && character.last.chapter == 1));
                assert_eq!(early_cast.characters[0].aliases[0].text, "Ada");
                assert_eq!(early_cast.relations[0].facts[0].overturned.is_some(), block >= 20);
            }
            for imported in [&wrapper, &collection, &series_db] {
                assert_eq!(cast_at_block(imported, &tap(block), &Scope::Book)?.unwrap(), early_cast);
            }
            let scope = Scope::Series { series: series.name.clone(), order: None };
            assert_eq!(cast_at_block(&series_db, &tap(block), &scope)?, cast_at_block(&db, &tap(block), &scope)?);
            casts.push(omit_story_key(early_cast));
        }
        assert!(cast_at_block(&db, &tap(9), &Scope::Book)?.unwrap().characters.is_empty());
        let evidence = (calls[2..].to_vec(), casts);
        if let Some(prior) = prior.replace(evidence.clone()) {
            assert_eq!(evidence, prior);
        }
    }
    Ok(())
}

#[test]
fn description_context_ignores_completion() -> haiyaku::Result<()> {
    const INTRO: &str = "Ada met her guide.";
    let dir = TempDir::new()?;
    let mut prior = None;
    for (ending, name) in [("Bea arrived at dusk.", "Bea"), ("Inez arrived at dawn.", "Inez")] {
        let entries = r##"<li><a href="../plays.xhtml#guides">The guides</a></li>"##;
        let filler = "<p>The wind blows.</p>".repeat(18);
        let body = format!(r#"<h2 id="guides">The guides</h2><p>{INTRO}</p>{filler}<p>{ending}</p>"#);
        let editor = Editor::open(&outlined_book(dir.path(), "guides.epub", entries, &body))?;
        let mut draft = editor.propose();
        let id = draft.stories[0].id.clone();
        draft.apply(Edit::Accept { id: id.clone() })?;
        let selection = editor.select(&draft, Choice::All)?;
        let file = &editor.book().sha256;
        let key = story_key(file, &id)?;

        let ordinary = json!({"characters": [
            {"ref": "new1", "name": common::epub::name(name, Some(name), None, None, None),
                "aliases": [], "evidence": ending}
        ]});
        let group_one = json!({"characters": [
            {"ref": "new1", "name": common::epub::name("Ada", Some("Ada"), None, None, None),
                "aliases": [], "evidence": INTRO},
            {"ref": "new2", "name": common::epub::name("her guide", None, None, None, None),
                "aliases": [], "evidence": INTRO}
        ]});
        let replies = [ordinary, json!({}), group_one, json!({}), json!({}), json!({})];
        let backend = RecordingReplay::new(&replies, || {});
        let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
        let mut db = common::db();
        extract_selection(&mut db, &selection, &backend, &options, &mut |_| {})?;

        let calls = backend.calls.into_inner().unwrap();
        assert_eq!(calls.len(), 6);
        assert!(calls[4].contains("\nEarlier descriptions (ref | other refs recorded in the same block):\nc2 | c1\n"));
        assert!(calls[4].contains("Unnamed characters first recorded in the preceding group: c2\n"));
        for (index, request) in calls.iter().enumerate() {
            assert_eq!(request.contains("Earlier descriptions"), index == 4, "request {index}");
            assert_eq!(request.contains("Unnamed characters first recorded"), index == 4, "request {index}");
            assert_eq!(request.contains(ending), index < 2, "request {index}");
        }

        let log = read_book(&db, &key)?;
        let finished = fold_series(std::slice::from_ref(&log), Some(1), &[]);
        assert_eq!(finished.characters.len(), 1);
        assert_eq!(finished.characters[0].name.text, name);
        let mut casts = Vec::new();
        for (block, size) in [(9, 0), (10, 2), (20, 2)] {
            let cast = cast_at_block(&db, &tap(file, block), &Scope::Book)?.unwrap();
            assert_eq!(cast.characters.len(), size, "tap at {block}");
            casts.push(omit_story_key(cast));
        }
        let evidence = (calls[2..].to_vec(), casts);
        if let Some(prior) = &prior {
            assert_eq!(&evidence, prior);
        } else {
            prior = Some(evidence);
        }
    }
    Ok(())
}

#[test]
fn first_personal_label_survives_a_fuller_name_in_the_same_or_a_later_group() -> haiyaku::Result<()> {
    for same_group in [false, true] {
        check_first_personal_label_group(same_group)?;
    }
    Ok(())
}

fn check_first_personal_label_group(same_group: bool) -> haiyaku::Result<()> {
    const FIRST: &str = "Mrs Alder carried a lantern.";
    const SECOND: &str = "Mrs Alder stopped at the cottage.";
    const THIRD: &str = "She gave her name as Ada Finch.";
    let second = if same_group { format!("{SECOND} {THIRD}") } else { SECOND.to_owned() };
    let dir = TempDir::new()?;
    let entries = r##"<li><a href="../plays.xhtml#lantern">The lantern</a></li>"##;
    let filler = "<p>The wind blows.</p>";
    let body = format!(
        r#"<h2 id="lantern">The lantern</h2><p>{FIRST}</p>{}<p>{second}</p>{}<p>{THIRD}</p>{}<p>Alder waited.</p>"#,
        filler.repeat(8),
        filler.repeat(9),
        filler.repeat(9),
    );
    let editor = Editor::open(&outlined_book(dir.path(), "alder.epub", entries, &body))?;
    let mut draft = editor.propose();
    draft.apply(Edit::Accept { id: draft.stories[0].id.clone() })?;
    let selection = editor.select(&draft, Choice::All)?;
    let file = &editor.book().sha256;
    let unlabelled = common::epub::name("Mrs Alder", None, None, Some("Mrs"), Some("female"));
    let labelled = common::epub::name("Mrs Alder", None, Some("Alder"), None, None);
    let group_one = json!({"characters": [
        {"ref": "new1", "name": unlabelled, "aliases": [], "evidence": FIRST}
    ]});
    let fuller = common::epub::name("Ada Finch", Some("Ada"), Some("Finch"), None, None);
    let group_two = if same_group {
        json!({"characters": [
            {"ref": "c1", "name": fuller, "aliases": [labelled, labelled], "evidence": SECOND}
        ]})
    } else {
        json!({"characters": [
            {"ref": "c1", "name": labelled, "aliases": [], "evidence": SECOND}
        ]})
    };
    let group_three = json!({"characters": [
        {"ref": "c1", "name": fuller, "aliases": [], "evidence": THIRD}
    ]});
    let replies = [json!({}), json!({}), group_one, json!({}), group_two, json!({}), group_three, json!({})];
    let mut db = common::db();
    let options = BatchOptions { cache: Some(dir.path()), extracted_at: AT, replace: false };
    let backend = RecordingReplay::new(&replies, || {});
    extract_selection(&mut db, &selection, &backend, &options, &mut |_| {})?;
    assert_eq!(backend.calls.into_inner().unwrap().len(), 8);

    let before = cast_at_block(&db, &tap(file, 19), &Scope::Book)?.unwrap();
    assert_eq!(before.characters.len(), 1);
    assert_eq!(before.characters[0].name.text, "Mrs Alder");
    assert_eq!(characters_named_at(&before, "Alder waited.", 0), TapMatches::None);

    let second_display = if same_group { "Ada Finch" } else { "Mrs Alder" };
    for (block, display) in [(20, second_display), (30, "Ada Finch")] {
        let after = cast_at_block(&db, &tap(file, block), &Scope::Book)?.unwrap();
        assert_eq!(after.characters.len(), 1);
        assert_eq!(after.characters[0].name.text, display);
        assert_eq!(after.characters[0].aliases.len(), usize::from(display == "Ada Finch"));
        let TapMatches::Possible(matches) = characters_named_at(&after, "Alder waited.", 0) else {
            panic!("Alder should be a possible surname match at block {block}");
        };
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].mention.part, NamePart::Surname);
        assert_eq!(matches[0].mention.character.key, before.characters[0].key);
    }

    let cached = RecordingReplay::new(&[], || {});
    extract_selection(&mut db, &selection, &cached, &BatchOptions { replace: true, ..options }, &mut |_| {})?;
    assert!(cached.calls.into_inner().unwrap().is_empty());
    let replaced = cast_at_block(&db, &tap(file, 19), &Scope::Book)?.unwrap();
    assert_eq!(replaced, before);
    assert_eq!(characters_named_at(&replaced, "Alder waited.", 0), TapMatches::None);
    Ok(())
}

#[test]
fn recent_descriptions_at_the_boundary() -> haiyaku::Result<()> {
    const COURIER: &str = "The courier knocked twice.";
    const NELL: &str = "Nell left before sunrise.";
    const NAME: &str = "The courier gave her name as Nell.";
    const SECOND_COURIER: &str = "A second courier named Nell arrived.";
    const JOIN: &str = "The courier was Nell all along.";

    let courier = [("p:c1", "The courier")];
    let both = [("p:c1", "The courier"), ("p:c2", "Nell")];
    let nell = common::epub::name("Nell", Some("Nell"), None, None, None);
    let cases = [
        (
            NAME,
            json!({"characters": [{"ref": "c1", "name": nell, "aliases": [], "evidence": NAME}]}),
            courier.as_slice(),
            [("p:c1", "Nell")].as_slice(),
            0,
        ),
        (
            SECOND_COURIER,
            json!({"characters": [{"ref": "new1", "name": nell, "aliases": [], "evidence": SECOND_COURIER}]}),
            courier.as_slice(),
            both.as_slice(),
            0,
        ),
        (JOIN, json!({"same_as": [{"ref": "c2", "other": "c1", "evidence": JOIN}]}), &both, &[("p:c2", "Nell")], 0),
        (JOIN, json!({"same_as": [{"ref": "c2", "other": "c1", "evidence": COURIER}]}), &both, &both, 1),
    ];

    let dir = TempDir::new()?;
    for (current, choice, original, expected, rejected) in cases {
        let entries = r##"<li><a href="../plays.xhtml#courier">The courier</a></li>"##;
        let filler = "<p>The wind blows.</p>";
        let first = if current == JOIN { NELL } else { "The wind blows." };
        let body = format!(
            r#"<h2 id="courier">The courier</h2><p>{first}</p>{}<p>{COURIER}</p><p>{current}</p>{}<p>The door closed.</p>"#,
            filler.repeat(7),
            filler.repeat(9),
        );
        let editor = Editor::open(&outlined_book(dir.path(), "courier.epub", entries, &body))?;
        let mut draft = editor.propose();
        draft.apply(Edit::Accept { id: draft.stories[0].id.clone() })?;
        let selection = editor.select(&draft, Choice::All)?;
        let file = &editor.book().sha256;

        let mut introductions = vec![json!({
            "ref": "new1", "name": common::epub::name("The courier", None, None, None, None),
            "aliases": [], "evidence": COURIER,
        })];
        if current == JOIN {
            introductions.push(json!({"ref": "new2", "name": nell, "aliases": [], "evidence": NELL}));
        }
        let replies = [json!({}), json!({}), json!({"characters": introductions}), json!({}), choice, json!({})];
        let backend = RecordingReplay::new(&replies, || {});
        let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
        let mut db = common::db();
        let mut rejections = Vec::new();
        extract_selection_with_groups(&mut db, &selection, &backend, &options, &mut |_| {}, &mut |group| {
            rejections.push(group.rejected);
        })?;
        assert_eq!(rejections, [0, rejected]);

        let calls = backend.calls.into_inner().unwrap();
        assert_eq!(calls.len(), 6);
        assert!(calls[4].contains("Unnamed characters first recorded in the preceding group: c1\n"));
        for (index, request) in calls.iter().enumerate() {
            assert_eq!(request.contains("Unnamed characters first recorded"), index == 4, "request {index}");
        }

        let cast = |block| cast_at_block(&db, &tap(file, block), &Scope::Book).map(Option::unwrap);
        let mut earlier = Vec::new();
        for block in [10, 19] {
            let cast = cast(block)?;
            let mut before = Vec::new();
            for character in &cast.characters {
                assert!(character.merged.is_empty(), "tap at {block}");
                before.push((character.key.id.as_str(), character.name.text.as_str()));
            }
            before.sort_unstable();
            assert_eq!(before, original, "tap at {block}");
            earlier.push(cast);
        }

        let later = cast(20)?;
        let mut after: Vec<_> = later
            .characters
            .iter()
            .map(|character| (character.key.id.as_str(), character.name.text.as_str()))
            .collect();
        after.sort_unstable();
        assert_eq!(after, expected);
        if current == JOIN && rejected == 0 {
            let survivor = &later.characters[0];
            assert_eq!(survivor.merged.len(), 1);
            assert_eq!(survivor.merged[0].id, "p:c1");
        } else {
            assert!(later.characters.iter().all(|character| character.merged.is_empty()));
        }
        for (block, before) in [10, 19].into_iter().zip(earlier) {
            assert_eq!(cast(block)?, before);
        }
    }
    Ok(())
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
fn provisional_failure_leaves_story_intact() -> haiyaku::Result<()> {
    for (successful_calls, pass) in [(4, "first call"), (5, "reveal call")] {
        let dir = TempDir::new()?;
        let editor = Editor::open(&two_long_stories(dir.path()))?;
        let mut draft = editor.propose();
        let first = draft.stories[0].id.clone();
        let second = draft.stories[1].id.clone();
        for id in [&first, &second] {
            draft.apply(Edit::Accept { id: id.clone() })?;
        }
        let all = editor.select(&draft, Choice::All)?;
        let one = editor.select(&draft, Choice::One(second.clone()))?;
        let file = &editor.book().sha256;
        let first_key = story_key(file, &first)?;
        let key = story_key(file, &second)?;
        let mut db = common::db();
        let options = BatchOptions { cache: Some(dir.path()), extracted_at: AT, replace: false };
        let mut replies = vec![json!({}); 6 + successful_calls];
        replies[6] = introduction("Marsh", LANTERN_QUOTE);
        replies[8] = introduction("Quinn", BRIDGE_QUOTE);
        let backend = RecordingReplay::new(&replies, || {});
        let mut completed = Vec::new();
        let failed = extract_selection(&mut db, &all, &backend, &options, &mut |event| {
            if let Progress::Completed { id } = event {
                completed.push(id.to_owned());
            }
        });
        let failed = failed.unwrap_err().to_string();
        assert!(failed.contains(&format!("story {second:?}, group 2 (blocks 10..20), {pass}")), "{failed}");
        assert_eq!(backend.calls.into_inner().unwrap().len(), 6 + successful_calls + 2);
        assert_eq!(completed, [first.as_str()]);
        assert!(read_book(&db, &key).is_err());
        assert!(cast_at_block(&db, &tap(file, 41), &Scope::Book)?.is_none());
        assert_eq!(read_layout(&db, file)?.len(), 1);
        let first_log = read_book(&db, &first_key)?;

        let cache = dir.path().join(&key);
        let ordinary_rejected = cache.join("rejected/001.json");
        let group_rejected = cache.join("provisional/v1-10/1/rejected/001.json");
        assert!(std::fs::read_to_string(&ordinary_rejected)?.contains("Ungrounded evidence for Marsh."));
        assert!(std::fs::read_to_string(&group_rejected)?.contains("Ungrounded evidence for Quinn."));

        let backend = RecordingReplay::new(&vec![json!({}); 6 - successful_calls], || {});
        let result = extract_selection(&mut db, &all, &backend, &options, &mut |_| {})?;
        assert_eq!(backend.calls.into_inner().unwrap().len(), 6 - successful_calls);
        assert_eq!(result.skipped, [first.as_str()]);
        assert_eq!(result.ready, [second.as_str()]);
        assert_eq!(read_book(&db, &first_key)?, first_log);
        assert!(std::fs::read_to_string(ordinary_rejected)?.contains("Ungrounded evidence for Marsh."));
        assert!(std::fs::read_to_string(group_rejected)?.contains("Ungrounded evidence for Quinn."));
        let before_failed_replace = read_book(&db, &key)?;
        let tap = |block: u32| tap(file, 21 + block);
        let old_cast = cast_at_block(&db, &tap(20), &Scope::Book)?;
        assert_eq!(characters_named(old_cast.as_ref().unwrap(), "Ada Quinn").len(), 1);

        let mut replies = vec![json!({}); successful_calls];
        replies[0] = introduction("Quinn", BRIDGE_QUOTE);
        let backend = RecordingReplay::new(&replies, || {});
        let replace = BatchOptions { replace: true, cache: None, ..options };
        let failed = extract_selection(&mut db, &one, &backend, &replace, &mut |_| {}).unwrap_err().to_string();
        assert!(failed.contains(&format!("story {second:?}, group 2 (blocks 10..20), {pass}")), "{failed}");
        assert_eq!(read_book(&db, &key)?, before_failed_replace);
        assert_eq!(cast_at_block(&db, &tap(20), &Scope::Book)?, old_cast);

        // A legacy log without groups is skipped with either a cold or a warm cache.
        let mut legacy = common::db();
        let layout = read_layout(&db, file)?.into_iter().find(|layout| layout.id == second).unwrap();
        write_story(&mut legacy, &layout, &before_failed_replace, false)?;
        for cache in [None, options.cache] {
            let backend = RecordingReplay::new(&[], || {});
            let result =
                extract_selection(&mut legacy, &one, &backend, &BatchOptions { cache, ..options }, &mut |_| {})?;
            assert_eq!(result.skipped, [second.as_str()]);
            assert!(backend.calls.into_inner().unwrap().is_empty());
            assert!(cast_at_block(&legacy, &tap(20), &Scope::Book)?.unwrap().characters.is_empty());
        }
        let backend = RecordingReplay::new(&[], || {});
        let refresh = BatchOptions { replace: true, ..options };
        assert_eq!(extract_selection(&mut legacy, &one, &backend, &refresh, &mut |_| {})?.ready, [second.as_str()]);
        assert!(backend.calls.into_inner().unwrap().is_empty());
        assert_eq!(read_book(&legacy, &key)?, before_failed_replace);
        assert_eq!(cast_at_block(&legacy, &tap(20), &Scope::Book)?, old_cast);
    }
    Ok(())
}

#[test]
fn failing_final_group_write_rolls_back_the_story() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&single_chapter(dir.path(), 21))?;
    let mut draft = editor.propose();
    let id = draft.stories[0].id.clone();
    draft.apply(Edit::Accept { id: id.clone() })?;
    let selection = editor.select(&draft, Choice::All)?;
    let file = &editor.book().sha256;
    let key = story_key(file, &id)?;
    let mut replies = [(); 6].map(|()| json!({}));
    replies[0] = introduction("Marsh", LANTERN_QUOTE);
    replies[2] = introduction("Quinn", BRIDGE_QUOTE);

    for replace in [false, true] {
        let mut db = common::db();
        let options = BatchOptions { cache: None, extracted_at: AT, replace };
        let before = if replace {
            let mut old = [(); 6].map(|()| json!({}));
            old[0] = introduction("Quinn", BRIDGE_QUOTE);
            old[2] = introduction("Marsh", LANTERN_QUOTE);
            extract_selection(&mut db, &selection, &RecordingReplay::new(&old, || {}), &options, &mut |_| {})?;
            Some(read_book(&db, &key)?)
        } else {
            None
        };
        let cast_before = if replace { cast_at_block(&db, &tap(file, 20), &Scope::Book)? } else { None };
        let layout_before = read_layout(&db, file)?;
        db.execute_batch(
            "CREATE TRIGGER main.reject_final_group BEFORE INSERT ON main.haiyaku_provisional_group
             WHEN NEW.number = 2 BEGIN SELECT RAISE(ABORT, 'test final group failure'); END;",
        )?;
        let mut completed = false;
        let mut ranges = Vec::new();
        let error = extract_selection_with_groups(
            &mut db,
            &selection,
            &RecordingReplay::new(&replies, || {}),
            &options,
            &mut |event| completed |= matches!(event, Progress::Completed { .. }),
            &mut |group| ranges.push(group.blocks),
        )
        .unwrap_err();
        assert!(error.to_string().contains("test final group failure"), "{error}");
        assert_eq!(ranges, [0..10, 10..20]);
        assert!(!completed);
        if let Some(before) = before {
            assert_eq!(read_book(&db, &key)?, before);
            assert_eq!(cast_at_block(&db, &tap(file, 20), &Scope::Book)?, cast_before);
        } else {
            assert!(matches!(read_book(&db, &key), Err(haiyaku::Error::NotFound(_))));
            assert!(matches!(cast_at_block(&db, &tap(file, 20), &Scope::Book), Err(haiyaku::Error::NotFound(_))));
        }
        assert_eq!(read_layout(&db, file)?, layout_before);
    }
    Ok(())
}

#[test]
fn v3_batch_checks_later_provisional_work_before_any_calls() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&two_long_stories(dir.path()))?;
    let mut draft = editor.propose();
    let first = draft.stories[0].id.clone();
    let second = draft.stories[1].id.clone();
    for id in [&first, &second] {
        draft.apply(Edit::Accept { id: id.clone() })?;
    }
    draft.apply(Edit::InsertChapter {
        story: first.clone(),
        before: None,
        chapter: ChapterDraft {
            id: "night".into(),
            title: "Night".into(),
            start: Target::Block { path: "plays.xhtml".into(), block: 11 },
            decision: Decision::Kept,
        },
    })?;
    let all = editor.select(&draft, Choice::All)?;
    let mut conn = common::db();
    let remove_v4 = |conn: &Connection| {
        conn.execute_batch(
            "DROP TABLE main.haiyaku_provisional_event;
             DROP TABLE main.haiyaku_provisional_group;
             DROP TABLE main.haiyaku_provisional;
             UPDATE main.haiyaku_schema SET version = 3;",
        )
    };
    remove_v4(&conn)?;
    assert_eq!(all.preflight(&conn, false)?.ready, [first.as_str(), second.as_str()]);
    let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
    let backend = RecordingReplay::new(&[(); 10].map(|()| json!({})), || {});
    let result = extract_selection(&mut conn, &all, &backend, &options, &mut |_| {});
    let calls = backend.calls.into_inner().unwrap().len();
    assert_eq!(calls, 0, "{result:?}");
    assert!(matches!(result, Err(haiyaku::Error::Invalid(ref why)) if why.contains("store::migrate")), "{result:?}");
    assert!(read_layout(&conn, &editor.book().sha256)?.is_empty());

    let ordinary = editor.select(&draft, Choice::One(first.clone()))?;
    let backend = RecordingReplay::new(&[(); 4].map(|()| json!({})), || {});
    let report = extract_selection(&mut conn, &ordinary, &backend, &options, &mut |_| {})?;
    assert_eq!(report.ready, [first.as_str()]);
    assert_eq!(backend.calls.into_inner().unwrap().len(), 4);

    migrate(&conn)?;
    let backend = RecordingReplay::new(&[(); 6].map(|()| json!({})), || {});
    let report = extract_selection(&mut conn, &all, &backend, &options, &mut |_| {})?;
    assert_eq!(report.ready, [second.as_str()]);
    remove_v4(&conn)?;
    let backend = RecordingReplay::new(&[], || {});
    let report = extract_selection(&mut conn, &all, &backend, &options, &mut |_| {})?;
    assert_eq!(report.skipped, [first, second]);
    assert!(backend.calls.into_inner().unwrap().is_empty());
    Ok(())
}

#[test]
fn batch_skips_a_story_committed_by_another_connection_during_a_call() -> haiyaku::Result<()> {
    for compatible in [true, false] {
        let dir = TempDir::new()?;
        let editor = Editor::open(&two_long_stories(dir.path()))?;
        let mut draft = editor.propose();
        let first = draft.stories[0].id.clone();
        let second = draft.stories[1].id.clone();
        for id in [&first, &second] {
            draft.apply(Edit::Accept { id: id.clone() })?;
        }
        let all = editor.select(&draft, Choice::All)?;
        let mut competing_draft = draft.clone();
        if !compatible {
            competing_draft.apply(Edit::Rename { id: first.clone(), title: "Changed title".into() })?;
        }
        let one = editor.select(&competing_draft, Choice::One(first.clone()))?;
        let file = &editor.book().sha256;
        let first_key = story_key(file, &first)?;
        let second_key = story_key(file, &second)?;
        let path = dir.path().join("library.db");
        let mut conn = Connection::open(&path)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        migrate(&conn)?;
        let concurrent = Connection::open(&path)?;
        concurrent.pragma_update(None, "foreign_keys", true)?;
        let writer = Mutex::new(Some(concurrent));
        let saved = Mutex::new(None);
        let mut replies = [(); 12].map(|()| json!({}));
        replies[2] = introduction("Marsh", LANTERN_QUOTE);
        let calls = AtomicUsize::new(0);
        let replay = RecordingReplay::new(&replies, || {
            if calls.fetch_add(1, Ordering::Relaxed) == 5 {
                let mut writer = writer.lock().unwrap().take().unwrap();
                let options = BatchOptions { cache: None, extracted_at: "2026-12-28T00:00:01Z", replace: false };
                let mut replies = [(); 6].map(|()| json!({}));
                replies[2] = introduction("Quinn", BRIDGE_QUOTE);
                let replies = Replay::new(replies.map(|reply| reply.to_string()).into());
                extract_selection(&mut writer, &one, &replies, &options, &mut |_| {}).unwrap();
                *saved.lock().unwrap() = Some((
                    read_book(&writer, &first_key).unwrap(),
                    cast_at_block(&writer, &tap(file, 20), &Scope::Book).unwrap().unwrap(),
                ));
            }
        });

        let options = BatchOptions { cache: None, extracted_at: AT, replace: false };
        let mut finished = Vec::new();
        let result = extract_selection(&mut conn, &all, &replay, &options, &mut |progress| match progress {
            Progress::Completed { id } => finished.push((id.to_owned(), "completed")),
            Progress::Skipped { id } => finished.push((id.to_owned(), "skipped")),
            Progress::Chapter { .. } => {}
        });
        if compatible {
            let report = result?;
            assert_eq!(report.skipped, [first.as_str()]);
            assert_eq!(report.ready, [second.as_str()]);
            assert_eq!(finished, [(first.clone(), "skipped"), (second, "completed")]);
            assert_eq!(read_book(&conn, &second_key)?.book.extracted_at, AT);
            assert_eq!(calls.load(Ordering::Relaxed), 12);
        } else {
            assert!(result.unwrap_err().to_string().contains(&first));
            assert!(finished.is_empty());
            assert!(read_book(&conn, &second_key).is_err());
            assert_eq!(calls.load(Ordering::Relaxed), 6);
        }
        let (winner_log, winner_cast) = saved.into_inner().unwrap().expect("writer ran on the final group pass");
        assert_eq!(read_book(&conn, &first_key)?, winner_log);
        assert_eq!(cast_at_block(&conn, &tap(file, 20), &Scope::Book)?.unwrap(), winner_cast);
        assert_eq!(winner_cast.characters.len(), 1);
        assert_eq!(winner_cast.characters[0].name.text, "Ada Quinn");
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

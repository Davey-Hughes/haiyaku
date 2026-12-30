#![cfg(feature = "collections")]

mod common;

use common::collection::{
    outlined_book, plays, plays_with_both_tables, plays_with_broken_markers, plays_with_nav,
    plays_with_unlinked_groups, plays_with_unresolvable_ncx, plays_without_toc,
};
use haiyaku::book::{Book, IndexedBook};
use haiyaku::collections::{
    Boundary, ChapterDraft, Choice, Decision, Edit, Editor, Excluded, IssueKind, Story, Target,
};
use haiyaku::log::Position;
use haiyaku::store::{read_book, write_book, write_story};
use tempfile::TempDir;

#[test]
fn preflight_is_read_only() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island = draft.stories[0].id.clone();
    let port = draft.stories[1].id.clone();
    draft.apply(Edit::Accept { id: port.clone() })?;
    let file = &editor.book().sha256;
    let (layout, mut log) = common::stories::story(file, &island, &[1, 3], 5);
    log.book.title = draft.stories[0].title.clone();
    for (row, chapter) in log.chapters.iter_mut().zip(&draft.stories[0].chapters) {
        row.title = chapter.title.clone();
    }
    let mut conn = common::db();
    write_story(&mut conn, &layout, &log, false)?;
    // Preflight neither writes nor consults shadow tables.
    conn.execute_batch(
        "CREATE TEMP TABLE haiyaku_collection (wrong);
         CREATE TEMP TABLE haiyaku_book (wrong);
         CREATE TEMP TABLE haiyaku_chapter (wrong);
         PRAGMA query_only = ON;",
    )?;
    let report = editor.select(&draft, Choice::All)?.preflight(&conn, false)?;
    assert_eq!(report.ready, [port.as_str()]);
    assert_eq!(report.skipped, [island.as_str()]);
    assert!(report.conflicts.is_empty());

    for chapter_title in [false, true] {
        let mut renamed = draft.clone();
        if chapter_title {
            renamed.stories[0].chapters[1].title = "Second Dawn".into();
        } else {
            renamed.stories[0].title = "East Island".into();
        }
        let report = editor.select(&renamed, Choice::One(port.clone()))?.preflight(&conn, false)?;
        assert_eq!(report.unselected_title_changes, [island.as_str()]);
        assert!(report.conflicts.is_empty());
        let all = editor.select(&renamed, Choice::All)?;
        assert_eq!(all.preflight(&conn, false)?.conflicts[0].id, island);
        assert_eq!(all.preflight(&conn, true)?.ready, [island.as_str(), port.as_str()]);
    }
    let mut omitted = draft.clone();
    omitted.stories.remove(0);
    let mut excluded = draft.clone();
    excluded.stories[0].decision = Decision::Excluded;
    let mut moved = draft.clone();
    moved.stories[0].end = play_block(4);
    let mut moved_chapter = draft.clone();
    moved_chapter.stories[0].chapters[1].start = play_block(4);
    let mut overlapping_story = draft.clone();
    overlapping_story.stories.insert(
        1,
        Story {
            id: "new-story".into(),
            title: "New Story".into(),
            start: play_block(3),
            end: play_block(5),
            chapters: vec![ChapterDraft {
                id: "new-chapter".into(),
                title: "New Chapter".into(),
                start: play_block(3),
                decision: Decision::Pending,
            }],
            decision: Decision::Pending,
        },
    );
    let mut overlapping_gap = draft.clone();
    overlapping_gap.excluded.push(Excluded {
        id: "new-gap".into(),
        title: "Intermission".into(),
        start: play_block(4),
        end: play_block(5),
        decision: Decision::Excluded,
    });
    for changed in [omitted, excluded, moved, moved_chapter, overlapping_story, overlapping_gap] {
        let report = editor.select(&changed, Choice::One(port.clone()))?.preflight(&conn, true)?;
        assert!(report.conflicts.iter().any(|conflict| conflict.id == island));
    }
    assert_eq!(read_book(&conn, &log.book.sha256)?, log);

    let mut standalone = common::db();
    let mut whole = common::keeper();
    whole.book.sha256.clone_from(file);
    write_book(&mut standalone, &whole)?;
    let report = editor.select(&draft, Choice::All)?.preflight(&standalone, true)?;
    assert!(!report.conflicts.is_empty());
    assert_eq!(read_book(&standalone, file)?, whole);
    Ok(())
}

#[test]
fn edits_are_atomic() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let original_id = draft.stories[0].id.clone();
    let port = draft.stories[1].clone();
    let first = draft.stories[0].chapters[0].clone();
    let second = draft.stories[0].chapters[1].clone();
    draft.apply(Edit::Rename { id: second.id.clone(), title: "Second Dawn".into() })?;
    assert_eq!(draft.stories[0].chapters[0], first);
    assert_eq!(draft.stories[0].chapters[1].title, "Second Dawn");

    let before_rejected_edit = draft.clone();
    assert!(draft.apply(Edit::Join { first: first.id.clone(), second: "absent".into() }).is_err());
    assert_eq!(draft, before_rejected_edit);

    let second_story = "east-island".to_owned();
    draft.apply(Edit::SplitStory {
        id: original_id.clone(),
        at_chapter: second.id.clone(),
        new_id: second_story.clone(),
        title: "East Island".into(),
    })?;
    assert_eq!(draft.stories[1].chapters[0].id, second.id);
    assert!(draft.apply(Edit::Join { first: original_id.clone(), second: port.id.clone() }).is_err());
    draft.apply(Edit::Join { first: original_id.clone(), second: second_story })?;
    let joined = &draft.stories[0];
    assert_eq!(joined.id, original_id);
    assert_eq!(joined.chapters[1].id, second.id);
    assert_eq!(draft.stories[1], port);

    let new_chapter = "interlude".to_owned();
    draft.apply(Edit::SplitChapter {
        id: first.id.clone(),
        new_id: new_chapter.clone(),
        title: "Interlude".into(),
        at: play_block(2),
    })?;
    assert_eq!(draft.stories[0].chapters[1].id, new_chapter);
    draft.apply(Edit::Join { first: first.id.clone(), second: new_chapter.clone() })?;
    assert_eq!(draft.stories[0].chapters[0], first);
    draft.apply(Edit::InsertChapter {
        story: original_id.clone(),
        before: Some(second.id.clone()),
        chapter: ChapterDraft {
            id: new_chapter.clone(),
            title: "Interlude".into(),
            start: Target::Missing,
            decision: Decision::Pending,
        },
    })?;
    draft.apply(Edit::MoveBoundary { id: new_chapter.clone(), boundary: Boundary::Start, target: play_block(2) })?;
    draft.apply(Edit::Reorder { id: second.id.clone(), before: Some(new_chapter.clone()) })?;
    assert_eq!(draft.stories[0].chapters[1].id, second.id);
    draft.apply(Edit::Remove { id: new_chapter })?;
    draft.apply(Edit::Accept { id: port.id.clone() })?;
    assert_eq!(draft.stories[1].decision, Decision::Kept);
    draft.apply(Edit::Exclude { id: port.id.clone() })?;
    assert_eq!(draft.stories[1].decision, Decision::Excluded);
    assert_eq!(draft.stories[0].chapters[1].id, second.id);
    draft.apply(Edit::Remove { id: port.id.clone() })?;
    assert_eq!(draft.stories.len(), 1);
    draft.apply(Edit::InsertStory { before: None, story: port.clone() })?;
    draft.apply(Edit::Reorder { id: port.id.clone(), before: Some(original_id) })?;
    assert_eq!(draft.stories[0], port);
    assert_eq!(draft.stories[1].chapters[1].id, second.id);
    Ok(())
}

#[test]
fn selection_checks_the_whole_batch() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island_id = draft.stories[0].id.clone();
    let port_id = draft.stories[1].id.clone();
    assert!(editor.select(&draft, Choice::One(island_id)).is_ok());
    assert!(editor.select(&draft, Choice::All).is_err());
    let island_id = draft.stories[0].id.clone();
    let selection = editor.select(&draft, Choice::One(island_id.clone()))?;
    let [island] = selection.stories() else { panic!("expected only Island") };
    assert_eq!(selection.estimated_calls(&island_id), Some(4));
    assert_eq!(island.chapters[1].range.start, Position { document: 0, block: 3 });
    assert_eq!(island.chapters[1].range.end, Position { document: 0, block: 5 });
    assert!(island.chapters.iter().all(|chapter| chapter.characters > 0));
    assert_eq!(selection.proposals().len(), 2);
    let report = editor.check(&draft);
    assert_eq!(report.estimated_calls, 4);
    assert_eq!(report.outline, editor.entries());
    assert!(report.gaps.iter().any(|gap| {
        gap.decision == Decision::Excluded
            && gap.range.start == Position { document: 0, block: 5 }
            && gap.range.end == Position { document: 0, block: 6 }
    }));
    assert!(editor.select(&draft, Choice::One("absent".into())).is_err());

    draft.apply(Edit::Accept { id: port_id })?;
    assert_eq!(editor.select(&draft, Choice::All)?.stories().len(), 2);
    let before = draft.clone();
    let chapter_id = draft.stories[0].chapters[1].id.clone();
    for bad_target in [Target::Missing, Target::Anchor("plays.xhtml#absent".into()), play_block(10), play_block(1)] {
        let mut bad = before.clone();
        bad.issues.clear();
        bad.apply(Edit::MoveBoundary { id: chapter_id.clone(), boundary: Boundary::Start, target: bad_target })?;
        assert!(editor.select(&bad, Choice::All).is_err());
    }

    // Excluding a bounded chapter must not enlarge its neighbour's selected text.
    let mut gapped = before.clone();
    gapped.apply(Edit::Exclude { id: chapter_id.clone() })?;
    assert!(editor.select(&gapped, Choice::All).is_err());
    gapped.stories[0].end = play_block(3);
    assert_eq!(editor.select(&gapped, Choice::One(island_id.clone()))?.stories()[0].chapters.len(), 1);
    draft.stories[0].chapters[0].start = play_block(2);
    assert!(editor.select(&draft, Choice::All).is_err());
    assert_eq!(island.chapters[0].range.start, Position { document: 0, block: 1 });

    for (start, end) in [
        (Target::Missing, Target::BookEnd),
        (play_block(4), play_block(5)),
        (play_block(8), play_block(7)),
        (play_block(7), play_block(7)),
    ] {
        let mut bad = before.clone();
        bad.stories[1].start = start;
        bad.stories[1].end = end;
        assert!(editor.select(&bad, Choice::All).is_err());
    }
    let mut unknown = before.clone();
    unknown.stories[1].start = Target::Missing;
    assert!(editor.select(&unknown, Choice::One(island_id.clone())).is_err());
    unknown.stories[1].start = play_block(6);
    unknown.stories[1].end = Target::Missing;
    assert!(editor.select(&unknown, Choice::One(island_id.clone())).is_ok());
    assert!(editor.select(&unknown, Choice::All).is_err());
    unknown.stories[1].start = Target::Missing;
    unknown.stories[1].decision = Decision::Excluded;
    assert!(editor.select(&unknown, Choice::One(island_id.clone())).is_ok());

    let mut duplicate = before.clone();
    duplicate.stories[1].chapters[0].id = chapter_id;
    assert!(editor.select(&duplicate, Choice::One(island_id)).is_err());
    let mut missing_id = before.clone();
    missing_id.stories[0].chapters[0].id.clear();
    assert!(editor.select(&missing_id, Choice::All).is_err());
    for bad in [
        haiyaku::collections::Draft { format: 2, ..before.clone() },
        haiyaku::collections::Draft { block_version: 2, ..before.clone() },
        haiyaku::collections::Draft { sha256: "another file".into(), ..before },
    ] {
        assert_eq!(editor.check(&bad).estimated_calls, 0);
        assert!(editor.select(&bad, Choice::All).is_err());
    }
    Ok(())
}

#[test]
fn estimates_count_kept_story_blocks() -> haiyaku::Result<()> {
    use common::collection::{single_chapter, split_chapter};

    let dir = TempDir::new()?;
    let cases = [(1, 2), (9, 2), (10, 2), (11, 4), (19, 4), (20, 4), (21, 6), (264, 54)];
    for (blocks, total) in cases {
        let editor = Editor::open(&single_chapter(dir.path(), blocks))?;
        let mut draft = editor.propose();
        let id = draft.stories[0].id.clone();
        draft.apply(Edit::Accept { id: id.clone() })?;
        let selection = editor.select(&draft, Choice::One(id.clone()))?;
        let report = editor.check(&draft);
        assert_eq!(selection.estimated_calls(&id), Some(total), "{blocks} blocks");
        assert_eq!(selection.estimated_calls("missing"), None);
        assert_eq!(report.estimated_calls, total);
        assert_eq!(report.provisional_calls(), total - 2);
    }

    let editor = Editor::open(&split_chapter(dir.path(), 4))?;
    let mut draft = editor.propose();
    let id = draft.stories[1].id.clone();
    draft.apply(Edit::Exclude { id: draft.stories[0].id.clone() })?;
    draft.apply(Edit::Accept { id: id.clone() })?;
    assert_eq!(editor.book().documents.iter().map(|doc| doc.blocks.len()).collect::<Vec<_>>(), [7, 0, 4]);
    assert_eq!(editor.select(&draft, Choice::All)?.estimated_calls(&id), Some(2));
    assert_eq!(editor.check(&draft).estimated_calls, 2);

    let path = outlined_book(
        dir.path(),
        "long.epub",
        r##"<li><a href="../plays.xhtml#first">Fog</a><ol><li><a href="../plays.xhtml#first">Dawn</a></li>
        <li><a href="../plays.xhtml#second">Night</a></li></ol></li><li><a href="../plays.xhtml#last">Bridge</a></li>"##,
        &format!(
            r#"<h2 id="first">Dawn</h2>{text}<h2 id="second">Night</h2>{text}<h2 id="last">Bridge</h2>{text}"#,
            text = "<p>The fog rolls in.</p>".repeat(21)
        ),
    );
    let editor = Editor::open(&path)?;
    let mut draft = editor.propose();
    let id = draft.stories[0].id.clone();
    let pending = draft.stories[1].id.clone();
    draft.apply(Edit::Accept { id: id.clone() })?;
    let selection = editor.select(&draft, Choice::One(id.clone()))?;
    assert_eq!(selection.estimated_calls(&id), Some(4));
    assert_eq!(selection.estimated_calls(&pending), None);
    let report = editor.check(&draft);
    assert_eq!(report.estimated_calls, 4);
    assert_eq!(report.provisional_calls(), 0);
    Ok(())
}

#[test]
fn fixing_a_broken_scene_replaces_stale_diagnostics() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "corrected-scene.epub",
        r##"<li><a href="../plays.xhtml#opening">Island</a><ol>
          <li><a href="../plays.xhtml#opening">Scene I</a></li>
          <li><a href="../plays.xhtml#missing">Scene II</a></li></ol></li>"##,
        r#"<h1 id="opening">Dawn</h1><p>The bell sounds.</p><h2>Dawn</h2><p>A lantern flares.</p>"#,
    );
    let editor = Editor::open(&path)?;
    let mut draft = editor.propose();
    let id = draft.stories[0].chapters[1].id.clone();
    assert!(
        editor
            .check(&draft)
            .issues
            .iter()
            .any(|issue| { issue.entry.as_ref() == Some(&id) && issue.kind == IssueKind::BrokenTarget })
    );
    draft.apply(Edit::MoveBoundary { id: id.clone(), boundary: Boundary::Start, target: play_block(2) })?;
    assert!(editor.select(&draft, Choice::All).is_err());
    draft.apply(Edit::Accept { id })?;
    assert!(draft.issues.iter().any(|issue| issue.kind == IssueKind::BrokenTarget));
    let report = editor.check(&draft);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let selection = editor.select(&draft, Choice::All)?;
    let chapter = &selection.stories()[0].chapters[1];
    assert_eq!(chapter.number, 2);
    assert_eq!(chapter.range.end, Position { document: 1, block: 0 });
    assert_eq!(chapter.characters, 21);
    Ok(())
}

#[test]
fn unfinished_draft_round_trips() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "draft.epub",
        r##"<li><a href="../plays.xhtml#island">Island</a><ol>
          <li><a href="../plays.xhtml#island">Dawn</a></li>
          <li><a href="../plays.xhtml#missing">Dawn</a></li>
          </ol></li>
          <li><a href="../plays.xhtml#port">Port</a></li>
          <li><a href="../plays.xhtml#notes">Notes</a></li>"##,
        r#"<h1 id="island">Island</h1><p>A lantern flares.</p>
          <h2>Dawn</h2><p>A bell rings.</p>
          <h1 id="port">Port</h1><p>Ada waits.</p>
          <h1 id="notes">Notes</h1><p>The end.</p>"#,
    );
    let editor = Editor::open(&path)?;
    let mut edited = editor.propose();
    let first = edited.stories[0].chapters[0].clone();
    let second = edited.stories[0].chapters[1].id.clone();
    assert_ne!(first.id, second);
    assert_eq!(first.title, "Dawn");
    assert_eq!(edited.stories[0].chapters[1].title, "Dawn");
    let port = edited.stories[1].id.clone();
    let broken = edited.stories[1].chapters[0].id.clone();
    let notes = edited.excluded[0].id.clone();
    for edit in [
        Edit::Rename { id: second.clone(), title: "Dawn \"雨の街\" — Ada's bell\nAct I".into() },
        Edit::MoveBoundary { id: second.clone(), boundary: Boundary::Start, target: play_block(2) },
        Edit::Accept { id: second.clone() },
        Edit::MoveBoundary {
            id: broken.clone(),
            boundary: Boundary::Start,
            target: Target::Anchor("plays.xhtml#absent".into()),
        },
        Edit::MoveBoundary { id: notes, boundary: Boundary::Start, target: Target::Missing },
    ] {
        editor.apply(&mut edited, edit)?;
    }

    let text = edited.to_toml()?;
    assert!(text.contains("\n[[story]]\n"));
    assert!(text.contains("\nchapters = ["));
    assert!(text.contains("\nstart = { missing = true }\n"));
    assert!(text.contains("\nend = { end = true }\n"));
    let editor = Editor::open(&path)?;
    let restored = editor.resume(&text)?;
    assert_eq!(restored, edited);
    assert_eq!(editor.check(&restored), editor.check(&edited));
    assert_eq!(restored.stories[0].chapters[0], first);
    assert_eq!(restored.stories[1].decision, Decision::Pending);
    assert_eq!(restored.excluded[0].end, Target::BookEnd);
    assert!(
        restored
            .issues
            .iter()
            .any(|issue| issue.entry.as_ref() == Some(&second) && issue.kind == IssueKind::BrokenTarget)
    );
    let report = editor.check(&restored);
    assert!(!report.issues.iter().any(|issue| issue.entry.as_ref() == Some(&second)));
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.entry.as_ref() == Some(&broken) && issue.kind == IssueKind::BrokenTarget)
    );
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.entry.as_ref() == Some(&port) && issue.kind == IssueKind::AmbiguousGrouping)
    );
    let other_epub = Editor::open(&plays(dir.path()))?;
    assert!(other_epub.resume(&text).is_err());

    // Exercise the schema with a file edited by hand, independently of the writer.
    let hand_edited = format!(
        r#"format = 1
block_version = 1
sha256 = "{}"
[[story]]
id = "custom"
title = "港"
decision = "kept"
start = {{ path = "plays.xhtml", block = 0 }}
end = {{ end = true }}
chapters = [{{ id = "opening", title = "Start", decision = "kept", start = "plays.xhtml#island" }}]
"#,
        editor.book().sha256
    );
    let manual = editor.resume(&hand_edited)?;
    assert_eq!(manual.stories[0].id, "custom");
    assert_eq!(manual.stories[0].start, play_block(0));
    assert_eq!(manual.stories[0].end, Target::BookEnd);
    for (old, new) in [
        ("format = 1", "format = 2"),
        ("block_version = 1", "block_version = 2"),
        ("format = 1", "format = 1\nextra = true"),
        (r#"id = "custom""#, r#"id = "opening""#),
        ("[[story]]", "[[story]]\nextra = true"),
        ("chapters = [{ id", "chapters = [{ extra = true, id"),
        (r#"{ path = "plays.xhtml", block = 0 }"#, r#"{ path = "plays.xhtml" }"#),
        (r#"{ path = "plays.xhtml", block = 0 }"#, r#"{ path = "plays.xhtml", block = -1 }"#),
        ("{ end = true }", "{ end = false }"),
        ("{ end = true }", "{ end = true, block = 0 }"),
        ("{ end = true }", "true"),
    ] {
        let malformed = hand_edited.replace(old, new);
        assert!(editor.resume(&malformed).is_err(), "{malformed}");
    }
    Ok(())
}

#[test]
fn an_excluded_chapter_outside_its_parent_blocks_other_stories() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island_id = draft.stories[0].id.clone();
    let excluded_id = draft.stories[0].chapters[1].id.clone();
    let port_id = draft.stories[1].id.clone();
    draft.apply(Edit::MoveBoundary { id: island_id.clone(), boundary: Boundary::End, target: play_block(2) })?;
    draft.apply(Edit::MoveBoundary { id: excluded_id.clone(), boundary: Boundary::Start, target: play_block(2) })?;
    draft.apply(Edit::Exclude { id: excluded_id.clone() })?;
    draft.apply(Edit::InsertChapter {
        story: island_id.clone(),
        before: None,
        chapter: ChapterDraft {
            id: "later-excluded".into(),
            title: "Later excluded material".into(),
            start: play_block(4),
            decision: Decision::Excluded,
        },
    })?;
    let candidate_id = "candidate".to_owned();
    draft.apply(Edit::InsertStory {
        before: Some(port_id.clone()),
        story: Story {
            id: candidate_id.clone(),
            title: "Candidate".into(),
            start: play_block(2),
            end: play_block(4),
            chapters: vec![ChapterDraft {
                id: "candidate-opening".into(),
                title: "Opening".into(),
                start: play_block(2),
                decision: Decision::Kept,
            }],
            decision: Decision::Kept,
        },
    })?;
    assert!(editor.select(&draft, Choice::One(candidate_id.clone())).is_err());
    assert!(editor.select(&draft, Choice::One(island_id)).is_ok());
    draft.apply(Edit::Accept { id: port_id })?;
    assert!(editor.select(&draft, Choice::All).is_err());
    let report = editor.check(&draft);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| { issue.kind == IssueKind::Overlap && issue.entry.as_ref() == Some(&candidate_id) })
    );
    assert!(report.gaps.iter().any(|gap| {
        gap.entry.as_ref() == Some(&excluded_id)
            && gap.range.start == Position { document: 0, block: 2 }
            && gap.range.end == Position { document: 0, block: 4 }
    }));
    Ok(())
}

#[test]
fn clipping_a_story_does_not_release_its_trailing_exclusion() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island = draft.stories[0].id.clone();
    let port = draft.stories[1].id.clone();
    let port_start = draft.stories[1].start.clone();
    let port_end = draft.stories[1].end.clone();
    let tail = draft.stories[0].chapters[1].clone();
    let original_end = draft.stories[0].end.clone();
    for edit in [
        Edit::Exclude { id: tail.id.clone() },
        Edit::MoveBoundary { id: island.clone(), boundary: Boundary::End, target: tail.start.clone() },
        Edit::Accept { id: port.clone() },
        Edit::MoveBoundary { id: port.clone(), boundary: Boundary::Start, target: tail.start.clone() },
        Edit::MoveBoundary { id: port.clone(), boundary: Boundary::End, target: original_end.clone() },
        Edit::MoveBoundary {
            id: draft.stories[1].chapters[0].id.clone(),
            boundary: Boundary::Start,
            target: tail.start.clone(),
        },
    ] {
        editor.apply(&mut draft, edit)?;
    }
    let report = editor.check(&draft);
    assert_eq!(report.estimated_calls, 2, "{:?}", report.issues);
    assert!(editor.select(&draft, Choice::One(port.clone())).is_err());
    assert!(editor.select(&draft, Choice::All).is_err());
    assert_eq!(editor.select(&draft, Choice::One(island))?.stories()[0].chapters.len(), 1);

    editor.apply(&mut draft, Edit::Remove { id: tail.id.clone() })?;
    draft.excluded.push(Excluded {
        id: tail.id,
        title: tail.title,
        start: tail.start,
        end: original_end,
        decision: Decision::Excluded,
    });
    assert!(editor.select(&draft, Choice::One(port.clone())).is_err());
    draft.stories[1].start = port_start.clone();
    draft.stories[1].end = port_end;
    draft.stories[1].chapters[0].start = port_start;
    assert_eq!(editor.select(&draft, Choice::All)?.stories().len(), 2);
    Ok(())
}

#[test]
fn joining_stories_uses_the_physical_boundary() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let editor = Editor::open(&plays(dir.path()))?;
    let mut draft = editor.propose();
    let island = draft.stories[0].clone();
    let port = draft.stories[1].clone();
    let first = island.id.clone();
    let second = "east-island".to_owned();
    draft.apply(Edit::SplitStory {
        id: first.clone(),
        at_chapter: island.chapters[1].id.clone(),
        new_id: second.clone(),
        title: "East Island".into(),
    })?;
    let join = Edit::Join { first: first.clone(), second };
    let mut nonadjacent = draft.clone();
    nonadjacent.apply(Edit::MoveBoundary { id: first.clone(), boundary: Boundary::End, target: play_block(2) })?;
    let before = nonadjacent.clone();
    assert!(editor.apply(&mut nonadjacent, join.clone()).is_err());
    assert_eq!(nonadjacent, before);
    draft.apply(Edit::MoveBoundary { id: first.clone(), boundary: Boundary::End, target: play_block(3) })?;
    assert_ne!(draft.stories[0].end, draft.stories[1].start);
    let before = draft.clone();
    assert!(draft.apply(join.clone()).is_err());
    assert_eq!(draft, before);
    editor.apply(&mut draft, join)?;
    assert_eq!(draft.stories, [island, port]);
    Ok(())
}

fn play_block(block: u32) -> Target {
    Target::Block { path: "plays.xhtml".into(), block }
}

#[test]
fn proposals_need_review() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    for path in [plays(dir.path()), plays_with_unlinked_groups(dir.path())] {
        let editor = Editor::open(&path)?;
        let draft = editor.propose();
        assert_eq!((draft.format, draft.block_version), (1, 1));
        assert_eq!(draft, editor.propose());
        assert_eq!(draft.stories.len(), 2);
        assert_eq!(draft.stories[0].chapters.len(), 2);
        let [first, second] = draft.stories[0].chapters.as_slice() else { unreachable!() };
        assert_ne!(first.id, second.id);
        assert!(first.title.ends_with("Dawn") && second.title.ends_with("Dawn"));
        assert_eq!(second.start, Target::Anchor("plays.xhtml#second".into()));
        assert_eq!(draft.stories[0].end, Target::Anchor("plays.xhtml#gap".into()));
        assert_eq!(draft.stories[1].end, Target::Anchor("plays.xhtml#notes".into()));
        assert_eq!(draft.stories[1].decision, Decision::Pending);
        assert_eq!(editor.blocks("plays.xhtml")?.len(), 10);
        assert!(editor.blocks("missing.xhtml").is_err());
        assert_eq!(
            draft.excluded.iter().map(|entry| (entry.title.as_str(), entry.decision)).collect::<Vec<_>>(),
            [("Introduction", Decision::Excluded), ("Intermission", Decision::Excluded), ("Notes", Decision::Excluded)]
        );
    }

    let path = outlined_book(
        dir.path(),
        "anthology.epub",
        r##"<li><a href="../plays.xhtml#a">Ash</a></li><li><a href="../plays.xhtml#b">雨の街</a></li>"##,
        r#"<h1 id="a">Ash</h1><p>A lantern flares.</p><h1 id="b">雨の街</h1><p>A bell rings.</p>"#,
    );
    let anthology = Editor::open(&path)?.propose();
    assert_eq!(anthology.stories.iter().map(|story| story.title.as_str()).collect::<Vec<_>>(), ["Ash", "雨の街"]);
    assert!(anthology.stories.iter().all(|story| story.chapters.len() == 1 && story.decision == Decision::Pending));
    assert_eq!(anthology.stories[1].end, Target::BookEnd);

    let path = outlined_book(
        dir.path(),
        "work.epub",
        r##"<li><span>The Fog</span><ol>
          <li><a href="../plays.xhtml#a">Chapter 1</a></li><li><a href="../plays.xhtml#b">Chapter II</a></li>
        </ol></li>"##,
        r#"<h2 id="a">Chapter 1</h2><p>Fog descends.</p><h2 id="b">Chapter II</h2><p>The bridge vanishes.</p>"#,
    );
    let work = Editor::open(&path)?.propose();
    assert_eq!(work.stories.len(), 1);
    assert_eq!(work.stories[0].title, "The Fog");
    assert_eq!(work.stories[0].start, Target::Anchor("plays.xhtml#a".into()));
    assert_eq!(work.stories[0].chapters.len(), 2);

    let path = outlined_book(
        dir.path(),
        "mixed.epub",
        r##"<li><span>Volume I</span><ol>
          <li><a href="../plays.xhtml#a">Chapter 1</a></li><li><a href="../plays.xhtml#b">The Fog</a></li>
        </ol></li><li><span>Volume II</span><ol>
          <li><a href="../plays.xhtml#c">The Bridge</a></li>
        </ol></li>"##,
        r#"<h2 id="a">Chapter 1</h2><p>Fog descends.</p><h2 id="b">The Fog</h2><p>The paths vanish.</p>
          <h2 id="c">The Bridge</h2><p>A lantern flares.</p>"#,
    );
    let mixed = Editor::open(&path)?.propose();
    let group = &mixed.stories[0];
    assert_eq!((group.title.as_str(), group.decision, group.chapters.len()), ("Volume I", Decision::Pending, 2));
    assert_eq!(group.end, Target::Anchor("plays.xhtml#c".into()));
    assert!(
        mixed
            .issues
            .iter()
            .any(|issue| issue.kind == IssueKind::MixedVolume && issue.entry.as_ref() == Some(&group.id))
    );

    let path = outlined_book(
        dir.path(),
        "sparse.epub",
        r##"<li><a href="../plays.xhtml">Start</a></li>"##,
        r#"<p>Some text before the heading.</p><h1>霧の街</h1><p>A lantern flares.</p>"#,
    );
    let sparse = Editor::open(&path)?.propose();
    assert!(sparse.issues.iter().any(|i| i.kind == IssueKind::NeedsDivision));
    assert_eq!(sparse.stories[0].title, "霧の街");
    assert_eq!(sparse.stories[0].start, Target::Block { path: "plays.xhtml".into(), block: 1 });
    assert_eq!(sparse.stories[0].decision, Decision::Pending);

    let broken = Editor::open(&plays_with_unresolvable_ncx(dir.path(), false))?.propose();
    assert!(broken.issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    assert!(broken.issues.iter().any(|issue| issue.kind == IssueKind::BrokenTarget));
    assert!(broken.stories.iter().any(|story| story.start == Target::Block { path: "plays.xhtml".into(), block: 3 }));
    Ok(())
}

#[test]
fn sparse_navigation_explanation_survives_resume_until_candidates_are_reviewed() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "sparse-review.epub",
        r##"<li><a href="../plays.xhtml#absent">Start</a></li>"##,
        r#"<h1>The Fog</h1><p>A lantern flares.</p><h1>The Bridge</h1><p>A bell rings.</p>"#,
    );
    let editor = Editor::open(&path)?;
    let proposed = editor.propose();
    let sparse = proposed.issues.iter().find(|issue| issue.kind == IssueKind::NeedsDivision).unwrap();
    let mut draft = editor.resume(&proposed.to_toml()?)?;
    assert!(editor.check(&draft).issues.contains(sparse));

    let missing = draft.stories[0].id.clone();
    editor.apply(&mut draft, Edit::Remove { id: missing })?;
    let first = draft.stories[0].id.clone();
    editor.apply(&mut draft, Edit::Accept { id: first })?;
    assert!(editor.check(&draft).issues.contains(sparse));

    let second = draft.stories[1].id.clone();
    editor.apply(&mut draft, Edit::Accept { id: second })?;
    let reviewed = editor.resume(&draft.to_toml()?)?;
    assert!(reviewed.issues.contains(sparse), "saved explanations remain available");
    assert!(!editor.check(&reviewed).issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    assert!(editor.select(&reviewed, Choice::All).is_ok());
    Ok(())
}

#[test]
fn titled_volumes_with_mixed_peers_are_flagged_for_review() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "titled-volumes.epub",
        r##"<li><span>Collected Lantern Tales: Volume I</span><ol>
          <li><a href="../plays.xhtml#intro">Introduction</a></li>
          <li><a href="../plays.xhtml#a">1 The Fog</a></li><li><a href="../plays.xhtml#b">2 The Clearing</a></li>
          <li><a href="../plays.xhtml#side">The Lost Lantern</a></li>
        </ol></li><li><span>Collected Lantern Tales: Vol. 2</span><ol>
          <li><a href="../plays.xhtml#c">Chapter II</a></li><li><a href="../plays.xhtml#d">The Bridge</a></li>
        </ol></li><li><span>The Volume II Mystery</span><ol>
          <li><a href="../plays.xhtml#e">Chapter 1</a></li><li><a href="../plays.xhtml#f">The Bell</a></li>
        </ol></li><li><span>Collected Lantern Tales: Volume III</span><ol>
          <li><a href="../plays.xhtml#g">7 Fireflies</a></li><li><a href="../plays.xhtml#h">The Tide</a></li>
        </ol></li>"##,
        r#"<h2 id="intro">Introduction</h2><p>The editor describes the lantern.</p>
          <h2 id="a">The Fog</h2><p>Fog descends.</p><h2 id="b">The Clearing</h2><p>The paths vanish.</p>
          <h2 id="side">The Lost Lantern</h2><p>A light goes out.</p>
          <h2 id="c">Chapter II</h2><p>A lantern flares.</p><h2 id="d">The Bridge</h2><p>Water rises.</p>
          <h2 id="e">Chapter 1</h2><p>A bell rings.</p><h2 id="f">The Bell</h2><p>The mist lifts.</p>
          <h2 id="g">7 Fireflies</h2><p>They flicker.</p><h2 id="h">The Tide</h2><p>It goes out.</p>"#,
    );
    let editor = Editor::open(&path)?;
    let draft = editor.propose();
    assert_eq!(draft.stories[0].title, "Collected Lantern Tales: Volume I");
    assert_eq!(draft.stories[1].title, "Collected Lantern Tales: Vol. 2");
    let ids: Vec<_> = draft.stories[..2].iter().map(|story| story.id.as_str()).collect();
    assert!(draft.stories[..2].iter().all(|story| story.decision == Decision::Pending));
    let reopened = editor.resume(&draft.to_toml()?)?;
    for issues in [&draft.issues, &editor.check(&reopened).issues] {
        let mixed: Vec<_> = issues
            .iter()
            .filter(|issue| issue.kind == IssueKind::MixedVolume)
            .filter_map(|issue| issue.entry.as_deref())
            .collect();
        assert_eq!(mixed, ids);
    }
    Ok(())
}

#[test]
fn a_lone_book_title_offers_heading_candidates() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "lone-title.epub",
        r##"<li><a href="../plays.xhtml">Two Plays</a></li>"##,
        r#"<h1>The Fog</h1><p>A lantern flares.</p><h1>The Bridge</h1><p>A bell rings.</p>"#,
    );
    let draft = Editor::open(&path)?.propose();
    assert_eq!(draft.stories.iter().map(|story| story.title.as_str()).collect::<Vec<_>>(), ["The Fog", "The Bridge"]);
    assert!(draft.issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    assert_eq!(draft.stories[1].start, Target::Block { path: "plays.xhtml".into(), block: 2 });
    assert!(draft.stories.iter().all(|story| story.decision == Decision::Pending));
    Ok(())
}

#[test]
fn a_lone_volume_subtitle_still_offers_text_heading_candidates() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "lone-volume-title.epub",
        r#"<li><a href="../plays.xhtml">Collected Works: Volume I</a></li>"#,
        r#"<h1>The Fog</h1><p>A lantern flares.</p><h1>The Bridge</h1><p>A bell rings.</p>"#,
    );
    let editor = Editor::open(&path)?;
    let draft = editor.propose();
    assert_eq!(draft.stories.iter().map(|story| story.title.as_str()).collect::<Vec<_>>(), ["The Fog", "The Bridge"]);
    assert_eq!(draft.stories[1].start, Target::Block { path: "plays.xhtml".into(), block: 2 });
    assert!(draft.stories.iter().all(|story| story.decision == Decision::Pending));
    assert!(editor.check(&draft).issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    Ok(())
}

#[test]
fn childless_group_labels_offer_text_heading_candidates() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    for label in ["Volume I", "Part I"] {
        let path = outlined_book(
            dir.path(),
            "childless.epub",
            &format!(r#"<li><a href="../plays.xhtml">{label}</a></li>"#),
            "<h1>The Fog</h1><p>A lantern flares.</p><h1>The Bridge</h1><p>A bell rings.</p>",
        );
        let editor = Editor::open(&path)?;
        let draft = editor.propose();
        assert_eq!(
            draft.stories.iter().map(|story| story.title.as_str()).collect::<Vec<_>>(),
            ["The Fog", "The Bridge"],
            "{label}",
        );
        assert_eq!(draft.stories[1].start, play_block(2));
        assert!(draft.stories.iter().all(|story| story.decision == Decision::Pending));
        assert!(editor.check(&draft).issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    }
    Ok(())
}

#[test]
fn a_lone_link_preserves_its_boundary_when_the_text_has_no_headings() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "lone-link-no-headings.epub",
        r##"<li><a href="../plays.xhtml#work">The Lantern</a></li>"##,
        r#"<p>The editor describes the story.</p><p id="work">A lantern flares.</p>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [story] = draft.stories.as_slice() else { panic!("{:?}", draft.stories) };
    assert_eq!(story.start, Target::Anchor("plays.xhtml#work".into()));
    assert_eq!(story.title, "The Lantern");
    assert_eq!(story.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    let [leading] = draft.excluded.as_slice() else { panic!("{:?}", draft.excluded) };
    assert_eq!(leading.start, Target::Block { path: "plays.xhtml".into(), block: 0 });
    assert_eq!(leading.end, story.start);
    assert_eq!(leading.decision, Decision::Pending);
    Ok(())
}

#[test]
fn an_epub_without_headings_proposes_the_body_before_linked_notes() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "notes-only-outline.epub",
        r##"<li><a href="../plays.xhtml#notes">Notes</a></li>"##,
        r#"<p>A lantern flares.</p><p>A bell rings.</p><p id="notes">The editor discusses the ending.</p>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [story] = draft.stories.as_slice() else { panic!("{:?}", draft.stories) };
    assert_eq!(story.start, Target::Block { path: "plays.xhtml".into(), block: 0 });
    assert_eq!(story.end, Target::Anchor("plays.xhtml#notes".into()));
    assert_eq!(story.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| issue.kind == IssueKind::NeedsDivision));
    let [notes] = draft.excluded.as_slice() else { panic!("{:?}", draft.excluded) };
    assert_eq!(notes.start, story.end);
    assert_eq!(notes.end, Target::BookEnd);
    assert_eq!(notes.decision, Decision::Excluded);
    Ok(())
}

#[test]
fn text_before_the_first_proposed_story_is_visible_for_review() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "leading-gap.epub",
        r##"<li><a href="../plays.xhtml">Start</a></li>"##,
        r#"<p>A lantern is lit outside the theatre.</p><h1>The Fog</h1><p>The bridge disappears.</p>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [leading] = draft.excluded.as_slice() else { panic!("{:?}", draft.excluded) };
    assert_eq!(leading.start, Target::Block { path: "plays.xhtml".into(), block: 0 });
    assert_eq!(leading.end, Target::Block { path: "plays.xhtml".into(), block: 1 });
    assert_eq!(leading.end, draft.stories[0].start);
    assert_eq!(leading.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::UnassignedMaterial
            && issue.entry.as_ref() == Some(&leading.id)
            && issue.target.as_ref() == Some(&leading.start)
    }));
    Ok(())
}

#[test]
fn an_act_without_scenes_is_a_chapter_even_with_a_linked_tableau() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "tableau.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#act1">Act I</a><ol>
            <li><a href="../plays.xhtml#opening">Scene I</a></li>
            <li><a href="../plays.xhtml#first-tableau">Tableau</a></li>
          </ol></li><li><a href="../plays.xhtml#act2">Act II</a><ol>
            <li><a href="../plays.xhtml#tableau">Tableau</a></li>
          </ol></li></ol></li>"##,
        r#"<section id="play"><section id="act1"><h1 id="opening">Scene I</h1><p>A lantern flares.</p></section>
          <h3 id="first-tableau">Tableau</h3><p>The cast falls silent.</p>
          <h2 id="act2">Act II</h2><p>A herald speaks.</p><h3 id="tableau">Tableau</h3>
          <p>A bell rings.</p></section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [scene, act] = draft.stories[0].chapters.as_slice() else { panic!("{:?}", draft.stories[0].chapters) };
    assert_eq!(scene.start, Target::Anchor("plays.xhtml#opening".into()));
    assert_eq!(act.title, "Act II");
    assert_eq!(act.start, Target::Anchor("plays.xhtml#act2".into()));
    Ok(())
}

#[test]
fn an_act_without_scenes_keeps_its_chapter_and_excludes_notes() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "act-with-notes.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#act1">Act I</a></li>
          <li><a href="../plays.xhtml#act2">Act II</a><ol>
            <li><a href="../plays.xhtml#notes">Notes</a></li>
          </ol></li></ol></li>"##,
        r#"<section id="play"><h2 id="act1">Act I</h2><p>A lantern flares.</p>
          <h2 id="act2">Act II</h2><p>A herald speaks.</p>
          <h3 id="notes">Notes</h3><p>The editor describes the ending.</p></section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [story] = draft.stories.as_slice() else { panic!("{:?}", draft.stories) };
    let [_, act] = story.chapters.as_slice() else { panic!("{:?}", story.chapters) };
    assert_eq!(act.title, "Act II");
    assert_eq!(act.start, Target::Anchor("plays.xhtml#act2".into()));
    assert_eq!(act.decision, Decision::Kept);
    let [notes] = draft.excluded.as_slice() else { panic!("{:?}", draft.excluded) };
    assert_eq!(story.end, Target::Anchor("plays.xhtml#notes".into()));
    assert_eq!(notes.start, story.end);
    assert_eq!(notes.end, Target::BookEnd);
    assert_eq!(notes.decision, Decision::Excluded);
    Ok(())
}

#[test]
fn a_titled_scene_with_a_broken_link_stays_pending_within_its_act() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "broken-titled-scene.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#act">Act I</a><ol>
            <li><a href="../plays.xhtml#opening">Scene I</a></li>
            <li><a href="../plays.xhtml#missing">Dawn</a></li>
          </ol></li></ol></li>"##,
        r#"<section id="play"><section id="act"><h2 id="opening">Scene I</h2><p>A lantern flares.</p>
          <h3>Scene II: Dawn</h3><p>A bell rings.</p></section></section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [first, broken] = draft.stories[0].chapters.as_slice() else { panic!("{:?}", draft.stories[0].chapters) };
    assert_eq!(first.start, Target::Anchor("plays.xhtml#opening".into()));
    assert!(broken.title.ends_with("Dawn"));
    assert_eq!(broken.start, Target::Anchor("plays.xhtml#missing".into()));
    assert_eq!(broken.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::BrokenTarget
            && issue.entry.as_ref() == Some(&broken.id)
            && issue.target.as_ref() == Some(&broken.start)
    }));
    Ok(())
}

#[test]
fn an_unresolved_child_does_not_replace_its_resolved_parent_scene() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "scene-with-broken-child.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#act">Act I</a><ol>
            <li><a href="../plays.xhtml#opening">Scene I</a></li>
            <li><a href="../plays.xhtml#second">Scene II</a><ol>
              <li><a href="../plays.xhtml#missing">Dawn</a></li>
            </ol></li>
          </ol></li></ol></li>"##,
        r#"<section id="play"><section id="act">
          <h2 id="opening">Scene I</h2><p>A lantern flares.</p>
          <h2 id="second">Scene II</h2><p>A herald speaks.</p>
          <h3>Dawn</h3><p>A bell rings.</p></section></section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [_, scene, broken] = draft.stories[0].chapters.as_slice() else { panic!("{:?}", draft.stories[0].chapters) };
    assert!(scene.title.ends_with("Scene II"));
    assert_eq!(scene.decision, Decision::Kept);
    assert_eq!(scene.start, Target::Anchor("plays.xhtml#second".into()));
    assert_eq!(broken.start, Target::Anchor("plays.xhtml#missing".into()));
    assert_eq!(broken.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::BrokenTarget
            && issue.entry.as_ref() == Some(&broken.id)
            && issue.target.as_ref() == Some(&broken.start)
    }));
    Ok(())
}

#[test]
fn an_act_shares_its_start_with_the_first_resolved_scene() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "act-start-with-broken-first-scene.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#opening">Act I</a></li>
          <li><a href="../plays.xhtml#second-act">Act II</a><ol>
            <li><a href="../plays.xhtml#missing">Scene I</a></li>
            <li><a href="../plays.xhtml#second-scene">Scene II</a></li>
          </ol></li></ol></li>"##,
        r#"<section id="play">
          <h2 id="opening">Act I</h2><p>A lantern flares.</p>
          <section id="second-act"><h2 id="second-scene">Scene II</h2><p>A bell rings.</p></section>
          </section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let chapters = &draft.stories[0].chapters;
    let scene = chapters.iter().find(|chapter| chapter.title == "Act II, Scene II").expect("resolved scene");
    assert_eq!(scene.start, Target::Anchor("plays.xhtml#second-scene".into()));
    assert_eq!(scene.decision, Decision::Kept);
    let [_, broken, _] = chapters.as_slice() else { panic!("{chapters:?}") };
    assert_eq!(broken.start, Target::Anchor("plays.xhtml#missing".into()));
    assert_eq!(broken.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::BrokenTarget
            && issue.entry.as_ref() == Some(&broken.id)
            && issue.target.as_ref() == Some(&broken.start)
    }));
    Ok(())
}

#[test]
fn a_coincident_group_without_a_chapter_does_not_hide_a_backwards_scene() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "backwards-scene-in-coincident-group.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#opening">Act I</a></li>
          <li><a href="../plays.xhtml#act2">Act II</a><ol>
            <li><a href="../plays.xhtml#missing">Scene I</a></li>
            <li><a href="../plays.xhtml#group">Evening</a><ol>
              <li><a href="../plays.xhtml#earlier">Scene II</a></li>
            </ol></li>
          </ol></li></ol></li>"##,
        r#"<section id="play">
          <h2 id="opening">Act I</h2><p>A lantern flares.</p>
          <h3 id="earlier">Scene II</h3><p>A herald speaks.</p>
          <section id="act2"><h2 id="group">Act II</h2><p>A bell rings.</p></section>
          </section>"#,
    );
    let book = IndexedBook::open(&path)?;
    assert_eq!(book.resolve("plays.xhtml#act2")?.block, 4);
    assert_eq!(book.resolve("plays.xhtml#group")?.block, 4);
    assert_eq!(book.resolve("plays.xhtml#earlier")?.block, 2);
    let draft = Editor::open(&path)?.propose();
    let chapters = &draft.stories[0].chapters;
    let scene = chapters.iter().find(|chapter| chapter.title == "Act II, Scene II").expect("backwards scene");
    assert_eq!(scene.decision, Decision::Pending);
    let [_, act, broken, _] = chapters.as_slice() else { panic!("{chapters:?}") };
    assert_eq!(act.start, Target::Anchor("plays.xhtml#act2".into()));
    assert_eq!(act.decision, Decision::Kept);
    assert_eq!(broken.start, Target::Anchor("plays.xhtml#missing".into()));
    assert_eq!(broken.decision, Decision::Pending);
    for (chapter, kind) in [(broken, IssueKind::BrokenTarget), (scene, IssueKind::BoundaryOrder)] {
        assert!(draft.issues.iter().any(|issue| {
            issue.kind == kind
                && issue.entry.as_ref() == Some(&chapter.id)
                && issue.target.as_ref() == Some(&chapter.start)
        }));
    }
    Ok(())
}

#[test]
fn a_broken_scene_link_does_not_hide_backwards_chapter_order() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "backwards-with-broken-link.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#first">Scene I</a></li>
          <li><a href="../plays.xhtml#late">Scene II</a></li>
          <li><a href="../plays.xhtml#missing">Scene III</a></li>
          <li><a href="../plays.xhtml#early">Scene IV</a></li>
        </ol></li>"##,
        r#"<section id="play"><h1 id="first">Scene I</h1><p>A lantern flares.</p>
          <p>A herald speaks.</p><p>A bell rings.</p><p>The tide rises.</p>
          <h2 id="early">Scene IV</h2><p>The bridge vanishes.</p><p>A second bell rings.</p>
          <h2 id="late">Scene II</h2><p>A doorway opens.</p></section>"#,
    );
    let index = IndexedBook::open(&path)?;
    assert_eq!(index.resolve("plays.xhtml#late")?.block, 8);
    assert!(index.resolve("plays.xhtml#missing").is_err());
    assert_eq!(index.resolve("plays.xhtml#early")?.block, 5);
    let draft = Editor::open(&path)?.propose();
    let [_, late, broken, early] = draft.stories[0].chapters.as_slice() else {
        panic!("{:?}", draft.stories[0].chapters)
    };
    assert_eq!(late.decision, Decision::Kept);
    assert_eq!(broken.decision, Decision::Pending);
    assert_eq!(early.decision, Decision::Pending);
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::BoundaryOrder
            && issue.entry.as_ref() == Some(&early.id)
            && issue.target.as_ref() == Some(&early.start)
    }));
    Ok(())
}

#[test]
fn distinct_scenes_at_the_same_boundary_are_not_silently_dropped() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "duplicate-scenes.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#scene">Scene I</a></li>
          <li><a href="../plays.xhtml#scene">Scene II</a></li>
        </ol></li>"##,
        r#"<section id="play"><h1 id="scene">Scene I</h1><p>A lantern flares.</p></section>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let [first, second] = draft.stories[0].chapters.as_slice() else { panic!("{:?}", draft.stories[0].chapters) };
    assert_eq!(first.start, second.start);
    assert_ne!(first.id, second.id);
    assert_eq!(second.decision, Decision::Pending);
    assert!(
        draft
            .issues
            .iter()
            .any(|issue| { issue.kind == IssueKind::BoundaryOrder && issue.entry.as_ref() == Some(&second.id) })
    );
    Ok(())
}

#[test]
fn a_scene_link_cannot_confirm_a_chapter_at_the_next_story() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "misplaced-scene.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#play">Scene I</a></li>
          <li><a href="../plays.xhtml#next">Scene II</a></li>
        </ol></li><li><a href="../plays.xhtml#next">The Bridge</a></li>"##,
        r#"<h1 id="play">The Lantern</h1><p>A lantern flares.</p>
          <h1 id="next">The Bridge</h1><p>A bell rings.</p>"#,
    );
    let draft = Editor::open(&path)?.propose();
    let story = &draft.stories[0];
    let misplaced = &story.chapters[1];
    assert_eq!(story.end, misplaced.start);
    assert_eq!(misplaced.decision, Decision::Pending);
    assert!(
        draft
            .issues
            .iter()
            .any(|issue| { issue.kind == IssueKind::BoundaryOrder && issue.entry.as_ref() == Some(&misplaced.id) })
    );
    Ok(())
}

#[test]
fn play_boundaries_keep_material_before_scenes_and_acts_without_scenes() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = outlined_book(
        dir.path(),
        "boundary.epub",
        r##"<li><a href="../plays.xhtml#play">The Lantern</a><ol>
          <li><a href="../plays.xhtml#act1">Act I</a><ol>
            <li><a href="../plays.xhtml#scene">Scene I</a></li>
            <li><a href="../plays.xhtml#missing">Scene II</a></li>
          </ol></li>
          <li><a href="../plays.xhtml#act2">Act II</a></li>
        </ol></li><li><a href="../plays.xhtml#cast">Dramatis Personae</a></li>"##,
        r#"<h1 id="play">The Lantern</h1><p>A herald speaks.</p>
          <h2 id="act1">Act I</h2><h3 id="scene">Scene I</h3><p>A lantern flares.</p>
          <h2 id="act2">Act II</h2><p>A bell rings.</p><h2 id="cast">Dramatis Personae</h2>"#,
    );
    let draft = Editor::open(&path)?.propose();
    assert_eq!(draft.stories.len(), 1);
    let story = &draft.stories[0];
    let [intro, scene, broken, act] = story.chapters.as_slice() else { panic!("{:?}", story.chapters) };
    assert_eq!(intro.start, story.start);
    assert_eq!(intro.decision, Decision::Pending);
    assert_eq!(scene.start, Target::Anchor("plays.xhtml#scene".into()));
    assert_eq!(broken.decision, Decision::Pending);
    assert_eq!(act.start, Target::Anchor("plays.xhtml#act2".into()));
    assert_eq!(story.end, Target::Anchor("plays.xhtml#cast".into()));
    assert!(draft.issues.iter().any(|issue| {
        issue.kind == IssueKind::BrokenTarget
            && issue.entry.as_ref() == Some(&broken.id)
            && issue.target.as_ref() == Some(&broken.start)
    }));
    Ok(())
}

#[test]
fn navigation_keeps_fragments() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    for path in [plays(dir.path()), plays_with_nav(dir.path())] {
        let index = IndexedBook::open(&path)?;
        assert_eq!(index.resolve("plays.xhtml#second")?.block, 3);
        assert_eq!(index.book(), &Book::open(&path)?);
        assert_eq!(index.book().documents[0].blocks.len(), 10);
        let outline: Vec<_> = index.entries().iter().map(|entry| (entry.label.as_str(), entry.parent)).collect();
        assert_eq!(
            outline,
            [
                ("Introduction", None),
                ("Island", None),
                ("Act I", Some(1)),
                ("Dawn", Some(2)),
                ("Dawn", Some(2)),
                ("Intermission", None),
                ("Port", None),
                ("Notes", None),
            ]
        );
        let starts = index
            .entries()
            .iter()
            .map(|entry| index.resolve(entry.target.as_deref().unwrap()))
            .collect::<haiyaku::Result<Vec<_>>>()?;
        assert_eq!(starts, [0, 1, 1, 1, 3, 5, 6, 9].map(|block| Position { document: 0, block }));
        assert_eq!(index.resolve("plays.xhtml")?, starts[0]);
        assert_eq!(index.resolve("plays.xhtml#dawn%23two")?, starts[4]);
        assert_eq!(index.resolve("plays.xhtml#empty")?, starts[4]);
    }

    let path = plays_with_broken_markers(dir.path());
    let index = IndexedBook::open(&path)?;
    assert!(index.resolve("plays.xhtml#inline").is_err());
    assert_eq!(index.book(), &Book::open(&path)?);
    assert_eq!(index.entries().last().unwrap().target.as_deref(), Some("plays.xhtml#absent"));
    for (fragment, reason) in
        [("inline", "inside"), ("absent", "missing"), ("gap", "duplicate"), ("dangling", "no following block")]
    {
        let error = index.resolve(&format!("plays.xhtml#{fragment}")).unwrap_err().to_string();
        assert!(error.contains(reason) && error.contains(fragment), "{error}");
    }
    Ok(())
}

#[test]
fn navigation_prefers_usable_ncx_and_allows_manual_review() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    for (usable_ncx, label) in [(true, "The Island"), (false, "Island")] {
        let path = plays_with_both_tables(dir.path(), usable_ncx);
        let index = IndexedBook::open(&path)?;
        assert_eq!(index.entries()[1].label, label);
        assert_eq!(index.book(), &Book::open(&path)?);
    }
    let path = plays_without_toc(dir.path());
    assert!(Book::open(&path).is_err());
    let index = IndexedBook::open(&path)?;
    assert!(index.entries().is_empty());
    assert!(index.book().toc.is_empty());
    assert_eq!(index.resolve("plays.xhtml#second")?.block, 3);
    Ok(())
}

#[test]
fn navigation_keeps_unlinked_sibling_groups() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = plays_with_unlinked_groups(dir.path());
    let index = IndexedBook::open(&path)?;
    let entries = index.entries();
    let outline: Vec<_> = entries.iter().map(|entry| (entry.label.as_str(), entry.parent)).collect();
    assert_eq!(
        outline,
        [
            ("Introduction", None),
            ("Island", None),
            ("Act I", Some(1)),
            ("Dawn", Some(2)),
            ("Act II", Some(1)),
            ("Dawn", Some(4)),
            ("Intermission", None),
            ("Port", None),
            ("Notes", None),
        ]
    );
    assert!(entries[2].target.is_none());
    assert!(entries[4].target.is_none());
    assert_eq!(index.resolve(entries[3].target.as_deref().unwrap())?.block, 1);
    assert_eq!(index.resolve(entries[5].target.as_deref().unwrap())?.block, 3);
    assert_eq!(index.book(), &Book::open(&path)?);
    Ok(())
}

#[test]
fn navigation_tries_nav_when_ncx_has_no_resolvable_target() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let path = plays_with_unresolvable_ncx(dir.path(), true);
    let index = IndexedBook::open(&path)?;
    assert_eq!(index.entries()[0].label, "Introduction");
    assert_eq!(index.resolve(index.entries()[0].target.as_deref().unwrap())?.block, 0);
    let book = Book::open(&path)?;
    assert_eq!(book.toc[0].label, "Unresolvable");
    assert_eq!(index.book(), &book);

    let path = plays_with_unresolvable_ncx(dir.path(), false);
    let index = IndexedBook::open(&path)?;
    assert_eq!(index.entries().len(), 2);
    assert_eq!(index.entries()[0].target.as_deref(), Some("plays.xhtml#absent"));
    assert_eq!(index.entries()[1].target.as_deref(), Some("plays.xhtml#inline"));
    for entry in index.entries() {
        assert!(index.resolve(entry.target.as_deref().unwrap()).is_err());
    }
    Ok(())
}

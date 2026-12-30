#![cfg(feature = "cli")]

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use common::collection::outlined_book;
use haiyaku::collections::{Boundary, Choice, Decision, Edit, Editor, Extent, IssueKind, Report, Severity, Target};
use tempfile::TempDir;

fn collection(epub: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_haiyaku"));
    command
        .env_clear()
        .current_dir(epub.parent().unwrap())
        // A regular file in the parent position makes this unusable even when running as root.
        .arg("--db")
        .arg(epub.join("database.db"))
        .arg("collection")
        .arg(epub);
    command
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).unwrap()
}

fn assert_success(output: &Output) {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn collection_reports_ready_groups_and_keeps_show_ordinary() -> haiyaku::Result<()> {
    use common::collection::{BRIDGE_QUOTE, LANTERN_QUOTE, two_long_stories};
    use haiyaku::store::{read_book, story_key};
    use serde_json::{Value, json};

    let dir = TempDir::new()?;
    let epub = two_long_stories(dir.path());
    let editor = Editor::open(&epub)?;
    let mut draft = editor.propose();
    let lantern = draft.stories[0].id.clone();
    let landing = draft.stories[1].id.clone();
    draft.apply(Edit::Accept { id: lantern.clone() })?;
    let path = dir.path().join("works.toml");
    let mut lantern_only = draft.clone();
    lantern_only.stories.truncate(1);
    fs::write(&path, lantern_only.to_toml()?)?;
    let check = collection(&epub).arg("--check").arg(&path).output()?;
    assert_success(&check);
    let check_stdout = stdout(&check);
    assert!(check_stdout.contains("Estimated model calls: 6"), "{check_stdout}");
    assert!(check_stdout.contains("Provisional calls: 4"), "{check_stdout}");

    draft.apply(Edit::Accept { id: landing.clone() })?;
    fs::write(path, draft.to_toml()?)?;
    let db = dir.path().join("library.db");
    let cache = dir.path().join("cache");
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_haiyaku"));
        cmd.env_clear().current_dir(dir.path()).arg("--db").arg(&db);
        cmd
    };
    let run = |args: &[&str]| command().env("XDG_CACHE_HOME", &cache).args(args).output().unwrap();
    let recorded = |name: &str, replies: &[Value]| -> haiyaku::Result<()> {
        let path = dir.path().join(name);
        fs::create_dir(&path)?;
        for (i, reply) in replies.iter().enumerate() {
            fs::write(path.join(format!("{i:03}.json")), reply.to_string())?;
        }
        Ok(())
    };
    recorded("landing", &[(); 6].map(|()| json!({})))?;
    assert_success(&run(&[
        "extract",
        "coast.epub",
        "--collection",
        "works.toml",
        "--story",
        &landing,
        "--no-cache",
        "--backend",
        "replay:landing",
    ]));

    let intro = |given, surname, evidence| {
        json!({"characters": [{"ref": "new1", "name": common::epub::name(&format!("{given} {surname}"),
                Some(given), Some(surname), None, None), "aliases": [], "evidence": evidence}]})
    };
    recorded(
        "lantern",
        &[
            intro("Ada", "Marsh", LANTERN_QUOTE),
            json!({}),
            intro("Ada", "Quinn", BRIDGE_QUOTE),
            json!({}),
            json!({}),
            json!({}),
        ],
    )?;
    let extract =
        run(&["extract", "coast.epub", "--collection", "works.toml", "--all-stories", "--backend", "replay:lantern"]);
    assert_success(&extract);
    let extract_stderr = String::from_utf8_lossy(&extract.stderr);
    assert!(extract_stderr.contains("Ready: 6 model calls (4 provisional"), "{extract_stderr}");
    assert!(extract_stderr.contains(&format!("Skipped {landing}: already extracted")), "{extract_stderr}");
    assert!(
        extract_stderr.contains(&format!("{lantern}: group 1, blocks 0..10: 0.0 s, 1 kept, 0 rejected, cost unknown")),
        "{extract_stderr}"
    );
    assert!(extract_stderr.contains("group 2, blocks 10..20"), "{extract_stderr}");

    let file = &editor.book().sha256;
    let key = story_key(file, &lantern)?;
    let conn = rusqlite::Connection::open(&db)?;
    assert_eq!(read_book(&conn, &key)?.chapters[0].cost_usd, None);
    let story_cache = cache.join("haiyaku").join(key.as_str());
    // Replay has no cost metadata. Supply recorded cache costs for the chapter and first group only.
    for (replies, cost) in
        [(story_cache.join("replies"), 0.125), (story_cache.join("provisional/v1-10/1/replies"), 0.25)]
    {
        assert_eq!(fs::read_dir(&replies)?.count(), 2);
        for entry in fs::read_dir(&replies)? {
            let path = entry?.path();
            let mut reply: Value = serde_json::from_slice(&fs::read(&path)?).unwrap();
            reply["cost_usd"] = json!(cost);
            fs::write(path, reply.to_string())?;
        }
    }
    let refresh = run(&[
        "extract",
        "coast.epub",
        "--collection",
        "works.toml",
        "--story",
        &lantern,
        "--replace",
        "--backend",
        "replay:lantern",
    ]);
    assert_success(&refresh);
    let stderr = String::from_utf8_lossy(&refresh.stderr);
    assert!(stderr.lines().any(|line| line.contains("(entry 1)") && line.ends_with("$0.2500")), "{stderr}");
    assert!(stderr.lines().any(|line| line.contains("group 1") && line.ends_with("$0.5000")), "{stderr}");
    assert!(stderr.lines().any(|line| line.contains("group 2") && line.ends_with("cost unknown")), "{stderr}");
    assert_eq!(read_book(&conn, &key)?.chapters[0].cost_usd, Some(0.25));

    let skipped = command()
        .args([
            "extract",
            "coast.epub",
            "--collection",
            "works.toml",
            "--all-stories",
            "--backend",
            "replay:unavailable",
        ])
        .output()?;
    assert_success(&skipped);
    let stderr = String::from_utf8_lossy(&skipped.stderr);
    assert_eq!(stderr.lines().filter(|line| line.starts_with("Skipped ")).count(), 2, "{stderr}");
    assert!(!stderr.contains("Ready:"), "{stderr}");

    let at_zero = run(&["show", "coast.epub", "--story", &lantern, "--at", "0"]);
    assert_success(&at_zero);
    assert!(!stdout(&at_zero).contains("Ada"), "{}", stdout(&at_zero));
    let at_one = run(&["show", "coast.epub", "--story", &lantern, "--at", "1"]);
    assert_success(&at_one);
    assert!(stdout(&at_one).contains("Ada Marsh"), "{}", stdout(&at_one));
    assert!(!stdout(&at_one).contains("Ada Quinn"), "{}", stdout(&at_one));
    let html = run(&["show", "coast.epub", "--story", &lantern, "--html", "lantern.html"]);
    assert_success(&html);
    let html = fs::read_to_string(dir.path().join("lantern.html"))?;
    assert!(html.contains("Ada Marsh"));
    assert!(!html.contains("Ada Quinn"));
    assert!(!html.contains("group 2"));
    Ok(())
}

#[test]
fn stories_follow_the_selected_order() -> haiyaku::Result<()> {
    use haiyaku::store::{read_links, read_series, sha256_file, story_key};
    use serde_json::{Value, json};

    let dir = TempDir::new()?;
    let epub = outlined_book(
        dir.path(),
        "book.epub",
        r##"<li><a href="../plays.xhtml#island">Island</a><ol>
          <li><a href="../plays.xhtml#island">Dawn</a></li>
          <li><a href="../plays.xhtml#tide">Tide</a></li>
          </ol></li><li><a href="../plays.xhtml#port">Port</a></li>"##,
        r#"<h2 id="island">Dawn</h2><p>Ada Marsh lights the lamp.</p>
          <h2 id="tide">Tide</h2><p>Ada Marsh comes back from the quay.</p>
          <h2 id="port">Port</h2><p>Ada Marsh waits at the quay.</p><p>Tom Reed ties up the boat.</p>"#,
    );
    let third = outlined_book(
        dir.path(),
        "crossing.epub",
        r##"<li><a href="../plays.xhtml#prologue">Low Water</a></li>
          <li><a href="../plays.xhtml#crossing">Crossing</a><ol>
          <li><a href="../plays.xhtml#crossing">Departure</a></li>
          <li><a href="../plays.xhtml#supper">Supper</a></li>
          </ol></li>"##,
        r#"<h2 id="prologue">Low Water</h2><p>The sand dries.</p>
          <h2 id="crossing">Departure</h2><p>Tom Reed steps onto the deck.</p>
          <h2 id="supper">Supper</h2><p>Tom Reed shares his supper aboard.</p>"#,
    );
    let standalone = outlined_book(
        dir.path(),
        "aftermath.epub",
        r#"<li><a href="../plays.xhtml">Aftermath</a></li>"#,
        "<p>The wind drops.</p>",
    );
    let editor = Editor::open(&epub)?;
    let mut draft = editor.propose();
    for id in draft.stories.iter().map(|story| story.id.clone()).collect::<Vec<_>>() {
        draft.apply(Edit::Accept { id })?;
    }
    draft.stories[0].id = "island".into();
    draft.stories[1].id = "port".into();
    let draft_path = dir.path().join("works.toml");
    fs::write(&draft_path, draft.to_toml()?)?;
    let db = dir.path().join("library.db");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_haiyaku"))
            .env_clear()
            .current_dir(dir.path())
            .arg("--db")
            .arg(&db)
            .args(args)
            .output()
            .unwrap()
    };
    let recorded = |name: &str, replies: &[Value]| {
        let path = dir.path().join(name);
        fs::create_dir(&path).unwrap();
        for (i, reply) in replies.iter().enumerate() {
            fs::write(path.join(format!("{i}.json")), reply.to_string()).unwrap();
        }
        format!("replay:{name}")
    };
    let ada = |reference, evidence| {
        json!({"ref": reference, "name": common::epub::name("Ada Marsh", Some("Ada"), Some("Marsh"), None, None),
            "aliases": [], "evidence": evidence})
    };
    let tom = |reference, evidence| {
        json!({"ref": reference, "name": common::epub::name("Tom Reed", Some("Tom"), Some("Reed"), None, None),
            "aliases": [], "evidence": evidence})
    };
    let extract = recorded(
        "extract",
        &[
            json!({"characters": [ada("new1", "Ada Marsh lights the lamp.")]}),
            json!({}),
            json!({"characters": [ada("c1", "Ada Marsh comes back from the quay.")]}),
            json!({}),
            json!({"characters": [ada("new1", "Ada Marsh waits at the quay."),
                tom("new2", "Tom Reed ties up the boat.")]}),
            json!({}),
        ],
    );
    assert_success(&run(&[
        "extract",
        "book.epub",
        "--collection",
        "works.toml",
        "--all-stories",
        "--no-cache",
        "--backend",
        &extract,
    ]));
    let export = run(&["export", "book.epub"]);
    assert_success(&export);
    let sidecar = rusqlite::Connection::open(dir.path().join("book.haiyaku.db"))?;
    let file = sha256_file(&epub)?;
    let layouts = haiyaku::store::read_layout(&sidecar, &file)?;
    assert_eq!(layouts.iter().map(|layout| layout.id.as_str()).collect::<Vec<_>>(), ["island", "port"]);
    drop(sidecar);
    let local = run(&["show", "book.epub", "--story", "island", "--at", "2"]);
    assert_success(&local);
    assert!(stdout(&local).contains("Ada Marsh, ch 1-2"), "{}", stdout(&local));
    assert!(!stdout(&local).contains("Tom Reed"));

    let crossing_editor = Editor::open(&third)?;
    let mut crossing_draft = crossing_editor.propose();
    crossing_draft.apply(Edit::Exclude { id: crossing_draft.stories[0].id.clone() })?;
    crossing_draft.apply(Edit::Accept { id: crossing_draft.stories[1].id.clone() })?;
    // The same local id in another EPUB must name a different log.
    crossing_draft.stories[1].id = "island".into();
    fs::write(dir.path().join("crossing.toml"), crossing_draft.to_toml()?)?;
    let crossing_quote = "Tom Reed shares his supper aboard.";
    let crossing = recorded(
        "crossing",
        &[
            json!({"characters": [tom("new1", "Tom Reed steps onto the deck.")]}),
            json!({}),
            json!({"characters": [tom("c1", crossing_quote)]}),
            json!({}),
        ],
    );
    assert_success(&run(&[
        "extract",
        "crossing.epub",
        "--collection",
        "crossing.toml",
        "--story",
        "island",
        "--no-cache",
        "--backend",
        &crossing,
    ]));
    let aftermath = recorded("aftermath", &[json!({}), json!({})]);
    assert_success(&run(&["extract", "aftermath.epub", "--chapters", "1", "--no-cache", "--backend", &aftermath]));
    fs::create_dir(dir.path().join("orders"))?;
    let series = r#"name = "coast"
title = "Coast"
[books]
island = { path = "../book.epub", story = "island" }
port = { path = "../book.epub", story = "port" }
crossing = { path = "../crossing.epub", story = "island" }
aftermath = "../aftermath.epub"
[[order]]
name = "published"
books = ["island", "port", "crossing", "aftermath"]
[[order]]
name = "reversed"
books = ["port", "island", "crossing", "aftermath"]
"#;
    let series_path = "orders/coast.toml";
    fs::write(dir.path().join(series_path), series)?;
    assert_success(&run(&["series", series_path]));
    let conn = rusqlite::Connection::open(&db)?;
    let file = &editor.book().sha256;
    let island_key = story_key(file, "island")?;
    let port_key = story_key(file, "port")?;
    let third_key = story_key(&crossing_editor.book().sha256, "island")?;
    let standalone_key = sha256_file(&standalone)?;
    let stored = read_series(&conn, "coast")?;
    let (island, port, crossing, aftermath) =
        (island_key.as_str(), port_key.as_str(), third_key.as_str(), standalone_key.as_str());
    assert_eq!(stored.orders[0].books, [island, port, crossing, aftermath]);
    assert_eq!(stored.orders[1].books, [port, island, crossing, aftermath]);
    let links = recorded(
        "links",
        &[
            json!({"candidate": "e1", "quote": "Ada Marsh waits at the quay."}),
            json!({"candidate": null, "quote": ""}),
            json!({"candidate": "e1", "quote": crossing_quote}),
            json!({"candidate": null, "quote": ""}),
            json!({"candidate": "e1", "quote": "Ada Marsh comes back from the quay."}),
            json!({"candidate": null, "quote": ""}),
            json!({"candidate": "e1", "quote": crossing_quote}),
        ],
    );
    let linked = run(&["link", series_path, "--no-cache", "--backend", &links]);
    assert_success(&linked);
    assert!(
        stdout(&linked).contains(r#"Island, chapter 2, "Ada Marsh": candidates Ada Marsh (Port)"#),
        "{}",
        stdout(&linked)
    );
    let published = read_links(&conn, "coast", "published")?;
    let reversed = read_links(&conn, "coast", "reversed")?;
    assert_success(&run(&["export", series_path]));
    let sidecar = rusqlite::Connection::open(dir.path().join("orders/coast.series.haiyaku.db"))?;
    assert_eq!(read_series(&sidecar, "coast")?, stored);
    assert_eq!(read_links(&sidecar, "coast", "published")?, published);
    assert_eq!(read_links(&sidecar, "coast", "reversed")?, reversed);
    assert_eq!(published.len(), 2);
    assert_eq!(reversed.len(), 2);
    assert_eq!(reversed[0].chapter, 2);
    assert_eq!(reversed[0].later.book, island_key);
    assert_eq!(reversed[0].earlier.book, port_key);
    for links in [&published, &reversed] {
        assert_eq!(links[1].later.book, third_key);
        assert_eq!(links[1].earlier.book, port_key);
        assert_eq!(links[1].chapter, 2);
    }

    let default = run(&["show", "book.epub", "--story", "island", "--series", series_path, "--at", "2"]);
    assert_success(&default);
    assert_eq!(stdout(&default), stdout(&local));
    let crossing_at =
        |chapter| run(&["show", "crossing.epub", "--story", "island", "--series", series_path, "--at", chapter]);
    let before = crossing_at("1");
    let after = crossing_at("2");
    assert_success(&before);
    assert_success(&after);
    assert_eq!(stdout(&before).matches("Tom Reed").count(), 2, "{}", stdout(&before));
    assert_eq!(stdout(&after).matches("Tom Reed").count(), 1, "{}", stdout(&after));
    assert!(stdout(&after).contains("Tom Reed, Port ch 1 to ch 2"));
    let standalone = run(&["show", "aftermath.epub", "--series", series_path, "--at", "0"]);
    assert_success(&standalone);
    assert!(stdout(&standalone).contains("Tom Reed, Port ch 1 to Crossing ch 2"));
    let show = |at, extra: &[&str]| {
        let mut args =
            vec!["show", "book.epub", "--story", "island", "--series", series_path, "--order", "reversed", "--at", at];
        args.extend(extra);
        run(&args)
    };
    let before = show("1", &[]);
    let after = show("2", &[]);
    assert_success(&before);
    assert_success(&after);
    assert_eq!(stdout(&before).matches("Ada Marsh").count(), 2, "{}", stdout(&before));
    assert_eq!(stdout(&after).matches("Ada Marsh").count(), 1, "{}", stdout(&after));
    assert!(stdout(&after).contains("Ada Marsh, Port ch 1 to ch 2"));
    let page = show("1", &["--html", "cast.html"]);
    assert_success(&page);
    let html = fs::read_to_string(dir.path().join("cast.html"))?;
    assert!(html.contains(r#""books":["Port","Island"]"#));
    assert!(html.contains(r#""at":2"#));
    assert!(html.contains("Ada Marsh comes back from the quay."));
    assert!(!html.contains(crossing_quote));

    for (args, expected) in [
        (&["show", "book.epub", "--story", "absent"][..], "absent"),
        (&["show", "book.epub"][..], "--story"),
        (&["show", "book.epub", "--series", series_path][..], "--story"),
    ] {
        let refused = run(args);
        assert_eq!(refused.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&refused.stderr).contains(expected));
    }
    for (invalid, expected) in [
        (series.replace("port = { path = \"../book.epub\", story = \"port\" }", "port = \"../book.epub\""), "story"),
        (series.replace("story = \"port\"", "story = \"absent\""), "absent"),
        (series.replace("story = \"port\"", "story = \"island\""), "island"),
    ] {
        let bad_file = "orders/invalid.toml";
        fs::write(dir.path().join(bad_file), invalid)?;
        let refused = run(&["series", bad_file]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&refused.stderr).contains(expected));
        assert_eq!(read_series(&conn, "coast")?, stored);
    }

    draft.stories[0].title = "Port".into();
    fs::write(&draft_path, draft.to_toml()?)?;
    assert_success(&run(&[
        "extract",
        "book.epub",
        "--collection",
        "works.toml",
        "--story",
        "island",
        "--replace",
        "--no-cache",
        "--backend",
        &extract,
    ]));
    assert_eq!(read_links(&conn, "coast", "published")?, published[1..]);
    assert_eq!(read_links(&conn, "coast", "reversed")?, reversed[1..]);
    let after = show("2", &["--html", "cast.html"]);
    assert_success(&after);
    let html = fs::read_to_string(dir.path().join("cast.html"))?;
    assert!(html.contains(r#""books":["Port","Port"]"#));
    assert!(html.contains(r#""at":3"#));
    let port = run(&["show", "book.epub", "--story", "port", "--at", "2"]);
    assert_eq!(port.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&port.stderr).contains("story \"port\""));
    Ok(())
}

#[test]
fn extract_requires_an_explicit_collection_selection_and_resumes() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let epub = common::collection::plays(dir.path());
    let draft_path = dir.path().join("works.toml");
    let db = dir.path().join("library.db");
    let replay = dir.path().join("replay");
    fs::create_dir(&replay)?;
    for i in 0..4 {
        fs::write(replay.join(format!("{i}.json")), "{}")?;
    }
    let backend = format!("replay:{}", replay.display());
    let editor = Editor::open(&epub)?;
    let mut draft = editor.propose();
    let island = draft.stories[0].id.clone();
    let port = draft.stories[1].id.clone();
    draft.apply(Edit::Accept { id: port.clone() })?;
    fs::write(&draft_path, draft.to_toml()?)?;
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_haiyaku"))
            .env_clear()
            .env("XDG_CACHE_HOME", dir.path())
            .current_dir(dir.path())
            .arg("--db")
            .arg(&db)
            .arg("extract")
            .arg(&epub)
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        vec!["--collection", "works.toml"],
        vec!["--story", &island],
        vec!["--all-stories"],
        vec!["--collection", "works.toml", "--all-stories", "--story", &island],
        vec!["--collection", "works.toml", "--all-stories", "--chapters", "1"],
    ] {
        assert_eq!(command(&args).status.code(), Some(2), "{args:?}");
        assert!(!db.exists());
    }
    let one = command(&["--collection", "works.toml", "--story", &island, "--no-cache", "--backend", &backend]);
    assert_success(&one);
    assert!(String::from_utf8_lossy(&one.stderr).contains(&format!("Completed {island}")));
    let conn = rusqlite::Connection::open(&db)?;
    let file = &editor.book().sha256;
    assert_eq!(haiyaku::store::read_layout(&conn, file)?.len(), 1);
    let mixed_failure =
        command(&["--collection", "works.toml", "--all-stories", "--no-cache", "--backend", "replay:missing"]);
    assert_eq!(mixed_failure.status.code(), Some(1));
    let output = String::from_utf8_lossy(&mixed_failure.stderr);
    assert!(output.contains("missing"), "{output}");
    assert_eq!(output.matches(&format!("Skipped {island}:")).count(), 1, "{output}");
    assert_eq!(haiyaku::store::read_layout(&conn, file)?.len(), 1);
    let all = command(&["--collection", "works.toml", "--all-stories", "--no-cache", "--backend", &backend]);
    assert_success(&all);
    let output = String::from_utf8_lossy(&all.stderr);
    assert_eq!(output.matches(&format!("Skipped {island}:")).count(), 1, "{output}");
    assert!(output.contains(&format!("Completed {port}")), "{output}");
    assert_eq!(haiyaku::store::read_layout(&conn, file)?.len(), 2);
    let all_skipped =
        command(&["--collection", "works.toml", "--all-stories", "--no-cache", "--backend", "replay:missing"]);
    assert_success(&all_skipped);
    let output = String::from_utf8_lossy(&all_skipped.stderr);
    for id in [&island, &port] {
        assert_eq!(output.matches(&format!("Skipped {id}:")).count(), 1, "{output}");
    }

    let port_key = haiyaku::store::story_key(file, &port)?;
    let island_key = haiyaku::store::story_key(file, &island)?;
    let saved_island = haiyaku::store::read_book(&conn, &island_key)?;
    draft.stories[0].title = "East Island".into();
    draft.stories[1].chapters[0].title = "The Quay".into();
    fs::write(&draft_path, draft.to_toml()?)?;
    let rename_conflict = command(&["--collection", "works.toml", "--story", &port, "--backend", "replay:missing"]);
    assert_eq!(rename_conflict.status.code(), Some(1));
    let output = String::from_utf8_lossy(&rename_conflict.stderr);
    assert!(output.contains("changed titles require --replace") && !output.contains("missing:"), "{output}");
    let replaced =
        command(&["--collection", "works.toml", "--story", &port, "--replace", "--no-cache", "--backend", &backend]);
    assert_success(&replaced);
    assert!(String::from_utf8_lossy(&replaced.stderr).contains(&format!("Pending title changes for {island}")));
    assert_eq!(haiyaku::store::read_book(&conn, &port_key)?.chapters[0].title, "The Quay");
    assert_eq!(haiyaku::store::read_book(&conn, &island_key)?, saved_island);

    draft.stories.pop();
    fs::write(&draft_path, draft.to_toml()?)?;
    let conflict = command(&["--collection", "works.toml", "--all-stories", "--backend", "replay:missing"]);
    assert_eq!(conflict.status.code(), Some(1));
    let output = String::from_utf8_lossy(&conflict.stderr);
    assert!(output.contains(&port) && !output.contains("missing:"), "{output}");
    let ordinary = command(&["--chapters", "1", "--replace", "--backend", "replay:missing"]);
    assert_eq!(ordinary.status.code(), Some(1));
    let output = String::from_utf8_lossy(&ordinary.stderr);
    assert!(output.contains("stored collection layout"), "{output}");
    assert_eq!(haiyaku::store::read_layout(&conn, file)?.len(), 2);
    Ok(())
}

#[test]
fn a_hand_edited_trailing_exclusion_blocks_check_and_extraction() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let epub = outlined_book(
        dir.path(),
        "plays.epub",
        r#"<li><a href="../plays.xhtml">Start</a></li>"#,
        "<p>A lantern flares.</p><p>The editor gives away the ending.</p><p>A bell rings.</p>",
    );
    let path = dir.path().join("works.toml");
    let db = dir.path().join("library.db");
    let text = format!(
        r#"format = 1
block_version = 1
sha256 = "{}"
[[story]]
id = "lantern"
title = "The Lantern"
decision = "kept"
start = "plays.xhtml"
end = {{ path = "plays.xhtml", block = 1 }}
chapters = [
  {{ id = "opening", title = "Opening", decision = "kept", start = "plays.xhtml" }},
  {{ id = "ending", title = "Ending", decision = "excluded", start = {{ path = "plays.xhtml", block = 1 }} }},
]
[[story]]
id = "bell"
title = "The Bell"
decision = "kept"
start = {{ path = "plays.xhtml", block = 1 }}
end = {{ end = true }}
chapters = [{{ id = "ring", title = "Ring", decision = "kept", start = {{ path = "plays.xhtml", block = 1 }} }}]
"#,
        haiyaku::store::sha256_file(&epub)?,
    );
    fs::write(&path, &text)?;
    let checked = collection(&epub).arg("--check").arg(&path).output()?;
    assert_eq!(checked.status.code(), Some(1), "{}", stdout(&checked));
    assert!(stdout(&checked).contains("Estimated model calls: 2"), "{}", stdout(&checked));
    assert!(stdout(&checked).contains("Error Overlap [bell]"), "{}", stdout(&checked));
    assert_eq!(fs::read_to_string(&path)?, text);
    for selection in [&["--story", "bell"][..], &["--all-stories"]] {
        let extracted = Command::new(env!("CARGO_BIN_EXE_haiyaku"))
            .env_clear()
            .arg("--db")
            .arg(&db)
            .arg("extract")
            .arg(&epub)
            .arg("--collection")
            .arg(&path)
            .args(selection)
            .args(["--no-cache", "--backend", "replay:missing"])
            .output()?;
        assert_eq!(extracted.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&extracted.stderr);
        assert!(stderr.contains("ending") && !db.exists(), "{stderr}");
    }
    Ok(())
}

#[test]
fn cli_and_library_exchange_drafts() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let epub = outlined_book(
        dir.path(),
        "plays.epub",
        r##"<li><a href="../plays.xhtml#island">Island</a><ol>
          <li><a href="../plays.xhtml#island">Scene I</a></li>
          <li><a href="../plays.xhtml#missing">Scene II</a></li>
          <li><a href="../plays.xhtml#absent">Scene III</a></li>
          </ol></li><li><a href="../plays.xhtml#notes">Notes</a></li>"##,
        r#"<h1 id="island">Island</h1><p>A lantern flares.</p>
          <h2>Dawn</h2><p>A bell rings.</p>
          <h2>Dawn</h2><p>The tide turns.</p>
          <h1 id="notes">Notes</h1><p>The end.</p>"#,
    );
    let path = dir.path().join("works.toml");
    assert_success(&collection(&epub).args(["--out", "works.toml"]).output()?);
    let editor = Editor::open(&epub)?;
    let mut partially_reviewed = editor.resume(&fs::read_to_string(&path)?)?;
    assert_eq!(partially_reviewed, editor.propose());
    let second = partially_reviewed.stories[0].chapters[1].id.clone();
    let third = partially_reviewed.stories[0].chapters[2].clone();
    assert_eq!(third.decision, Decision::Pending);

    for edit in [
        Edit::MoveBoundary {
            id: second.clone(),
            boundary: Boundary::Start,
            target: Target::Block { path: "plays.xhtml".into(), block: 2 },
        },
        Edit::Rename { id: second.clone(), title: "The bell".into() },
        Edit::Accept { id: second },
    ] {
        editor.apply(&mut partially_reviewed, edit)?;
    }
    assert_eq!(partially_reviewed.stories[0].chapters[2], third);

    let saved_text = partially_reviewed.to_toml()?;
    let saved = saved_text.as_bytes();
    fs::write(&path, saved)?;
    let checked = collection(&epub).arg("--check").arg(&path).output()?;
    let pending = editor.check(&partially_reviewed);
    assert!(pending.issues.iter().any(|issue| issue.severity == Severity::Error));
    assert_eq!(checked.status.code(), Some(1));
    assert_report(stdout(&checked), &pending);
    let saved_text = fs::read_to_string(&path)?;
    assert_eq!(editor.resume(&saved_text)?, partially_reviewed);

    let refused = collection(&epub).arg("--out").arg(&path).output()?;
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("works.toml"));
    assert_eq!(std::fs::read(&path)?, saved);

    let mut reviewed = partially_reviewed;
    editor.apply(
        &mut reviewed,
        Edit::MoveBoundary {
            id: third.id.clone(),
            boundary: Boundary::Start,
            target: Target::Block { path: "plays.xhtml".into(), block: 4 },
        },
    )?;
    editor.apply(&mut reviewed, Edit::Accept { id: third.id })?;
    let saved = reviewed.to_toml()?;
    fs::write(&path, &saved)?;
    let checked = collection(&epub).arg("--check").arg(&path).output()?;
    assert_success(&checked);
    let complete = editor.check(&reviewed);
    assert!(complete.issues.is_empty(), "{:?}", complete.issues);
    assert_eq!(complete.estimated_calls, 6);
    assert_eq!(complete.gaps.len(), 1);
    assert_report(stdout(&checked), &complete);
    assert!(!stdout(&checked).contains("BrokenTarget"));
    let saved_text = fs::read_to_string(&path)?;
    assert_eq!(saved_text, saved);
    assert_eq!(editor.resume(&saved_text)?, reviewed);

    let blocks = collection(&epub).args(["--blocks", "plays.xhtml"]).output()?;
    assert_success(&blocks);
    let lines: Vec<_> = stdout(&blocks).lines().collect();
    assert_eq!(lines.len(), 8);
    assert_eq!(lines[2], "2 Heading: Dawn");
    assert_eq!(lines[3], "3 Paragraph: A bell rings.");
    let unknown = collection(&epub).args(["--blocks", "absent.xhtml"]).output()?;
    assert_eq!(unknown.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("absent.xhtml"));
    Ok(())
}

fn assert_report(output: &str, report: &Report) {
    for entry in &report.outline {
        assert!(output.contains(&format!("nav {:?}:", entry.label)), "{output}");
    }
    for story in &report.stories {
        assert!(output.contains(&format!(
            "story [{}] {:?} ({:?}): {}",
            story.id,
            story.title,
            story.decision,
            range(story.extent().as_ref()),
        )));
        for chapter in &story.chapters {
            assert!(output.contains(&format!(
                "chapter [{}] {:?} ({:?}): {}; {} characters",
                chapter.id,
                chapter.title,
                chapter.decision,
                range(chapter.range.as_ref()),
                chapter.characters,
            )));
        }
    }
    for gap in &report.gaps {
        assert!(output.contains(&format!(
            "gap [{}] ({:?}): {}",
            gap.entry.as_deref().unwrap_or("unassigned"),
            gap.decision,
            range(Some(&gap.range)),
        )));
    }
    for issue in &report.issues {
        assert!(output.contains(&format!("{:?} {:?} ", issue.severity, issue.kind)), "{output}");
        assert!(output.contains(&issue.message), "{output}");
    }
    assert!(output.contains(&format!("Estimated model calls: {}", report.estimated_calls)), "{output}");
    assert!(output.contains(&format!("Provisional calls: {}", report.provisional_calls())), "{output}");
}

fn range(extent: Option<&Extent>) -> String {
    extent.map_or_else(
        || "unresolved".into(),
        |r| format!("{}:{}..{}:{}", r.start.document, r.start.block, r.end.document, r.end.block),
    )
}

#[test]
fn check_keeps_the_sparse_navigation_reason_for_unreviewed_drafts() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let epub = outlined_book(
        dir.path(),
        "sparse.epub",
        r##"<li><a href="../plays.xhtml#absent">Start</a></li>"##,
        r#"<h1>The Fog</h1><p>A lantern flares.</p><h1>The Bridge</h1><p>A bell rings.</p>"#,
    );
    let path = dir.path().join("works.toml");
    assert_success(&collection(&epub).arg("--out").arg(&path).output()?);
    let checked = collection(&epub).arg("--check").arg(&path).output()?;
    assert_eq!(checked.status.code(), Some(1));
    assert!(stdout(&checked).contains("Warning NeedsDivision: Navigation does not identify the story divisions."));
    Ok(())
}

#[test]
fn check_summarizes_only_potential_story_overlaps() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let epub = outlined_book(
        dir.path(),
        "overlaps.epub",
        r##"<li><a href="../plays.xhtml#a">The Ash</a></li><li><a href="../plays.xhtml#b">The Bell</a></li>
          <li><a href="../plays.xhtml#c">The Cairn</a></li><li><a href="../plays.xhtml#d">The Door</a></li>
          <li><a href="../plays.xhtml#e">The Eel</a></li><li><a href="../plays.xhtml#f">The Fir</a></li>"##,
        r#"<h2 id="a">The Ash</h2><p>Leaves fall.</p><h2 id="b">The Bell</h2><p>It rings.</p>
          <h2 id="c">The Cairn</h2><p>Stones gleam.</p><h2>The Door</h2><p>A<span id="d"/>da opens it.</p>
          <h2 id="e">The Eel</h2><p>It swims away.</p><h2 id="f">The Fir</h2><p>Snow falls.</p>"#,
    );
    let editor = Editor::open(&epub)?;
    let mut draft = editor.propose();
    let [first, second, previous, interior, following, _] = &mut draft.stories[..] else {
        panic!("expected six stories")
    };
    first.end = previous.start.clone();
    let first_id = first.id.clone();
    let second_id = second.id.clone();
    let previous_id = previous.id.clone();
    let interior_id = interior.id.clone();
    let following_id = following.id.clone();
    following.decision = Decision::Kept;
    let path = dir.path().join("works.toml");
    fs::write(&path, draft.to_toml()?)?;
    let output = collection(&epub).arg("--check").arg(&path).output()?;
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    let report = editor.check(&draft);
    for id in [&previous_id, &interior_id] {
        let reason = format!("Story {id:?} has an unknown or invalid extent that could overlap.");
        assert_eq!(report.issues.iter().filter(|issue| issue.message == reason).count(), 2);
        assert_eq!(text.matches(&reason).count(), 1, "{text}");
        assert!(text.contains(&format!("{reason} Review its boundaries (2 affected stories).")), "{text}");
        assert!(text.contains(&format!("Error BrokenTarget [{id}] at \"plays.xhtml#d\"")), "{text}");
    }
    for (id, other) in [(&first_id, &second_id), (&second_id, &first_id)] {
        assert!(text.contains(&format!("Error Overlap [{id}]")));
        assert!(text.contains(&format!("Story overlaps {other:?}.")));
    }
    assert!(
        report
            .issues
            .iter()
            .any(|issue| { issue.kind == IssueKind::Overlap && issue.entry.as_deref() == Some(following_id.as_str()) })
    );
    assert!(editor.select(&draft, Choice::One(following_id)).is_err());
    Ok(())
}

#[test]
fn collection_requires_an_epub_and_one_mode() -> haiyaku::Result<()> {
    let dir = TempDir::new()?;
    let missing_epub = dir.path().join("not-opened.epub");
    for args in [
        &[][..],
        &["--out", "works.toml", "--check", "works.toml"],
        &["--out", "works.toml", "--blocks", "plays.xhtml"],
        &["--check", "works.toml", "--blocks", "plays.xhtml"],
    ] {
        assert_eq!(collection(&missing_epub).args(args).output()?.status.code(), Some(2), "{args:?}");
    }
    let no_epub =
        Command::new(env!("CARGO_BIN_EXE_haiyaku")).args(["collection", "--blocks", "plays.xhtml"]).output()?;
    assert_eq!(no_epub.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&no_epub.stderr);
    assert!(stderr.contains("<EPUB>"), "{stderr}");
    Ok(())
}

//! The Island and Port fixture in physical block coordinates, without an EPUB.

use haiyaku::log::{BookLog, Document, Position};
use haiyaku::store::{SpineLayout, StoryLayout, story_key};

use super::{chapter, characters, event, introduced, name, record};

pub const FILE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const OTHER_FILE: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

pub fn at(block: u32) -> Position {
    Position { document: 0, block }
}

pub fn story(file: &str, id: &str, starts: &[u32], end: u32) -> (StoryLayout, BookLog) {
    let layout = StoryLayout {
        file: file.into(),
        id: id.into(),
        block_version: 1,
        spine: vec![SpineLayout { path: "plays.xhtml".into(), blocks: 10 }],
        chapter_starts: starts.iter().copied().map(at).collect(),
        end: at(end),
    };
    let mut book = record('a', id, "2026-12-28T00:00:00Z");
    book.sha256 = story_key(file, id).unwrap();
    let mut intro = event(1, 1, starts[0], "Ada lit the lamp.", introduced("ada", name("Ada", Some("Ada"), None)));
    intro.at = at(starts[0]);
    let log = BookLog {
        book,
        chapters: (1..=u32::try_from(starts.len()).unwrap())
            .map(|n| chapter(n, "Dawn", 0.0, None, u32::from(n == 1), 0))
            .collect(),
        documents: vec![Document { ordinal: 0, path: "plays.xhtml".into(), chapter: None }],
        entities: characters(&["ada"]),
        events: vec![intro],
    };
    (layout, log)
}

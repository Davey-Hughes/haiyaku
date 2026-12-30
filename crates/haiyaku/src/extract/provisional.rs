//! Extract the prefixes available to taps using a roster and reply cache separate from the finished chapter.

use std::ops::Range;
use std::path::Path;

use super::cache::Cache;
use super::roster::Roster;
use super::run::run_passes;
use crate::book::ChapterText;
use crate::llm::Backend;
use crate::provisional::{GROUP_SIZE, Provisional, group_count};
use crate::{Error, Result};

/// Progress after both passes have finished for a group.
#[derive(Debug, Clone)]
pub struct GroupProgress<'a> {
    /// The collection story id.
    pub id: &'a str,
    /// The one-based group number.
    pub number: u32,
    /// The zero-based, half-open block range within the story.
    pub blocks: Range<usize>,
    /// The time for both calls, as recorded in the replies.
    pub seconds: f64,
    /// The combined cost if known for both calls.
    pub cost_usd: Option<f64>,
    /// The reply items that yielded at least one event.
    pub kept: u32,
    /// The rejected item count.
    pub rejected: u32,
}

pub(super) fn groups(
    key: &str,
    id: &str,
    chapter: &ChapterText,
    backend: &dyn Backend,
    cache: Option<&Path>,
    progress: &mut dyn FnMut(GroupProgress<'_>),
) -> Result<Option<Provisional>> {
    let count = group_count(chapter.blocks.len());
    if count == 0 {
        return Ok(None);
    }

    let cache_dir = cache.map(|dir| dir.join(key).join("provisional").join(format!("v1-{GROUP_SIZE}")));
    let mut roster = Roster::for_groups();
    let mut counts = Vec::with_capacity(count);
    let (complete, _) = chapter.blocks.as_chunks::<GROUP_SIZE>();
    for (index, blocks) in complete[..count].iter().enumerate() {
        let number = u32::try_from(index + 1)
            .map_err(|_| Error::Invalid(format!("story {id:?} has too many provisional groups")))?;
        let range = index * GROUP_SIZE..(index + 1) * GROUP_SIZE;
        let what = format!("story {id:?}, group {number} (blocks {range:?})");
        let document_end = blocks[GROUP_SIZE - 1]
            .at
            .document
            .checked_add(1)
            .ok_or_else(|| Error::Invalid(format!("{what}: document range overflows")))?;
        let group = ChapterText {
            number,
            toc_entry: number,
            title: String::new(),
            documents: blocks[0].at.document..document_end,
            blocks: blocks.to_vec(),
        };
        let group_cache = cache_dir.as_ref().map(|dir| Cache::new(dir, &number.to_string()).with_io_context());
        let before = roster.events().len();
        let row = run_passes(&mut roster, &group, backend, group_cache.as_ref(), &what)?;
        let events = u32::try_from(roster.events().len() - before)
            .map_err(|_| Error::Invalid(format!("{what}: too many provisional events")))?;
        counts.push(events);
        progress(GroupProgress {
            id,
            number,
            blocks: range,
            seconds: row.seconds,
            cost_usd: row.cost_usd,
            kept: row.kept,
            rejected: row.rejected,
        });
    }
    Ok(Some(Provisional { counts, events: roster.events().to_vec() }))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::io;

    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::Error;
    use crate::book::PlacedBlock;
    use crate::extract::roster::Roster;
    use crate::extract::run::{extract_chapters, record};
    use crate::extract::{SYSTEM, check, prompt, reveal_prompt, schema};
    use crate::llm::{Replay, Reply, Request};
    use crate::log::{EventBody, Position};

    const INTRO: &str = "The ferryman closed the lock at dusk.";
    const LATE_NAME: &str = "The clerk finally called him Jonas Vale.";
    const FRIEND: &str = "Inez Reed had been his closest friend since school.";
    const REPEATED: &str = "The bell rang across the empty harbour.";
    const ADA_WITH_GUIDE: &str = "Ada met her guide.";
    const BEA_WITH_GUIDE: &str = "Bea met her guide.";

    #[derive(Debug)]
    struct Capture {
        replay: Replay,
        prompts: RefCell<Vec<String>>,
    }

    impl Backend for Capture {
        fn name(&self) -> &str {
            self.replay.name()
        }

        fn model(&self) -> &str {
            self.replay.model()
        }

        fn call(&self, request: &Request<'_>) -> Result<Reply> {
            self.prompts.borrow_mut().push(request.user.into());
            self.replay.call(request)
        }
    }

    fn chapter(title: &str, texts: &[&str]) -> ChapterText {
        let blocks = texts
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let index = u32::try_from(index).unwrap();
                let at = if index < 7 {
                    Position { document: 0, block: index + 4 }
                } else {
                    Position { document: 1, block: index - 7 }
                };
                PlacedBlock { at, text: (*text).into() }
            })
            .collect();
        let end = if texts.len() <= 7 { 1 } else { 2 };
        ChapterText { number: 1, toc_entry: 1, title: title.into(), documents: 0..end, blocks }
    }

    fn story(title: &str, ending: &str) -> ChapterText {
        let mut texts = [REPEATED; 41];
        texts[7] = INTRO;
        texts[30] = LATE_NAME;
        texts[31] = FRIEND;
        texts[40] = ending;
        chapter(title, &texts)
    }

    fn character(reference: &str, text: &str, given: Option<&str>, surname: Option<&str>, evidence: &str) -> Value {
        json!({
            "ref": reference,
            "name": { "text": text, "given": given, "surname": surname, "title": null, "title_sex": null },
            "aliases": [],
            "evidence": evidence,
        })
    }

    fn introduction() -> Value {
        json!({ "characters": [character("new1", "The ferryman", None, None, INTRO)] })
    }

    fn guide_introductions(ada: &str, guide: &str, bea: &str) -> Value {
        json!({ "characters": [
            character("new1", "Ada", Some("Ada"), None, ada),
            character("new2", "her guide", None, None, guide),
            character("new3", "Bea", Some("Bea"), None, bea),
        ] })
    }

    #[test]
    fn description_context_changes_only_the_first_call() {
        let second = ChapterText { number: 2, ..chapter("A still harbour", &[REPEATED; 10]) };
        let prompts = |ada, guide, bea| {
            let first = chapter("", &[ada, bea]);
            let mut roster = Roster::for_groups();
            let checked = check(&mut roster, &first, &guide_introductions(ada, guide, bea));
            assert!(checked.rejected.is_empty());
            let first_call = prompt(&roster, &second);
            assert!(check(&mut roster, &second, &json!({})).rejected.is_empty());
            (first_call, reveal_prompt(&roster, &second))
        };
        let (a, reveal_a) = prompts(ADA_WITH_GUIDE, ADA_WITH_GUIDE, "Bea stayed behind.");
        let (b, reveal_b) = prompts("Ada stayed behind.", BEA_WITH_GUIDE, BEA_WITH_GUIDE);
        assert!(a.contains("\nc2 | c1\n"));
        assert_eq!(a.replace("\nc2 | c1\n", "\nc2 | c3\n"), b);
        assert_eq!(reveal_a, reveal_b);
        assert!(!reveal_a.contains("Earlier descriptions"));
        assert_eq!(
            format!("{SYSTEM}\n---\n{a}---\n{}\n", schema()),
            include_str!("../../tests/golden/provisional_first_call.txt")
        );
    }

    #[test]
    fn recent_descriptions_expire_after_an_empty_group() {
        let reply = json!({ "characters": [character("new1", "guide", None, None, "Her guide waited.")] });
        let third = ChapterText { number: 3, ..chapter("A still harbour", &[REPEATED; 10]) };
        let prompts = |mut roster: Roster, introduction_group| {
            for number in 1..=2 {
                let group = ChapterText { number, ..chapter("", &["Her guide waited."]) };
                let empty = json!({});
                let reply = if number == introduction_group { &reply } else { &empty };
                assert!(check(&mut roster, &group, reply).rejected.is_empty());
            }
            assert_eq!(roster.listed(&third), ["c1"]);
            let first_call = prompt(&roster, &third);
            assert!(check(&mut roster, &third, &json!({})).rejected.is_empty());
            (first_call, reveal_prompt(&roster, &third))
        };
        let (recent, recent_reveal) = prompts(Roster::for_groups(), 2);
        let (older, older_reveal) = prompts(Roster::for_groups(), 1);
        let (ordinary, _) = prompts(Roster::new(), 2);
        let hint = "\nUnnamed characters first recorded in the preceding group: c1\n\
                    The opening may continue a scene. If this chapter identifies a listed character by name, reuse \
                    that ref and give the name. If it shows that two listed refs are one person, use same_as with \
                    evidence from this chapter. Recency alone never establishes identity, even with a single ref. \
                    Keep distinct people separate.\n";
        assert!(recent.contains(hint));
        assert_eq!(recent.replacen(hint, "", 1), older);
        assert_eq!(older, ordinary);
        assert!(!recent.contains("Earlier descriptions"));
        assert_eq!(recent_reveal, older_reveal);
        assert!(!recent_reveal.contains("Unnamed characters first recorded"));
    }

    fn capture() -> Capture {
        let replies = [
            introduction(),
            json!({}),
            json!({}),
            json!({}),
            json!({}),
            json!({}),
            json!({ "characters": [
                character("c1", "Jonas Vale", Some("Jonas"), Some("Vale"), LATE_NAME),
                character("new1", "Inez Reed", Some("Inez"), Some("Reed"), FRIEND),
            ] }),
            json!({ "relations": [{
                "from": "c1", "to": "c2", "kind": "friend", "note": "friends since school", "evidence": FRIEND,
            }] }),
        ];
        Capture { replay: Replay::new(replies.map(|reply| reply.to_string()).into()), prompts: RefCell::default() }
    }

    #[test]
    fn groups_have_no_later_context() {
        let a = story("Secret heir at the lock", "The Secret heir arrived.");
        let b = story("A different title", "The watch retired for the night.");
        let (source_a, source_b) = (capture(), capture());
        let mut progress = Vec::new();
        let a = groups("a", "first", &a, &source_a, None, &mut |group| {
            assert_eq!(group.id, "first");
            progress.push(GroupProgress { id: "first", ..group });
        })
        .unwrap();
        let b = groups("b", "second", &b, &source_b, None, &mut |_| {}).unwrap();
        let (prompts_a, prompts_b) = (source_a.prompts.into_inner(), source_b.prompts.into_inner());
        assert_eq!(prompts_a.len(), 8);
        assert_eq!(prompts_a, prompts_b);
        assert!(prompts_a.iter().all(|p| !p.contains("Secret heir")));
        assert_eq!(a, b);
        let a = a.expect("41 blocks have four groups");
        assert_eq!(a.counts[1..3], [0, 0]);
        assert_eq!(progress[3].blocks, 30..40);
        let named = a.events.iter().find(|event| event.quote == "Jonas Vale").expect("late name accepted");
        assert!(matches!(&named.body, EventBody::Named { entity, .. } if entity == "c1"));
        assert_eq!(a.events[0].at, Position { document: 1, block: 0 });
        assert_eq!(named.at, Position { document: 1, block: 23 });
        assert!(!prompts_a[0].contains(LATE_NAME));
        assert!(!prompts_a[1].contains(LATE_NAME));
        let short = chapter("Exactly ten", &[REPEATED; 10]);
        assert_eq!(groups("short", "short", &short, &Replay::new(vec![]), None, &mut |_| {}).unwrap(), None);
    }

    #[test]
    fn description_context_keeps_both_choices() {
        for (quote, reference) in
            [("Bea met her guide, who had never met Ada.", "new1"), ("Ada lent Bea her guide.", "c2")]
        {
            let bea = "Bea stayed behind.";
            let mut texts = [REPEATED; 41];
            texts[0] = ADA_WITH_GUIDE;
            texts[1] = bea;
            texts[30] = quote;
            let replies = [
                guide_introductions(ADA_WITH_GUIDE, ADA_WITH_GUIDE, bea),
                json!({}),
                json!({ "relations": [{
                    "from": "c1", "to": "c2", "kind": "mentor", "note": "her guide", "evidence": ADA_WITH_GUIDE,
                }] }),
                json!({}),
                json!({}),
                json!({}),
                json!({ "characters": [character(reference, "her guide", None, None, quote)] }),
                json!({}),
            ];
            let source = Capture {
                replay: Replay::new(replies.map(|reply| reply.to_string()).into()),
                prompts: RefCell::default(),
            };
            let mut rejected = Vec::new();
            let story = chapter("The guides", &texts);
            let data = groups("story", "guides", &story, &source, None, &mut |group| rejected.push(group.rejected))
                .unwrap()
                .unwrap();
            let prompts = source.prompts.into_inner();
            assert_eq!(prompts.len(), 8);
            for (index, prompt) in prompts.iter().enumerate() {
                let has_clue = [2, 4, 6].contains(&index);
                assert_eq!(prompt.contains("Earlier descriptions"), has_clue, "request {index}");
                assert_eq!(prompt.contains("\nc2 | c1\n"), has_clue, "request {index}");
                assert_eq!(
                    prompt.contains("Unnamed characters first recorded in the preceding group: c2\n"),
                    index == 2,
                    "request {index}"
                );
                assert_eq!(prompt.contains("Unnamed characters first recorded"), index == 2, "request {index}");
                if has_clue {
                    assert!(!prompt.contains(ADA_WITH_GUIDE), "request {index} repeated earlier prose");
                }
            }
            assert_eq!(rejected, [0, 1, 0, 0]);
            assert_eq!(data.counts, [3, 0, 0, 1]);
            assert!(!data.events.iter().any(|event| matches!(&event.body, EventBody::Relation { .. })));
            let event = data.events.last().unwrap();
            assert_eq!((event.chapter, &event.at), (4, &story.blocks[30].at));
            if reference == "new1" {
                assert!(matches!(&event.body, EventBody::Introduced { entity, .. } if entity == "c4"));
            } else {
                assert!(matches!(&event.body, EventBody::Appeared { entity } if entity == "c2"));
            }
        }
    }

    #[test]
    fn all_survivors_reach_both_checks() {
        let source = capture();
        let mut progress = Vec::new();
        let data = groups("story", "lock", &story("The Lock", "The watch retired."), &source, None, &mut |group| {
            progress.push((
                group.id.to_owned(),
                group.number,
                group.seconds,
                group.cost_usd,
                group.kept,
                group.rejected,
            ));
        })
        .unwrap()
        .expect("41 blocks have four groups");
        let prompts = source.prompts.into_inner();
        assert!(!prompts[0].contains("c1 | The ferryman"));
        assert!(prompts[1..=6].iter().all(|p| p.contains("c1 | The ferryman")));
        assert!(prompts[7].contains("c1 | Jonas Vale | The ferryman"));
        assert!(prompts[7].contains("c2 | Inez Reed"));
        assert_eq!(data.counts, [1, 0, 0, 4]);
        assert!(matches!(
            &data.events.last().unwrap().body,
            EventBody::Relation { from, to, .. } if from == "c1" && to == "c2"
        ));
        assert_eq!(progress[3], ("lock".into(), 4, 0.0, None, 3, 0));

        let mut ordinary = Roster::new();
        let one = chapter("", &[INTRO]);
        assert!(check(&mut ordinary, &one, &introduction()).rejected.is_empty());
        let four = ChapterText { number: 4, ..chapter("", &[LATE_NAME, FRIEND]) };
        assert!(!prompt(&ordinary, &four).contains("c1 | The ferryman"));
        assert!(ordinary.listed(&four).is_empty());
    }

    fn rejected_by_both(note: &str) -> [String; 2] {
        let relation = json!({ "from": "c1", "to": "c2", "kind": "friend", "note": note, "evidence": REPEATED });
        [json!({ "relations": [relation] }).to_string(), json!({ "relations": [relation] }).to_string()]
    }

    fn reply_files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(dir.join("replies"))
            .unwrap()
            .map(|file| {
                let file = file.unwrap();
                (file.file_name().into_string().unwrap(), fs::read(file.path()).unwrap())
            })
            .collect()
    }

    #[test]
    fn cache_and_rejections_are_separate() {
        let baseline = TempDir::new().unwrap();
        let cache = TempDir::new().unwrap();
        let chapter = chapter("Same title", &[REPEATED; 21]);
        let ordinary = |backend: &Replay, dir: &Path| {
            extract_chapters(
                record("key-a", "Same title", "en", backend, "2026-12-29T00:00:00Z"),
                vec![],
                std::slice::from_ref(&chapter),
                backend,
                Some(dir),
                &mut |_| {},
            )
            .unwrap()
            .chapters
        };
        let whole_chapter = || Replay::new(rejected_by_both("whole chapter").into());
        let expected = ordinary(&whole_chapter(), baseline.path());
        assert_eq!(ordinary(&whole_chapter(), cache.path()), expected);

        for (key, id) in [("key-a", "first"), ("key-b", "second")] {
            let backend = Replay::new([rejected_by_both("first group"), rejected_by_both("second group")].concat());
            let data = groups(key, id, &chapter, &backend, Some(cache.path()), &mut |_| {}).unwrap().unwrap();
            assert_eq!(backend.remaining(), 0);
            assert_eq!(data.counts, [0, 0]);
            let parent = cache.path().join(key).join("provisional/v1-10");
            for (number, file) in [("1", "001.json"), ("2", "002.json")] {
                let dir = parent.join(number);
                assert_eq!(reply_files(&dir).len(), 2);
                let report: Value =
                    serde_json::from_slice(&fs::read(dir.join("rejected").join(file)).unwrap()).unwrap();
                assert_eq!(report["rejected"][0]["call"], "first");
                assert_eq!(report["rejected"][1]["call"], "reveal");
            }
        }

        let ordinary_dir = cache.path().join("key-a");
        let baseline_dir = baseline.path().join("key-a");
        assert_eq!(reply_files(&ordinary_dir), reply_files(&baseline_dir));
        assert_eq!(
            fs::read(ordinary_dir.join("rejected/001.json")).unwrap(),
            fs::read(baseline_dir.join("rejected/001.json")).unwrap()
        );
        assert_eq!(ordinary(&Replay::new(vec![]), cache.path()), expected);
    }

    #[test]
    fn a_failed_pass_resumes_at_that_pass() {
        let cache = TempDir::new().unwrap();
        let chapter = chapter("Same title", &[REPEATED; 21]);
        let parent = cache.path().join("key/provisional/v1-10");
        let first_report = parent.join("1/rejected/001.json");
        let second_report = parent.join("2/rejected/002.json");
        let run = |backend: &Replay, finished: &mut Vec<u32>| {
            groups("key", "lock", &chapter, backend, Some(cache.path()), &mut |group| finished.push(group.number))
        };
        let failed = |error: Error, pass: &str| {
            let Error::Model(message) = error else { panic!("{error:?}") };
            for text in ["\"lock\"", "group 2", "10..20", pass, "tried twice"] {
                assert!(message.contains(text), "{message}");
            }
        };

        let mut finished = Vec::new();
        let mut replies = rejected_by_both("earlier group").to_vec();
        let [first, reveal] = rejected_by_both("resumed group");
        replies.extend(["invalid".into(), "invalid".into()]);
        let backend = Replay::new(replies);
        failed(run(&backend, &mut finished).unwrap_err(), "first call");
        assert_eq!(backend.remaining(), 0);
        assert_eq!(finished, [1]);
        let earlier = fs::read(&first_report).unwrap();
        assert!(!second_report.exists());

        finished.clear();
        let backend = Replay::new(vec![first, "invalid".into(), "invalid".into()]);
        failed(run(&backend, &mut finished).unwrap_err(), "reveal call");
        assert_eq!(backend.remaining(), 0);
        assert_eq!(finished, [1]);
        assert_eq!(fs::read(&first_report).unwrap(), earlier);
        assert!(!second_report.exists());

        finished.clear();
        let backend = Replay::new(vec![reveal]);
        let completed = run(&backend, &mut finished).unwrap().unwrap();
        assert_eq!(backend.remaining(), 0);
        assert_eq!(finished, [1, 2]);
        assert_eq!(completed.counts, [0, 0]);
        assert_eq!(fs::read(&first_report).unwrap(), earlier);
        let latest = fs::read(&second_report).unwrap();
        let report: Value = serde_json::from_slice(&latest).unwrap();
        assert_eq!(report["rejected"].as_array().unwrap().len(), 2);

        finished.clear();
        let backend = Replay::new(vec![]);
        assert_eq!(run(&backend, &mut finished).unwrap(), Some(completed));
        let remaining_calls = backend.remaining();
        assert_eq!(remaining_calls, 0);
        assert_eq!(finished, [1, 2]);
        assert_eq!(fs::read(first_report).unwrap(), earlier);
        assert_eq!(fs::read(second_report).unwrap(), latest);
    }

    fn cache_failure(dir: &Path, backend: &dyn Backend) -> Error {
        groups("key", "lock", &chapter("", &[REPEATED; 11]), backend, Some(dir), &mut |_| {
            panic!("an unfinished group reported progress");
        })
        .unwrap_err()
    }

    fn assert_cache_io(error: Error, operation: &str, original: &io::Error) {
        let Error::Io(error) = error else { panic!("{error:?}") };
        let message = error.to_string();
        for text in ["story \"lock\"", "group 1", "0..10", operation, &original.to_string()] {
            assert!(message.contains(text), "{message:?} lacks {text:?}");
        }
        assert_eq!(error.kind(), original.kind());
        let cause = std::error::Error::source(&error).unwrap().downcast_ref::<io::Error>().unwrap();
        assert_eq!(cause.kind(), original.kind());
        assert_eq!(cause.raw_os_error(), original.raw_os_error());
        assert_eq!(cause.to_string(), original.to_string());
    }

    #[test]
    fn first_call_cache_read_failure_names_the_group_and_pass() {
        let cache = TempDir::new().unwrap();
        let group = cache.path().join("key/provisional/v1-10/1");
        fs::create_dir_all(&group).unwrap();
        fs::write(group.join("replies"), "").unwrap();
        let original = fs::read(group.join("replies/reply.json")).unwrap_err();
        let replay = Replay::new(vec!["{}".into()]);
        assert_cache_io(cache_failure(cache.path(), &replay), "first call: read cached reply", &original);
        assert_eq!(replay.remaining(), 1);

        fs::write(cache.path().join("key/replies"), "").unwrap();
        let ordinary = extract_chapters(
            record("key", "The Lock", "en", &replay, "2026-12-29T00:00:00Z"),
            vec![],
            &[chapter("The Lock", &[REPEATED; 11])],
            &replay,
            Some(cache.path()),
            &mut |_| {},
        )
        .unwrap_err();
        let Error::Io(ordinary) = ordinary else { panic!("{ordinary:?}") };
        assert_eq!(ordinary.to_string(), original.to_string());
        assert_eq!(ordinary.raw_os_error(), original.raw_os_error());
    }

    #[test]
    fn reveal_call_cache_write_failure_names_the_group_and_pass() {
        #[derive(Debug)]
        struct ObstructWrite<'a>(&'a Path);

        impl Backend for ObstructWrite<'_> {
            fn name(&self) -> &str {
                "replay"
            }

            fn model(&self) -> &str {
                "none"
            }

            fn call(&self, request: &Request<'_>) -> Result<Reply> {
                assert!(request.user.contains("The reader has just finished this chapter."));
                // The reveal's cache read has already missed; obstruct only the write.
                fs::rename(self.0, self.0.with_file_name("earlier-replies")).unwrap();
                fs::write(self.0, "").unwrap();
                Replay::new(vec!["{}".into()]).call(request)
            }
        }

        let cache = TempDir::new().unwrap();
        let replies = cache.path().join("key/provisional/v1-10/1/replies");
        let seed = Replay::new(vec!["{}".into()]);
        assert!(matches!(cache_failure(cache.path(), &seed), Error::Model(message) if message.contains("reveal call")));
        let error = cache_failure(cache.path(), &ObstructWrite(&replies));
        let original = fs::create_dir_all(replies).unwrap_err();
        assert_cache_io(error, "reveal call: write cached reply", &original);
    }

    #[test]
    fn rejection_report_write_failure_names_the_group_and_operation() {
        let cache = TempDir::new().unwrap();
        let group = cache.path().join("key/provisional/v1-10/1");
        fs::create_dir_all(&group).unwrap();
        let rejected = group.join("rejected");
        fs::write(&rejected, "").unwrap();
        let original = fs::create_dir_all(rejected).unwrap_err();
        let replay = Replay::new(rejected_by_both("the joint report").into());
        assert_cache_io(cache_failure(cache.path(), &replay), "write rejection report", &original);
        assert_eq!(replay.remaining(), 0);
        assert_eq!(reply_files(&group).len(), 2);
    }
}

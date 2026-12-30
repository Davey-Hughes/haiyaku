//! The look-up of the characters a text names at its start or at a tap, over casts of invented names.

mod common;

use std::ops::Range;

use NamePart::{Given, Surname, Whole};
use common::{db, keeper, keepers_links, keepers_logs, keepers_return};
use haiyaku::fold::{Cast, EntityKey, fold_book};
use haiyaku::log::{BookLog, Event, EventBody, Name, Position, Sex};
use haiyaku::store::write_book;
use haiyaku::{
    LocatedMention, NamePart, Scope, TapMatches, cast_at, characters_named, characters_named_at, fold_series,
};

/// The cast of [`keeper`]'s book with these events in place of its own, each given with its chapter, for a reader
/// who has finished chapter 3.
fn cast_of(bodies: Vec<(u32, EventBody)>) -> Cast {
    let events = bodies.into_iter().zip(1..).map(|((chapter, body), seq)| Event {
        seq,
        chapter,
        at: Position { document: chapter, block: seq },
        quote: format!("quote {seq}"),
        body,
    });
    fold_book(&BookLog { events: events.collect(), ..keeper() }, 3)
}

/// What `text` names in `cast`: each mention as its character's id, the part that matched, the text of the
/// name that matched or carries that part, and the length of the match.
fn found<'a>(cast: &'a Cast, text: &str) -> Vec<(&'a str, NamePart, &'a str, usize)> {
    characters_named(cast, text)
        .into_iter()
        .map(|mention| (mention.character.key.id.as_str(), mention.part, mention.name.text.as_str(), mention.len))
        .collect()
}

fn name(text: &str, given: Option<&str>, surname: Option<&str>) -> Name {
    Name {
        text: text.into(),
        given: given.map(Into::into),
        surname: surname.map(Into::into),
        title: None,
        title_sex: None,
    }
}

fn titled(title: &str, title_sex: Option<Sex>, name: Name) -> Name {
    Name { title: Some(title.into()), title_sex, ..name }
}

fn introduced(entity: &str, name: Name) -> EventBody {
    EventBody::Introduced { entity: entity.into(), name }
}

fn alias(entity: &str, name: Name) -> EventBody {
    EventBody::Alias { entity: entity.into(), name }
}

fn appeared(entity: &str) -> EventBody {
    EventBody::Appeared { entity: entity.into() }
}

/// Ada is last seen in chapter 3, Ned in 2 and the others in 1. Ned Marsh shares his given name with Ned Hale
/// and his surname with Ada; "the keeper", "Father" and "Professor" are descriptions.
fn english() -> Cast {
    cast_of(vec![
        (1, introduced("ned", name("Ned Marsh", Some("Ned"), Some("Marsh")))),
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (1, introduced("neddy", name("Ned Hale", Some("Ned"), Some("Hale")))),
        (1, introduced("bill", name("Bill Reed", Some("Bill"), Some("Reed")))),
        (1, introduced("ron", name("Ron", Some("Ron"), None))),
        (1, introduced("keeper", name("the keeper", None, None))),
        (1, introduced("father", name("Father", None, None))),
        (1, introduced("professor", titled("Professor", None, name("Professor", None, None)))),
        (2, alias("ned", titled("Mr.", Some(Sex::Male), name("Mr. Marsh", None, Some("Marsh"))))),
        (3, appeared("ada")),
    ])
}

/// Ada is last seen in chapter 3, Ned in 2 and the others in 1. Ada and Ned share a surname, 단's given name and
/// 한's surname are one syllable, and 엄마 is a description.
fn korean() -> Cast {
    cast_of(vec![
        (1, introduced("ada", name("에이다 모건", Some("에이다"), Some("모건")))),
        (1, introduced("ned", name("네드 모건", Some("네드"), Some("모건")))),
        (1, introduced("dan", name("단", Some("단"), None))),
        (1, introduced("han", titled("선장", None, name("한 선장", None, Some("한"))))),
        (1, introduced("mom", name("엄마", None, None))),
        (2, alias("ned", titled("씨", Some(Sex::Male), name("모건 씨", None, Some("모건"))))),
        (3, appeared("ada")),
    ])
}

fn located<'a>(matched: &LocatedMention<'a>) -> (&'a str, Range<usize>) {
    (matched.mention.character.key.id.as_str(), matched.start..matched.start + matched.mention.len)
}

fn direct<'a>(cast: &'a Cast, text: &str, offset: usize) -> (&'a str, Range<usize>) {
    let TapMatches::Direct(matched) = characters_named_at(cast, text, offset) else {
        panic!("expected a direct match at {offset} in {text:?}");
    };
    located(&matched)
}

fn choices<'a>(cast: &'a Cast, text: &str, offset: usize) -> Vec<&'a str> {
    let TapMatches::Possible(matches) = characters_named_at(cast, text, offset) else {
        panic!("expected possibilities at {offset} in {text:?}");
    };
    matches.iter().map(|matched| matched.mention.character.key.id.as_str()).collect()
}

#[test]
fn full_name_from_either_word() {
    for offset in [4, 8] {
        assert_eq!(direct(&english(), "… Ned Marsh", offset), ("ned", 4..13));
    }
}

#[test]
fn surname_choices() {
    assert_eq!(choices(&english(), "Marsh", 0), ["ada", "ned"]);
    assert_eq!(choices(&english(), "Ned. Marsh", 5), ["ada", "ned"]);
    assert_eq!(choices(&english(), "Marshes", 0), ["ada", "ned"]);
}

#[test]
fn particle_and_offset() {
    assert_eq!(direct(&korean(), "에이다 모건은", 10), ("ada", 0..16));
    for offset in [1, 3, 9, 16, 19, usize::MAX] {
        assert!(matches!(characters_named_at(&korean(), "에이다 모건은", offset), TapMatches::None));
    }
}

#[test]
fn before_full_name() {
    let mut events = vec![
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (1, alias("ada", name("Marsh", None, Some("Marsh")))),
    ];
    let cast = cast_of(events.clone());
    assert_eq!(choices(&cast, "Ned Marsh", 4), ["ada"]);
    assert_eq!(choices(&cast, "Marsh", 0), ["ada"]);
    assert_eq!(choices(&cast, "Marshes", 0), ["ada"]);
    let TapMatches::Possible(matches) = characters_named_at(&cast, "Marsh", 0) else {
        panic!("expected the whole surname alias to be a possibility");
    };
    assert_eq!(matches[0].mention.part, Whole);

    events.push((2, introduced("ned", name("Ned Marsh", Some("Ned"), Some("Marsh")))));
    assert_eq!(direct(&cast_of(events), "Ned Marsh", 4), ("ned", 0..9));
}

#[test]
fn stored_surname_plural_is_a_possibility_for_one_bearer() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (1, alias("ada", name("Marshes", None, Some("Marsh")))),
    ]);
    assert_eq!(choices(&cast, "Marshes", 0), ["ada"]);
    assert_eq!(found(&cast, "Marshes"), [("ada", Whole, "Marshes", 7)]);
}

#[test]
fn stored_korean_family_alias_keeps_the_surname_choices() {
    for (stored, len) in [("모건네", 9), ("모건네는", 12)] {
        let mut events = vec![
            (1, introduced("ada", name("에이다 모건", Some("에이다"), Some("모건")))),
            (1, alias("ada", name(stored, None, Some("모건")))),
        ];
        let one = cast_of(events.clone());
        events.push((2, introduced("ned", name("네드 모건", Some("네드"), Some("모건")))));
        let two = cast_of(events);

        for (cast, expected) in [(&two, &[("ned", 4..10), ("ada", 4..10)][..]), (&one, &[("ada", 4..10)][..])] {
            for text in ["모건네", "모건네는"] {
                let matches = characters_named_at(cast, &format!("… {text}"), 4);
                let TapMatches::Possible(matches) = matches else {
                    panic!("expected surname choices for {text} with stored {stored}, got {matches:?}");
                };
                assert_eq!(matches.iter().map(located).collect::<Vec<_>>(), expected);
                assert!(matches.iter().all(|matched| matched.mention.part == Surname));
            }
            assert_eq!(found(cast, stored), [("ada", Whole, stored, len)]);
            assert_eq!(found(cast, "모건네는"), [("ada", Whole, stored, len)]);
        }
        for text in ["모건네에게도", "모건네은", "모건네는도"] {
            assert_eq!(characters_named_at(&two, text, 0), TapMatches::None, "{stored}: {text}");
        }
    }
}

#[test]
fn explicit_korean_given_name_evidence_keeps_a_family_like_name_direct() {
    for (stored, given, len) in [("모건네", "네", 9), ("모건네는", "네는", 12)] {
        let cast = cast_of(vec![
            (1, introduced("ada", name(stored, Some(given), Some("모건")))),
            (2, introduced("ned", name("네드 모건", Some("네드"), Some("모건")))),
        ]);
        assert_eq!(direct(&cast, "모건네는", 0), ("ada", 0..len));
    }
}

#[test]
fn stored_korean_alias_without_a_valid_family_ending_is_an_exact_match() {
    for (stored, len) in [("모건네은", 12), ("모건으로", 12)] {
        let cast = cast_of(vec![
            (1, introduced("ada", name("에이다 모건", Some("에이다"), Some("모건")))),
            (1, alias("ada", name(stored, None, Some("모건")))),
            (2, introduced("ned", name("네드 모건", Some("네드"), Some("모건")))),
        ]);
        assert_eq!(direct(&cast, stored, 0), ("ada", 0..len));
    }
}

#[test]
fn stored_alias_of_run_on_surname_is_an_exact_match() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada A山", Some("Ada"), Some("A山")))),
        (1, alias("ada", name("A山s", None, Some("A山")))),
    ]);
    let matches = characters_named_at(&cast, "A山s", 0);
    let TapMatches::Direct(matched) = matches else {
        panic!("expected a direct match, got {matches:?}");
    };
    assert_eq!(matched.mention.part, Whole);
    assert_eq!(located(&matched), ("ada", 0..5));
}

#[test]
fn stored_surname_plural_keeps_all_bearers() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (1, alias("ada", name("Marshes", None, Some("Marsh")))),
        (2, introduced("ned", name("Ned Marsh", Some("Ned"), Some("Marsh")))),
    ]);
    assert_eq!(found(&cast, "Marshes"), [("ada", Whole, "Marshes", 7)]);
    assert_eq!(choices(&cast, "Marshes", 0), ["ned", "ada"]);
}

#[test]
fn stored_surname_plural_loses_to_a_true_exact_surname() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (1, alias("ada", name("Marshes", None, Some("Marsh")))),
        (2, introduced("cam", name("Cam Marshes", Some("Cam"), Some("Marshes")))),
    ]);
    assert_eq!(choices(&cast, "Marshes", 0), ["cam"]);
    assert_eq!(found(&cast, "Marshes"), [("cam", Surname, "Cam Marshes", 7), ("ada", Whole, "Marshes", 7)]);
}

#[test]
fn stored_surname_plural_of_several_words_keeps_all_bearers() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada Le Fay", Some("Ada"), Some("Le Fay")))),
        (1, alias("ada", name("Le Fays", None, Some("Le Fay")))),
        (2, introduced("ned", name("Ned Le Fay", Some("Ned"), Some("Le Fay")))),
    ]);
    for offset in [0, 3] {
        assert_eq!(choices(&cast, "Le Fays", offset), ["ned", "ada"]);
    }
    assert_eq!(found(&cast, "Le Fays"), [("ada", Whole, "Le Fays", 7)]);
}

#[test]
fn description_before_selection() {
    let descriptions = vec![
        (1, introduced("keeper", name("the keeper", None, None))),
        (1, alias("keeper", name("Ned Marsh arrived", None, None))),
    ];
    let cast = cast_of(descriptions.clone());
    assert!(matches!(characters_named_at(&cast, "the keeper", 4), TapMatches::None));
    assert!(matches!(characters_named_at(&cast, "Ned Marsh arrived", 4), TapMatches::None));

    let cast =
        cast_of([descriptions, vec![(1, introduced("ned", name("Ned Marsh", Some("Ned"), Some("Marsh"))))]].concat());
    assert_eq!(direct(&cast, "Ned Marsh arrived", 4), ("ned", 0..9));
    assert_eq!(found(&cast, "Ned Marsh arrived"), [("keeper", Whole, "Ned Marsh arrived", 17)]);
}

#[test]
fn equal_spans() {
    let cast = cast_of(vec![
        (1, introduced("elder", name("Lee Kim", Some("Lee"), Some("Kim")))),
        (1, introduced("younger", name("Lee Kim", Some("Lee"), Some("Kim")))),
        (1, introduced("sun", name("Kim Sun", Some("Kim"), Some("Sun")))),
        (1, alias("elder", name("Lee Kim", Some("Lee"), Some("Kim")))),
        (1, alias("elder", name("LEE KIM", Some("LEE"), Some("KIM")))),
        (1, alias("elder", name("Kim Sun", Some("Kim"), Some("Sun")))),
    ]);
    let TapMatches::Possible(matches) = characters_named_at(&cast, "Lee Kim Sun", 4) else {
        panic!("expected all tied characters");
    };
    assert_eq!(matches.iter().map(located).collect::<Vec<_>>(), [("elder", 0..7), ("younger", 0..7), ("sun", 4..11)]);
    assert_eq!(matches[0].mention.name.text, "Lee Kim");
}

#[test]
fn a_whole_name_and_a_given_name() {
    let e = english();
    assert_eq!(found(&e, "Ada Marsh climbed the stair."), [("ada", Whole, "Ada Marsh", 9)]);
    assert_eq!(found(&e, "Ada climbed"), [("ada", Given, "Ada Marsh", 3)]);
}

#[test]
fn a_shared_surname_finds_everyone_most_recent_first() {
    assert_eq!(
        found(&english(), "Marsh nodded."),
        [("ada", Surname, "Ada Marsh", 5), ("ned", Surname, "Ned Marsh", 5)]
    );
}

#[test]
fn a_possessive() {
    let e = english();
    assert_eq!(found(&e, "Ada's lamp"), [("ada", Given, "Ada Marsh", 3)]);
    assert_eq!(found(&e, "Ada Marsh's lamp"), [("ada", Whole, "Ada Marsh", 9)]);
}

#[test]
fn a_title_tapped_with_the_name_matches_as_a_whole() {
    assert_eq!(found(&english(), "Mr. Marsh rowed out."), [("ned", Whole, "Mr. Marsh", 9)]);
}

#[test]
fn a_name_does_not_match_the_start_of_a_longer_word() {
    let e = english();
    assert_eq!(found(&e, "Ronald came"), []);
    assert_eq!(found(&e, "Ron came"), [("ron", Whole, "Ron", 3)]);
}

#[test]
fn the_longest_match_wins() {
    let e = english();
    assert_eq!(found(&e, "Ned Marsh and Ada"), [("ned", Whole, "Ned Marsh", 9)]);
    assert_eq!(found(&e, "Ned came"), [("ned", Given, "Ned Marsh", 3), ("neddy", Given, "Ned Hale", 3)]);
}

#[test]
fn of_as_many_words_the_match_that_covers_more_wins() {
    // Written without spaces, a full name and its surname alone are both one word.
    let cast = cast_of(vec![
        (1, introduced("taro", name("山田太郎", Some("太郎"), Some("山田")))),
        (1, introduced("hanako", name("山田花子", Some("花子"), Some("山田")))),
    ]);
    assert_eq!(found(&cast, "山田太郎は笑った"), [("taro", Whole, "山田太郎", 12)]);
    assert_eq!(found(&cast, "山田は笑った"), [("taro", Surname, "山田太郎", 6), ("hanako", Surname, "山田花子", 6)]);
}

#[test]
fn a_one_word_match_keeps_the_names_case() {
    let e = english();
    assert_eq!(found(&e, "marsh birds"), []);
    assert_eq!(found(&e, "bill of sale"), []);
    assert_eq!(found(&e, "reed beds"), []);
    assert_eq!(found(&e, "Reed"), [("bill", Surname, "Bill Reed", 4)]);
}

#[test]
fn a_surname_is_matched_as_the_name_writes_it() {
    // The label is in another case than the name.
    let cast = cast_of(vec![(1, introduced("mcg", name("Ada McGregor", Some("Ada"), Some("Mcgregor"))))]);
    assert_eq!(found(&cast, "McGregor nodded"), [("mcg", Surname, "Ada McGregor", 8)]);
    assert_eq!(found(&cast, "McGregors"), [("mcg", Surname, "Ada McGregor", 9)]);
    assert_eq!(found(&cast, "Mcgregor"), []);
}

#[test]
fn a_label_that_is_no_run_of_the_names_words_is_not_tried() {
    // "Ada" lies inside the name, but only as part of the word "Adam".
    let cast = cast_of(vec![(1, introduced("adam", name("Adam Reed", Some("Ada"), Some("Reed"))))]);
    assert_eq!(found(&cast, "Ada came"), []);
    assert_eq!(found(&cast, "Reed"), [("adam", Surname, "Adam Reed", 4)]);
    assert_eq!(found(&cast, "Adam Reed"), [("adam", Whole, "Adam Reed", 9)]);
}

#[test]
fn a_label_inside_a_word_of_kana_or_han_is_tried_as_written() {
    // Japanese writes a name's parts without a space, so 太郎 is no word of 山田太郎.
    let cast = cast_of(vec![(1, introduced("taro", name("山田太郎", Some("太郎"), Some("山田"))))]);
    assert_eq!(found(&cast, "太郎は"), [("taro", Given, "山田太郎", 6)]);
}

#[test]
fn a_word_in_capitals_is_any_case() {
    let e = english();
    assert_eq!(found(&e, "MARSH!"), [("ada", Surname, "Ada Marsh", 5), ("ned", Surname, "Ned Marsh", 5)]);
    assert_eq!(found(&e, "BILL"), [("bill", Given, "Bill Reed", 4)]);
    assert_eq!(found(&e, "ADA MARSH"), [("ada", Whole, "Ada Marsh", 9)]);
}

#[test]
fn a_description_matches_as_a_whole() {
    let e = english();
    assert_eq!(found(&e, "the keeper climbed"), [("keeper", Whole, "the keeper", 10)]);
    assert_eq!(found(&e, "The Keeper"), [("keeper", Whole, "the keeper", 10)]);
}

#[test]
fn a_one_word_description_does_not_match() {
    let e = english();
    assert_eq!(found(&e, "Father said"), []);
    assert_eq!(found(&e, "Professor said"), []);
    assert_eq!(found(&korean(), "엄마가 웃었다"), []);
}

#[test]
fn a_text_that_names_nobody() {
    assert_eq!(found(&english(), "The tide came in."), []);
}

#[test]
fn a_korean_name_takes_a_particle() {
    let k = korean();
    assert_eq!(found(&k, "에이다는 웃었다"), [("ada", Given, "에이다 모건", 9)]);
    assert_eq!(found(&k, "에이다 모건이 웃었다"), [("ada", Whole, "에이다 모건", 16)]);
}

#[test]
fn a_korean_title_after_the_name() {
    assert_eq!(found(&korean(), "모건 씨는"), [("ned", Whole, "모건 씨", 10)]);
}

#[test]
fn a_korean_surname_alone() {
    assert_eq!(found(&korean(), "모건이"), [("ada", Surname, "에이다 모건", 6), ("ned", Surname, "네드 모건", 6)]);
}

#[test]
fn a_one_syllable_surname_does_not_match_alone() {
    let k = korean();
    assert_eq!(found(&k, "한은"), []);
    assert_eq!(found(&k, "한숨을 쉬었다"), []);
    assert_eq!(found(&k, "한 선장은"), [("han", Whole, "한 선장", 10)]);
}

#[test]
fn a_one_word_name_that_is_a_one_syllable_surname_does_not_match_alone() {
    let cast = cast_of(vec![
        (1, introduced("han", titled("선장", None, name("한 선장", None, Some("한"))))),
        (1, alias("han", name("한", None, Some("한")))),
    ]);
    assert_eq!(found(&cast, "한은"), []);
    assert_eq!(found(&cast, "한 사람"), []);
    assert_eq!(found(&cast, "한 선장은"), [("han", Whole, "한 선장", 10)]);
}

#[test]
fn a_one_syllable_given_name_takes_a_particle() {
    assert_eq!(found(&korean(), "단은"), [("dan", Whole, "단", 3)]);
}

#[test]
fn a_one_syllable_given_name_runs_into_nothing_but_particles() {
    let k = korean();
    assert_eq!(found(&k, "단지 웃었다"), []);
    assert_eq!(found(&k, "단단히"), []);
}

#[test]
fn a_particle_agrees_with_the_syllable_before_it() {
    let k = korean();
    assert_eq!(found(&k, "단는"), []);
    assert_eq!(found(&k, "에이다은"), []);
}

#[test]
fn two_particles_at_most() {
    let k = korean();
    assert_eq!(found(&k, "에이다에게는"), [("ada", Given, "에이다 모건", 9)]);
    assert_eq!(found(&k, "에이다에게도만"), []);
}

#[test]
fn a_vocative_and_a_contraction_are_particles() {
    let k = korean();
    // 아 calls a name that ends in a final consonant, as 야 calls one that does not.
    assert_eq!(found(&k, "단아, 이리 와"), [("dan", Whole, "단", 3)]);
    assert_eq!(found(&k, "에이다아"), []);
    assert_eq!(found(&k, "에이다에겐"), [("ada", Given, "에이다 모건", 9)]);
    assert_eq!(found(&k, "에이다한텐"), [("ada", Given, "에이다 모건", 9)]);
}

#[test]
fn a_family_by_its_plural_surname() {
    let (e, k) = (english(), korean());
    assert_eq!(found(&e, "Marshes came"), [("ada", Surname, "Ada Marsh", 7), ("ned", Surname, "Ned Marsh", 7)]);
    assert_eq!(found(&e, "Reeds' boat"), [("bill", Surname, "Bill Reed", 5)]);
    assert_eq!(found(&e, "MARSHES"), [("ada", Surname, "Ada Marsh", 7), ("ned", Surname, "Ned Marsh", 7)]);
    assert_eq!(found(&e, "marshes"), []);
    assert_eq!(found(&k, "모건네"), [("ada", Surname, "에이다 모건", 6), ("ned", Surname, "네드 모건", 6)]);
}

#[test]
fn a_family_takes_es_only_after_s_x_z_ch_or_sh() {
    let cast = cast_of(vec![(1, introduced("holm", name("Ann Holm", Some("Ann"), Some("Holm"))))]);
    assert_eq!(found(&cast, "Holmes"), []);
    assert_eq!(found(&cast, "Holms"), [("holm", Surname, "Ann Holm", 5)]);
}

#[test]
fn a_surname_as_written_beats_a_familys_plural_of_as_many_bytes() {
    let cast = cast_of(vec![
        (1, introduced("tom", name("Tom Field", Some("Tom"), Some("Field")))),
        (1, introduced("ann", name("Ann Fields", Some("Ann"), Some("Fields")))),
    ]);
    assert_eq!(found(&cast, "Fields said"), [("ann", Surname, "Ann Fields", 6)]);
    assert_eq!(found(&cast, "Field said"), [("tom", Surname, "Tom Field", 5)]);
}

#[test]
fn a_given_name_names_no_family() {
    assert_eq!(found(&english(), "Adas"), []);
}

#[test]
fn kana_or_han_runs_on_as_extraction_has_it() {
    let nana = cast_of(vec![(1, introduced("nana", name("奈々", Some("奈々"), None)))]);
    assert_eq!(found(&nana, "奈々は灯台へ行った。"), [("nana", Whole, "奈々", 6)]);
}

#[test]
fn a_name_given_after_the_reader_does_not_match() {
    let mut conn = db();
    let log = keeper();
    write_book(&mut conn, &log).unwrap();
    let at = |document| cast_at(&conn, &log.book.sha256, document, &Scope::Book).unwrap();

    let in_two = at("c2.xhtml");
    assert_eq!(found(&in_two, "Ada Marsh"), []);
    assert_eq!(found(&in_two, "Ada"), []);
    assert_eq!(found(&in_two, "the keeper"), [("ada", Whole, "the keeper", 10)]);
    let in_three = at("c3.xhtml");
    assert_eq!(found(&in_three, "Ada"), [("ada", Given, "Ada Marsh", 3)]);
    assert_eq!(found(&in_three, "Tom Reed"), []);
    assert_eq!(found(&at("back.xhtml"), "Tom Reed"), [("tom", Whole, "Tom Reed", 8)]);
}

#[test]
fn most_recently_seen_first_by_the_order_of_the_books() {
    let (first, second) = (keeper().book.sha256, keepers_return().book.sha256);
    let ada = |book: &str| EntityKey { book: book.into(), id: "ada".into() };
    let named = |logs: &[BookLog]| -> Vec<EntityKey> {
        let cast = fold_series(logs, None, &[]);
        characters_named(&cast, "Ada").into_iter().map(|mention| mention.character.key.clone()).collect()
    };
    // The first book's Ada is last seen in its chapter 3, the second's in its chapter 2: neither the hash order
    // nor the chapter number alone gives both orders.
    assert_eq!(named(&[keeper(), keepers_return()]), [ada(&second), ada(&first)]);
    assert_eq!(named(&[keepers_return(), keeper()]), [ada(&first), ada(&second)]);
}

#[test]
fn two_characters_of_one_full_name_both_come_back() {
    let cast = cast_of(vec![
        (1, introduced("elder", name("Tom Reed", Some("Tom"), Some("Reed")))),
        (2, introduced("younger", name("Tom Reed", Some("Tom"), Some("Reed")))),
    ]);
    assert_eq!(found(&cast, "Tom Reed"), [("younger", Whole, "Tom Reed", 8), ("elder", Whole, "Tom Reed", 8)]);
}

#[test]
fn characters_last_seen_in_one_chapter_keep_the_casts_order() {
    // Tom is introduced before Bill, against the order of their ids.
    let cast = cast_of(vec![
        (1, introduced("tom", name("Tom Reed", Some("Tom"), Some("Reed")))),
        (1, introduced("bill", name("Bill Reed", Some("Bill"), Some("Reed")))),
    ]);
    assert_eq!(found(&cast, "Reed"), [("tom", Surname, "Tom Reed", 4), ("bill", Surname, "Bill Reed", 4)]);
}

#[test]
fn a_merged_characters_name_finds_the_survivor() {
    assert_eq!(found(&fold_book(&keeper(), 3), "the stranger"), [("tom", Whole, "the stranger", 12)]);

    let series = fold_series(&keepers_logs(), None, &keepers_links());
    let tom = EntityKey { book: keeper().book.sha256, id: "tom".into() };
    let named: Vec<_> = characters_named(&series, "the old sailor")
        .into_iter()
        .map(|mention| (&mention.character.key, mention.part, mention.name.text.as_str(), mention.len))
        .collect();
    assert_eq!(named, [(&tom, Whole, "the old sailor", 14)]);
}

#[test]
fn a_character_comes_back_once() {
    let cast = cast_of(vec![
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
        (2, alias("ada", name("Ada", Some("Ada"), None))),
    ]);
    assert_eq!(found(&cast, "Ada"), [("ada", Whole, "Ada", 3)]);
}

#[test]
fn punctuation_before_the_name_is_passed_over() {
    let e = english();
    assert_eq!(found(&e, "\u{201c}Ada,\u{201d} she said"), [("ada", Given, "Ada Marsh", 6)]);
    assert_eq!(found(&e, "  Ada"), [("ada", Given, "Ada Marsh", 5)]);
}

#[test]
fn no_word_names_nobody() {
    let cast = cast_of(vec![
        (1, introduced("dash", name("\u{2014}", Some("\u{2014}"), None))),
        (1, introduced("ada", name("Ada Marsh", Some("Ada"), Some("Marsh")))),
    ]);
    assert_eq!(found(&cast, ""), []);
    assert_eq!(found(&cast, "\u{2014} !"), []);
    assert_eq!(found(&cast, "\u{2014} Ada"), [("ada", Given, "Ada Marsh", 7)]);
}

#[test]
fn a_name_with_an_apostrophe_is_two_words() {
    let cast = cast_of(vec![(1, introduced("bran", name("Bran O'Dell", Some("Bran"), Some("O'Dell"))))]);
    assert_eq!(found(&cast, "O'Dell's boat"), [("bran", Surname, "Bran O'Dell", 6)]);
    assert_eq!(found(&cast, "o'dell"), [("bran", Surname, "Bran O'Dell", 6)]);
    assert_eq!(found(&cast, "O\u{2019}Dell"), [("bran", Surname, "Bran O'Dell", 8)]);
    assert_eq!(found(&cast, "Bran O'Dell"), [("bran", Whole, "Bran O'Dell", 11)]);
}

#[test]
fn a_family_by_the_plural_of_a_surname_of_two_words() {
    let cast = cast_of(vec![(1, introduced("bran", name("Bran O'Dell", Some("Bran"), Some("O'Dell"))))]);
    assert_eq!(found(&cast, "O'Dells' boat"), [("bran", Surname, "Bran O'Dell", 7)]);
    assert_eq!(found(&cast, "o'dells"), [("bran", Surname, "Bran O'Dell", 7)]);
    assert_eq!(found(&cast, "O'Dellses"), []);
}

#[test]
fn a_name_stops_at_a_mark_between_its_words() {
    let e = english();
    let every_ned = [("ned", Given, "Ned Marsh", 3), ("neddy", Given, "Ned Hale", 3)];
    for text in [
        "Ned. Marsh is waiting",
        "Ned, Marsh",
        "Ned; Marsh",
        "Ned: Marsh",
        "Ned! Marsh",
        "Ned? Marsh",
        "Ned,\u{201d} Marsh",
        "Ned\u{2019} Marsh",
        "Ned' Marsh",
        "Ned\u{2014}Marsh",
        "Ned\u{2026} Marsh",
        "Ned) Marsh",
        "Ned (Marsh",
        "Ned.\nMarsh",
    ] {
        assert_eq!(found(&e, text), every_ned, "{text:?}");
    }
    assert_eq!(found(&e, "Ned Marsh. Then"), [("ned", Whole, "Ned Marsh", 9)]);
}

#[test]
fn white_space_of_any_kind_and_characters_that_print_nothing_are_no_mark() {
    let e = english();
    assert_eq!(found(&e, "Ned\nMarsh"), [("ned", Whole, "Ned Marsh", 9)]);
    assert_eq!(found(&e, "Ned\u{a0}Marsh"), [("ned", Whole, "Ned Marsh", 10)]);
    for c in [
        '\u{ad}',
        '\u{34f}',
        '\u{61c}',
        '\u{17b4}',
        '\u{180b}',
        '\u{200b}',
        '\u{200c}',
        '\u{200d}',
        '\u{200e}',
        '\u{202a}',
        '\u{2060}',
        '\u{2066}',
        '\u{fe0f}',
        '\u{feff}',
        '\u{fff0}',
        '\u{1bca0}',
        '\u{1d173}',
        '\u{e0001}',
        '\u{e0100}',
    ] {
        // A letter would join "Ned" as one word and test nothing about the gap.
        assert!(!c.is_alphanumeric(), "{c:?}");
        let text = format!("Ned{c} Marsh");
        assert_eq!(found(&e, &text), [("ned", Whole, "Ned Marsh", 3 + c.len_utf8() + 1 + 5)], "{c:?}");
    }
    assert_eq!(found(&e, "Mr.\u{a0}Marsh"), [("ned", Whole, "Mr. Marsh", 10)]);
}

#[test]
fn a_title_keeps_its_full_stop_and_may_go_without_it() {
    let e = english();
    assert_eq!(found(&e, "Mr Marsh rowed out."), [("ned", Whole, "Mr. Marsh", 8)]);
    assert_eq!(found(&e, "Mr, Marsh"), []);
    let without =
        cast_of(vec![(1, introduced("ned", titled("Mr", Some(Sex::Male), name("Mr Marsh", None, Some("Marsh")))))]);
    assert_eq!(found(&without, "Mr Marsh"), [("ned", Whole, "Mr Marsh", 8)]);
    assert_eq!(found(&without, "Mr. Marsh"), []);
}

#[test]
fn a_text_may_hold_some_of_the_marks_the_name_holds_in_their_order() {
    let doc = cast_of(vec![(1, introduced("doc", name("Dr. \u{201c}Doc\u{201d} Holt", None, Some("Holt"))))]);
    assert_eq!(found(&doc, "Dr \u{201c}Doc\u{201d} Holt"), [("doc", Whole, "Dr. \u{201c}Doc\u{201d} Holt", 17)]);
    assert_eq!(found(&doc, "Dr. Doc Holt"), [("doc", Whole, "Dr. \u{201c}Doc\u{201d} Holt", 12)]);
    assert_eq!(found(&doc, "Dr, \u{201c}Doc\u{201d} Holt"), []);
    assert_eq!(found(&doc, "Dr\u{201c}. Doc Holt"), []);
}

#[test]
fn initials_keep_their_full_stops() {
    let cast = cast_of(vec![(1, introduced("reed", name("J. R. Reed", None, Some("Reed"))))]);
    assert_eq!(found(&cast, "J. R. Reed came"), [("reed", Whole, "J. R. Reed", 10)]);
    assert_eq!(found(&cast, "J.R. Reed came"), [("reed", Whole, "J. R. Reed", 9)]);
    assert_eq!(found(&cast, "J R Reed came"), [("reed", Whole, "J. R. Reed", 8)]);
    assert_eq!(found(&cast, "J, R. Reed"), []);
}

#[test]
fn a_hyphen_or_a_quotation_mark_the_name_holds_matches_in_any_of_its_forms() {
    let mary = cast_of(vec![(1, introduced("mary", name("Mary-Jane Holt", Some("Mary-Jane"), Some("Holt"))))]);
    assert_eq!(found(&mary, "Mary\u{2010}Jane came"), [("mary", Given, "Mary-Jane Holt", 11)]);
    assert_eq!(found(&mary, "Mary\u{2011}Jane came"), [("mary", Given, "Mary-Jane Holt", 11)]);
    assert_eq!(found(&mary, "Mary Jane came"), [("mary", Given, "Mary-Jane Holt", 9)]);
    assert_eq!(found(&mary, "Mary\u{2014}Jane came"), []);
    let hook = cast_of(vec![(1, introduced("hook", name("Ned \u{201c}Hook\u{201d} Hale", Some("Ned"), Some("Hale"))))]);
    assert_eq!(found(&hook, "Ned \"Hook\" Hale"), [("hook", Whole, "Ned \u{201c}Hook\u{201d} Hale", 15)]);
    let single =
        cast_of(vec![(1, introduced("hook", name("Ned \u{2018}Hook\u{2019} Hale", Some("Ned"), Some("Hale"))))]);
    assert_eq!(found(&single, "Ned 'Hook' Hale"), [("hook", Whole, "Ned \u{2018}Hook\u{2019} Hale", 15)]);
}

#[test]
fn a_surname_of_two_words_stops_at_a_mark_between_them() {
    let cast = cast_of(vec![(1, introduced("fay", name("Morgan Le Fay", Some("Morgan"), Some("Le Fay"))))]);
    assert_eq!(found(&cast, "Le Fay sang"), [("fay", Surname, "Morgan Le Fay", 6)]);
    assert_eq!(found(&cast, "Le. Fay sang"), []);
}

#[test]
fn a_korean_name_stops_at_a_mark_between_its_words() {
    let k = korean();
    assert_eq!(found(&k, "네드. 모건이 왔다"), [("ned", Given, "네드 모건", 6)]);
    assert_eq!(found(&k, "에이다, 모건"), [("ada", Given, "에이다 모건", 9)]);
}

#[test]
fn a_hyphen_alone_stands_for_the_space_a_name_holds() {
    let e = english();
    assert_eq!(found(&e, "Ned-Marsh rowed"), [("ned", Whole, "Ned Marsh", 9)]);
    assert_eq!(found(&e, "Ned\u{2010}Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned\u{2011}Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned\u{ad}-Marsh"), [("ned", Whole, "Ned Marsh", 11)]);
    assert_eq!(found(&e, "Ned-\u{200b}Marsh"), [("ned", Whole, "Ned Marsh", 12)]);
    let mary = cast_of(vec![(1, introduced("mary", name("Mary Jane Holt", Some("Mary Jane"), Some("Holt"))))]);
    assert_eq!(found(&mary, "Mary-Jane came"), [("mary", Given, "Mary Jane Holt", 9)]);
    assert_eq!(found(&mary, "Mary-Jane Holt came"), [("mary", Whole, "Mary Jane Holt", 14)]);
    assert_eq!(found(&mary, "Mary Jane-Holt came"), [("mary", Whole, "Mary Jane Holt", 14)]);
    assert_eq!(found(&korean(), "에이다-모건"), [("ada", Whole, "에이다 모건", 16)]);
}

#[test]
fn the_words_beside_a_hyphen_keep_the_names_case() {
    let snow = cast_of(vec![(1, introduced("snow", name("Snow White", Some("Snow"), Some("White"))))]);
    assert_eq!(found(&snow, "Snow-White came"), [("snow", Whole, "Snow White", 10)]);
    assert_eq!(found(&snow, "SNOW-WHITE"), [("snow", Whole, "Snow White", 10)]);
    assert_eq!(found(&snow, "snow-white linen"), []);
    assert_eq!(found(&snow, "Snow-white linen"), [("snow", Given, "Snow White", 4)]);
    assert_eq!(found(&snow, "snow-White"), []);
    assert_eq!(found(&snow, "snow white linen"), [("snow", Whole, "Snow White", 10)]);
    let fay = cast_of(vec![(1, introduced("fay", name("Morgan Le Fay", Some("Morgan"), Some("Le Fay"))))]);
    assert_eq!(found(&fay, "Le-Fays came"), [("fay", Surname, "Morgan Le Fay", 7)]);
    assert_eq!(found(&fay, "LE-FAYS"), [("fay", Surname, "Morgan Le Fay", 7)]);
    assert_eq!(found(&fay, "le-Fays"), []);
}

#[test]
fn a_dash_or_a_spaced_hyphen_still_parts_a_name() {
    let e = english();
    let every_ned = [("ned", Given, "Ned Marsh", 3), ("neddy", Given, "Ned Hale", 3)];
    for text in [
        "Ned--Marsh",
        "Ned - Marsh",
        "Ned -Marsh",
        "Ned- Marsh",
        "Ned-\nMarsh",
        "Ned-\u{2010}Marsh",
        "Ned\u{2013}Marsh",
    ] {
        assert_eq!(found(&e, text), every_ned, "{text:?}");
    }
    assert_eq!(found(&e, "Mr-Marsh"), []);
}

#[test]
fn the_middle_dots_are_one_mark_and_never_a_space() {
    let dotted = cast_of(vec![(1, introduced("mina", name("ミナ・ソラ", Some("ミナ"), Some("ソラ"))))]);
    for (dot, len) in [('\u{30fb}', 15), ('\u{b7}', 14), ('\u{ff65}', 15), ('\u{2022}', 15)] {
        // A letter would join the two words as one and test nothing about the gap.
        assert!(!dot.is_alphanumeric(), "{dot:?}");
        let text = format!("ミナ{dot}ソラ");
        assert_eq!(found(&dotted, &text), [("mina", Whole, "ミナ・ソラ", len)], "{dot:?}");
    }
    assert_eq!(found(&dotted, "ミナ ソラ"), [("mina", Whole, "ミナ・ソラ", 13)]);
    let han = cast_of(vec![(1, introduced("lin", name("林·小雨", Some("小雨"), Some("林"))))]);
    assert_eq!(found(&han, "林\u{2022}小雨"), [("lin", Whole, "林·小雨", 12)]);
    let spaced = cast_of(vec![(1, introduced("mina", name("ミナ ソラ", Some("ミナ"), Some("ソラ"))))]);
    assert_eq!(found(&spaced, "ミナ・ソラ"), [("mina", Given, "ミナ ソラ", 6)]);
    assert_eq!(found(&spaced, "ミナ\u{2022}ソラ"), [("mina", Given, "ミナ ソラ", 6)]);
    assert_eq!(found(&korean(), "에이다·모건"), [("ada", Given, "에이다 모건", 9)]);
}

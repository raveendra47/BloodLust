//! What is written in the dialog for new links, and cannot be.

use bloodlust_host::Inside;
use bloodlust_link::protocol::{Draft, DraftEdit, Event, FoundFile, Msg, Start};
use rune::{Key, Mods};

use super::hands::Hands;
use crate::bridge::Bridge;
use crate::dropped::{Written, read};

const LARGE: (f32, f32) = (1600.0, 1000.0);

/// The dialog with one link, and the rarer things in it.
fn hands() -> Hands {
    let mut hands = Hands::on("offer", LARGE);
    hands.press("offer/more");
    hands.sent();
    hands
}

/// What was sent about this, without what each letter says on the way.
fn last(hands: &mut Hands) -> Option<Msg> {
    hands.sent().pop()
}

fn is_red(hands: &Hands, name: &str) -> bool {
    let all = hands.0.accessibility_tree().nodes;
    let own = all.iter().find(|(_, el)| el.label() == Some(name));
    own.unwrap().1.invalid().is_some()
}

#[test]
fn only_an_empty_dialog_offers_to_open_a_file() {
    let mut hands = Hands::on("offer", LARGE);
    assert!(!hands.has("offer/file"));
    let empty = Event::Draft(Some(Draft::default()));
    hands.0.update(|state, _| {
        state.apply(empty);
    });
    hands.pass();
    assert!(hands.has("offer/file"));
}

#[test]
fn a_file_without_links_is_told_of_in_the_dialog_that_opened_it() {
    let mut hands = Hands::on("offer-empty", LARGE);
    let problem = "cat.png is not a text, so there are no links in it.";
    hands.0.update(|state, _| {
        let written = Written {
            text: Vec::new(),
            problem: Some(problem.to_owned()),
        };
        read(state, written);
    });
    hands.pass();
    let told = |hands: &Hands| {
        let all = hands.0.elements();
        all.iter().any(|el| el.text.as_deref() == Some(problem))
    };
    assert!(told(&hands));
    // The next thing that the core says of the links takes its place.
    let empty = Event::Draft(Some(Draft::default()));
    hands.0.update(|state, _| {
        state.apply(empty);
    });
    hands.pass();
    assert!(!told(&hands));
}

#[test]
fn a_checksum_that_cannot_be_read_stops_the_offer() {
    let mut hands = hands();
    hands.write("offer/checksum", "ab12");
    assert!(is_red(&hands, "Checksum"));
    // The core would refuse it with a notice for each letter.
    assert_eq!(hands.sent(), []);
    assert!(!hands.0.state.can_accept());
    hands.press("offer/now");
    hands.press("offer/later");
    hands.0.update(|state, _| state.accept(Start::Now));
    assert_eq!(hands.sent(), []);
    // It is said where the eye is.
    let told = "Not an MD5, SHA-1, SHA-256 or SHA-512 checksum.";
    let all = hands.0.elements();
    assert!(all.iter().any(|el| el.text.as_deref() == Some(told)));

    let whole = format!("sha256:{}", "Ab".repeat(32));
    hands.0.update(|state, _| {
        state.form.as_mut().unwrap().checksum = rune::TextEdit::new(whole.clone());
        state.checksum_typed();
    });
    hands.pass();
    assert!(!is_red(&hands, "Checksum"));
    let edit = DraftEdit::Checksum(whole);
    assert_eq!(last(&mut hands), Some(Msg::EditDraft(edit)));
    hands.press("offer/now");
    let start = Start::Now;
    assert_eq!(last(&mut hands), Some(Msg::AcceptDraft { start }));

    hands.write("offer/checksum", "x");
    hands.key(Key::Backspace, Mods::NONE);
    let none = DraftEdit::Checksum(String::new());
    assert_eq!(last(&mut hands), Some(Msg::EditDraft(none)));
}

#[test]
fn a_limit_that_cannot_be_read_stops_the_offer() {
    let mut hands = hands();
    hands.write("offer/limit", "2 MB/s");
    let edit = DraftEdit::Limit(2_000_000);
    assert_eq!(last(&mut hands), Some(Msg::EditDraft(edit)));
    assert!(!is_red(&hands, "Speed limit") && hands.0.state.can_accept());
    hands.write("offer/limit", "fast");
    assert!(is_red(&hands, "Speed limit"));
    hands.sent();
    hands.press("offer/now");
    hands.0.update(|state, _| state.accept(Start::Now));
    assert_eq!(hands.sent(), []);
    // What is wrong stays in sight.
    hands.press("offer/more");
    assert!(hands.has("offer/limit"));
}

/// The field for a checksum is only there for a single link.
#[test]
fn nobody_is_stopped_by_a_field_that_is_not_there() {
    let mut hands = Hands::on("offer-many", LARGE);
    hands.0.update(|state, _| {
        state.form.as_mut().unwrap().checksum = rune::TextEdit::new("ab12");
    });
    hands.pass();
    assert!(hands.0.state.can_accept());
}

/// The core left some out and says so. What it took can be had all the same.
#[test]
fn a_word_about_some_links_is_no_fault_of_the_others() {
    let mut hands = Hands::on("offer-many", LARGE);
    hands.0.update(|state, _| {
        let mut draft = (**state.core.draft.as_ref().unwrap()).clone();
        draft.problem = "500 links were left out.".to_owned();
        state.apply(Event::Draft(Some(draft)));
    });
    hands.pass();
    let all = hands.0.elements();
    let told = |el: &rune::ElementInfo| el.text.as_deref() == Some("500 links were left out.");
    assert!(all.iter().any(told));
    assert!(!is_red(&hands, "Links, one per line") && hands.0.state.can_accept());
}

/// The core has this name for the only link now.
fn name_is(hands: &mut Hands, name: &str) {
    hands.0.update(|state, _| {
        let mut draft = (**state.core.draft.as_ref().unwrap()).clone();
        name.clone_into(&mut draft.items[0].name);
        state.apply(Event::Draft(Some(draft)));
    });
    hands.pass();
}

fn text_of(hands: &Hands, key: &str) -> String {
    let all = hands.0.elements();
    let own = all.iter().find(|el| el.key.as_deref() == Some(key));
    own.and_then(|el| el.text.clone()).unwrap()
}

fn type_on(hands: &mut Hands, text: &str) {
    for letter in text.chars() {
        hands.key(Key::Text(letter.to_string()), Mods::NONE);
    }
}

/// An empty name becomes `download`, and `con` is one that Windows keeps for itself. Both are only
/// on the way to another one.
#[test]
fn half_a_name_is_not_put_right_under_the_hand() {
    for (begun, made, rest) in [("", "download", "moon.epub"), ("con", "_con", "cert.mp3")] {
        let mut hands = Hands::on("offer", LARGE);
        hands.write("offer/name", begun);
        name_is(&mut hands, made);
        assert_eq!(text_of(&hands, "offer/name"), begun);
        hands.sent();
        type_on(&mut hands, rest);
        let name = format!("{begun}{rest}");
        let edit = DraftEdit::Name { key: 0, name };
        assert_eq!(last(&mut hands), Some(Msg::EditDraft(edit)));
    }
}

#[test]
fn a_name_that_is_left_is_the_one_that_the_file_will_have() {
    let mut hands = Hands::on("offer", LARGE);
    hands.write("offer/name", "moon/light");
    name_is(&mut hands, "moon_light");
    hands.key(Key::Tab, Mods::NONE);
    assert_eq!(text_of(&hands, "offer/name"), "moon_light");
    // The answer to the last letter comes after that.
    hands.write("offer/name", "con");
    hands.key(Key::Tab, Mods::NONE);
    name_is(&mut hands, "_con");
    assert_eq!(text_of(&hands, "offer/name"), "_con");
}

/// The browser sends one while somebody writes.
#[test]
fn a_link_from_outside_does_not_end_the_writing() {
    let mut hands = Hands::on("offer-empty", LARGE);
    hands.press("offer/links");
    hands.0.update(|state, _| {
        let mut draft = (**state.core.draft.as_ref().unwrap()).clone();
        draft.text = "https://a.example.org/moon.iso".to_owned();
        state.apply(Event::Draft(Some(draft)));
    });
    hands.pass();
    type_on(&mut hands, "x");
    let text = "https://a.example.org/moon.isox".to_owned();
    assert_eq!(
        last(&mut hands),
        Some(Msg::EditDraft(DraftEdit::Text(text)))
    );
}

#[test]
fn a_press_on_rename_is_enough_to_write_the_name() {
    let mut hands = Hands::on("offer-many", LARGE);
    for key in [2, 4] {
        hands.press(&format!("offer/rename/{key}"));
        hands.sent();
        type_on(&mut hands, "x");
        let sent = last(&mut hands);
        assert!(
            matches!(&sent, Some(Msg::EditDraft(DraftEdit::Name { key: own, .. })) if *own == key),
            "{sent:?}"
        );
    }
}

#[test]
fn only_the_answer_to_the_last_question_says_what_is_in_a_zip() {
    let mut hands = Hands::on("offer-zip", LARGE);
    hands.0.update(|state, _| state.peek = None);
    hands.pass();
    hands.press("peek/zip");
    let (number, key) = (1, 0);
    assert_eq!(last(&mut hands), Some(Msg::LookInside { number, key }));
    let has = |hands: &Hands, words: &str| {
        let all = hands.0.elements();
        all.iter().any(|el| el.text.as_deref() == Some(words))
    };
    let files = || {
        let name = "a night.txt".to_owned();
        Some(vec![Inside { name, size: 7 }])
    };
    // One that was asked for before the dialog was closed.
    hands.0.update(|state, _| state.peeked(0, files()));
    hands.pass();
    assert!(!has(&hands, "a night.txt"));
    hands.0.update(|state, _| state.peeked(1, files()));
    hands.pass();
    assert!(has(&hands, "a night.txt"));
    // Another link has taken its place.
    hands.0.update(|state, _| {
        let mut draft = (**state.core.draft.as_ref().unwrap()).clone();
        draft.items[0].key = 9;
        state.apply(Event::Draft(Some(draft)));
        assert!(state.peek.is_none());
    });
}

/// Sites like to name the page about a file after it.
#[test]
fn a_page_with_the_name_of_a_zip_is_a_page() {
    let mut hands = Hands::on("offer-page", LARGE);
    hands.0.update(|state, _| {
        let mut draft = (**state.core.draft.as_ref().unwrap()).clone();
        draft.items[0].name = "lectures.zip".to_owned();
        state.apply(Event::Draft(Some(draft)));
    });
    hands.pass();
    assert!(hands.has("peek/deep") && !hands.has("peek/zip"));
}

#[test]
fn the_files_of_a_page_go_into_the_dialog() {
    let mut hands = Hands::on("offer-page", LARGE);
    hands.press("peek/deep");
    let (number, key, deep) = (1, 0, true);
    let asked = Msg::FindFiles { number, key, deep };
    assert_eq!(last(&mut hands), Some(asked));
    let files = vec![FoundFile {
        url: "https://example.org/a.zip".to_owned(),
        page: "https://example.org/more".to_owned(),
    }];
    hands
        .0
        .update(|state, _| state.found_files(0, Some(Vec::new())));
    hands.pass();
    assert!(!hands.has("peek/deep"));
    let found = files.clone();
    hands.0.update(|state, _| state.found_files(1, Some(found)));
    assert_eq!(last(&mut hands), Some(Msg::OfferFound { key, files }));
}

/// The number of the question for which somebody still looks.
fn awaited(hands: &Hands) -> Option<u64> {
    match hands.0.state.bridge.as_ref() {
        Some(Bridge::Off(off)) => off.awaited.get(),
        _ => None,
    }
}

#[test]
fn nobody_looks_for_a_dialog_that_is_closed() {
    let mut hands = Hands::on("offer-page", LARGE);
    hands.press("peek/deep");
    assert_eq!(awaited(&hands), Some(1));
    hands.0.update(|state, _| {
        state.apply(Event::Draft(None));
    });
    assert_eq!(awaited(&hands), None);
}

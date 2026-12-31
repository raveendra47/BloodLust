//! The small window about one download.

use std::sync::Arc;

use bloodlust_link::protocol::{Download, Draft, Event, Msg, Start, Status};
use rune::{App, AppSpec, Env, Key, Mods};

use super::hands::Hands;
use super::settle;
use crate::app::State;
use crate::bridge::Bridge;
use crate::{scenes, tag};

/// What the browser has sent.
const LINK: &str = "https://library.example.org/the-castle-of-otranto.epub";

fn tag_with(scene: &str) -> Hands {
    let app = App::new(AppSpec::<State> {
        fonts: &bloodlust_art::type_::FONTS,
        families: bloodlust_art::type_::FAMILIES,
        poll: Some(State::poll_at),
        ..AppSpec::new("", tag::SIZE, State::new, tag::view)
    });
    let mut window = app.headless_runtime(tag::SIZE, Env::new(true, 1.0));
    window.update(|state, _| {
        (scenes::named(scene).1)(state);
        state.bridge = Some(Bridge::off());
    });
    settle(&mut window);
    Hands(window)
}

fn hear(hands: &mut Hands, event: Event) {
    hands.0.update(|state, _| {
        state.apply(event);
    });
    hands.pass();
}

/// The download that comes of the link, with this status.
fn told(hands: &mut Hands, status: Status) {
    let new = Download {
        id: 9_000,
        name: "the-castle-of-otranto.epub".to_owned(),
        url: LINK.to_owned(),
        size: Some(100),
        done: 50,
        status,
        ..Download::default()
    };
    let (changed, gone) = (vec![new], Vec::new());
    hear(hands, Event::Downloads { changed, gone });
}

#[test]
fn it_goes_from_the_question_to_the_file() {
    let mut hands = tag_with("offer");
    hands.press("tag/now");
    let start = Start::Now;
    assert_eq!(hands.sent(), [Msg::AcceptDraft { start }]);
    told(&mut hands, Status::Running);
    hear(&mut hands, Event::Draft(None));
    assert!(!hands.has("tag/now"));
    hands.press("tag/turn");
    assert_eq!(hands.sent(), [Msg::Pause { ids: vec![9_000] }]);
    assert!(!hands.has("tag/open"));
    told(&mut hands, Status::Finished);
    assert!(hands.has("tag/open") && hands.has("tag/folder") && !hands.has("tag/turn"));
}

/// One that was sent without a question may have come in between.
#[test]
fn it_shows_the_download_of_its_own_link() {
    let mut hands = tag_with("offer");
    hands.press("tag/now");
    let other = Download {
        id: 8_999,
        url: "https://library.example.org/other.zip".to_owned(),
        status: Status::Finished,
        ..Download::default()
    };
    let (changed, gone) = (vec![other], Vec::new());
    hear(&mut hands, Event::Downloads { changed, gone });
    told(&mut hands, Status::Running);
    hear(&mut hands, Event::Draft(None));
    assert!(hands.has("tag/turn") && !hands.has("tag/open"));
}

#[test]
fn a_link_for_later_leaves_nothing_to_show() {
    let mut hands = tag_with("offer");
    hands.press("tag/later");
    let start = Start::Later;
    assert_eq!(hands.sent(), [Msg::AcceptDraft { start }]);
    told(&mut hands, Status::Resting);
    hear(&mut hands, Event::Draft(None));
    assert!(!hands.has("tag/turn") && !hands.has("tag/now"));
}

#[test]
fn everything_on_it_has_a_name() {
    let mut hands = tag_with("offer");
    let issues = hands.0.a11y_audit();
    assert!(issues.is_empty(), "{issues:#?}");
    hands.press("tag/now");
    told(&mut hands, Status::Running);
    hear(&mut hands, Event::Draft(None));
    let issues = hands.0.a11y_audit();
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn the_keyboard_is_enough_for_it() {
    let mut hands = tag_with("offer");
    hands.enter();
    let start = Start::Now;
    assert_eq!(hands.sent(), [Msg::AcceptDraft { start }]);

    let mut hands = tag_with("offer");
    hands.key(Key::Escape, Mods::NONE);
    assert_eq!(hands.sent(), [Msg::CloseDraft]);

    // A download goes on without it.
    let mut hands = tag_with("offer");
    hands.press("tag/now");
    told(&mut hands, Status::Running);
    hear(&mut hands, Event::Draft(None));
    hands.sent();
    assert!(hands.has("tag/turn"));
    hands.key(Key::Escape, Mods::NONE);
    assert_eq!(hands.sent(), []);
    assert!(!hands.has("tag/turn"));
}

fn says(hands: &Hands, words: &str) -> bool {
    let all = hands.0.elements();
    all.iter()
        .any(|el| el.text.as_deref().is_some_and(|text| text.contains(words)))
}

#[test]
fn it_says_when_the_disk_has_no_room() {
    let mut hands = tag_with("offer");
    assert!(!says(&hands, "but only"));
    let draft = hands.0.state.core.draft.clone();
    let draft = Draft {
        free: Some(1_000_000),
        ..Arc::unwrap_or_clone(draft.unwrap())
    };
    hear(&mut hands, Event::Draft(Some(draft)));
    assert!(says(&hands, "but only 1.0 MB free"));
}

/// The large window, while the small one asks about a link from the browser.
fn large_beside() -> Hands {
    let mut hands = Hands::on("hunt", (1280.0, 800.0));
    let draft = super::offered();
    hands.0.update(|state, _| {
        state.change(|settings| settings.browser.small = true);
        state.ask_for_browser();
        state.hear_for_tag(&draft);
        state.apply(draft);
    });
    hands.sent();
    hands
}

#[test]
fn the_large_window_can_be_used_while_the_small_one_asks() {
    let mut hands = large_beside();
    assert!(hands.0.state.is_asked_in_tag() && !hands.0.state.is_covered());
    hands.pass();
    assert!(!hands.has("offer/now"));
}

#[test]
fn links_that_are_added_in_the_large_window_are_asked_about_there() {
    let mut hands = large_beside();
    let state = &mut hands.0.state;
    state.offer(bloodlust_link::protocol::Via::Window, "");
    assert!(!state.is_asked_in_tag() && state.is_covered());
    hands.pass();
    assert!(hands.has("offer/now"));
}

#[test]
fn a_download_that_is_gone_makes_no_room_for_a_question_of_the_large_window() {
    let mut hands = tag_with("offer");
    hands.press("tag/now");
    told(&mut hands, Status::Running);
    hear(&mut hands, Event::Draft(None));
    hear(&mut hands, super::offered());
    assert!(hands.has("tag/turn"));
    let (changed, gone) = (Vec::new(), vec![9_000]);
    hear(&mut hands, Event::Downloads { changed, gone });
    assert!(!hands.has("tag/now"));
}

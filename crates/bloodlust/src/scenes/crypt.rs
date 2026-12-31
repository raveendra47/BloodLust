//! What is finished, in every state.

use bloodlust_link::protocol::{Download, Event, Status};

use super::{MB, download, hunt};
use crate::app::{Page, State};
use crate::figures;
use crate::list::select::Reach;

const HOUR: i64 = 3_600_000;

/// Name, category, millions of bytes, and how many hours before the end of today it was done.
const BURIED: [(&str, u64, u64, i64); 14] = [
    ("the-vampyre-polidori-1819.pdf", 6, 14, 1),
    ("field-recordings-owls-and-bats.zip", 1, 640, 2),
    ("Nocturne in C sharp minor, Op. 27 No. 1.flac", 4, 63, 3),
    ("cathedral-by-night-west-facade.png", 5, 38, 5),
    ("Vampyr (1932), restored in 4K.mkv", 3, 23_400, 26),
    ("candlelight-2.4.1-x86_64.AppImage", 2, 118, 27),
    ("dracula-stoker-first-edition-1897.epub", 6, 9, 28),
    ("castle-linux-12.0-amd64.iso", 7, 4_690, 30),
    ("herbarium-of-poisonous-plants-plates.tar.xz", 1, 2_270, 52),
    ("Danse macabre, live at St. Elisabeth.flac", 4, 71, 53),
    ("map-of-the-carpathians-1791.png", 5, 212, 54),
    ("Lectures on hematology, part 3.mkv", 3, 1_840, 55),
    ("gravestones-of-highgate.zip", 1, 930, 56),
    ("on-the-care-of-old-bindings.pdf", 6, 21, 57),
];

fn bury(state: &mut State, buried: impl Iterator<Item = (String, u64, u64, i64)>) {
    // From now on back, the days would have other files in them at each hour.
    let night = figures::next_day(figures::now());
    let changed = (100..)
        .zip(buried)
        .map(|(id, (name, category, size, hours))| Download {
            finished: night - hours * HOUR,
            ..download(id, &name, category, Status::Finished, size * MB, 100)
        })
        .collect();
    // Those that are finished in the hunt.
    let gone = vec![8, 9];
    state.apply(Event::Downloads { changed, gone });
    state.go(Page::Crypt);
}

fn all() -> impl Iterator<Item = (String, u64, u64, i64)> {
    BURIED
        .map(|(name, category, size, hours)| (name.to_owned(), category, size, hours))
        .into_iter()
}

pub(super) fn usual(state: &mut State) {
    hunt(state);
    bury(state, all());
}

pub(super) fn none(state: &mut State) {
    hunt(state);
    bury(state, std::iter::empty());
}

pub(super) fn one(state: &mut State) {
    hunt(state);
    bury(state, all().take(1));
}

/// Somebody has deleted some of the files.
pub(super) fn missing(state: &mut State) {
    usual(state);
    let gone = [101, 104, 105];
    let changed = gone.iter().filter_map(|id| state.core.downloads.get(id));
    let changed = changed
        .map(|own| Download {
            missing: true,
            ..(**own).clone()
        })
        .collect();
    state.apply(Event::Downloads {
        changed,
        gone: Vec::new(),
    });
}

pub(super) fn chosen(state: &mut State) {
    usual(state);
    state.selection.only(104);
    state.watch();
}

pub(super) fn several(state: &mut State) {
    usual(state);
    for id in [100, 102, 105] {
        state.selection.press(id, Reach::Toggle, &[]);
    }
    state.watch();
}

pub(super) fn long(state: &mut State) {
    hunt(state);
    let name = "Everything that was found in the archive of the old house after the last of the \
                family had gone, scanned page by page and in the order in which it lay there.pdf";
    let whole = "a".repeat(180);
    let names = [name, &*whole, "الليل الطويل في القلعة القديمة.zip"].map(str::to_owned);
    let all = names.into_iter().zip(1..);
    bury(state, all.map(|(name, hour)| (name, 6, 1023, hour)));
}

pub(super) fn many(state: &mut State) {
    hunt(state);
    let all = BURIED.into_iter().cycle().zip(0..5000);
    bury(
        state,
        all.map(|((name, category, size, _), nth)| {
            (format!("{nth} {name}"), category, size, i64::from(nth) / 3)
        }),
    );
}

pub(super) fn nothing_found(state: &mut State) {
    usual(state);
    "werewolf".clone_into(&mut state.search.text);
    state.search_changed();
}

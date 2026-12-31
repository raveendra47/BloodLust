//! Where files go, how many come at once and how fast.

use bloodlust_art::widgets::{Button, beside, section, switch};
use bloodlust_art::{Look, Sign, space};
use bloodlust_link::protocol::{After, Allocate};
use rune::{El, FileDialogOptions, FileDialogResult, Tx};

use super::control::{Choice, counted, filled, long, picked, turned};
use super::written::{What, field};
use crate::app::State;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

const PARTS: &[(u64, &str)] = &[
    (256 * KIB, "256 KiB"),
    (512 * KIB, "512 KiB"),
    (MIB, "1 MiB"),
    (4 * MIB, "4 MiB"),
    (16 * MIB, "16 MiB"),
    (64 * MIB, "64 MiB"),
];
const ALLOCATE: &[(Allocate, &str)] = &[
    (Allocate::None, "Grow as it arrives"),
    (Allocate::Sparse, "Reserve the full size"),
    (Allocate::Full, "Write the full size first"),
];
const AFTER: &[(After, &str)] = &[
    (After::Nothing, "Nothing"),
    (After::Quit, "Quit BloodLust"),
    (After::Sleep, "Sleep"),
    (After::ShutDown, "Shut down"),
];

pub(super) fn view(state: &State, look: &Look) -> Vec<El> {
    let mut all = files(state, look);
    all.extend(speed(state, look));
    all.extend(end(state, look));
    all
}

fn files(state: &State, look: &Look) -> Vec<El> {
    let sort = [
        "Sort into folders",
        "Each category has a folder of its own.",
    ];
    let part = [
        "Mark unfinished files",
        "They end in .part until everything is there.",
    ];
    let date = [
        "Use the server's date",
        "Otherwise files get the date they were downloaded.",
    ];
    let forget = [
        "Forget deleted files",
        "Finished downloads leave the list when their file was deleted.",
    ];
    let allocate = [
        "Size on the disk",
        "Reserving space shows early when a disk is too full. Writing it first starts slower.",
    ];
    vec![
        section(look, "Files", None),
        long(look, What::Folder.label(), folder(state, look)),
        turned(state, look, "sort", sort, |settings| {
            &mut settings.downloads.sort_into_categories
        }),
        turned(state, look, "part", part, |settings| {
            &mut settings.downloads.part_ending
        }),
        turned(state, look, "date", date, |settings| {
            &mut settings.downloads.server_date
        }),
        turned(state, look, "forget", forget, |settings| {
            &mut settings.downloads.forget_missing
        }),
        picked(
            state,
            look,
            Choice::Allocate,
            allocate,
            ALLOCATE,
            |settings| &mut settings.downloads.allocate,
        ),
    ]
}

fn speed(state: &State, look: &Look) -> [El; 8] {
    let limited = state.setting(|settings| settings.downloads.limited);
    let limited = switch(
        look,
        "sanctum/limited",
        "Limit the speed",
        limited.unwrap_or_default(),
    )
    .on_press(State::turn_limit);
    let limit = beside(space::GAP)
        .w_full()
        .child(field(state, look, What::Limit).grow(1.0).min_w(0.0))
        .child(limited);
    let hours = [
        "Hours of the data limit",
        "Counted from the first byte on. After that all of it is there again.",
    ];
    let at_once = ["Downloads at once", "Queues have their own number."];
    let connections = [
        "Connections for one file",
        "More help when a server limits the speed of each one.",
    ];
    let part = [
        "Smallest part",
        "Files are not split into smaller parts than this.",
    ];
    [
        section(look, "Speed", None),
        filled(
            look,
            What::Limit.label(),
            "For all downloads together.",
            limit,
        ),
        filled(
            look,
            What::Quota.label(),
            "At this amount all downloads wait. A little more may arrive.",
            field(state, look, What::Quota),
        ),
        counted(state, look, "quota-hours", hours, [1, 720], |settings| {
            &mut settings.downloads.quota_hours
        }),
        counted(state, look, "at-once", at_once, [1, 50], |settings| {
            &mut settings.downloads.at_once
        }),
        counted(
            state,
            look,
            "connections",
            connections,
            [1, 32],
            |settings| &mut settings.downloads.connections,
        ),
        picked(state, look, Choice::SmallestPart, part, PARTS, |settings| {
            &mut settings.downloads.smallest_part
        }),
        counted(
            state,
            look,
            "retries",
            ["Retries after an error", ""],
            [1, 100],
            |settings| &mut settings.downloads.retries,
        ),
    ]
}

fn end(state: &State, look: &Look) -> [El; 2] {
    let after = [
        "When everything is done",
        "Applies once. You get a minute to cancel.",
    ];
    [
        section(look, "Afterwards", None),
        picked(state, look, Choice::After, after, AFTER, |settings| {
            &mut settings.downloads.after
        }),
    ]
}

pub(in crate::pages) fn folder(state: &State, look: &Look) -> El {
    let pick = Button::sign(look, "sanctum/pick", Sign::Folder, "Choose a folder").on_press(
        |_: &mut State, tx: &mut Tx| {
            tx.open_folder(
                FileDialogOptions::new(),
                |state: &mut State, answer: FileDialogResult, _| {
                    if let Ok(Some(folder)) = answer {
                        let folder = folder.to_string_lossy().into_owned();
                        state.change(|settings| settings.downloads.folder = folder);
                    }
                },
            );
        },
    );
    let field = field(state, look, What::Folder);
    beside(space::SNUG)
        .w_full()
        .child(rune::el().grow(1.0).min_w(0.0).child(field))
        .child(pick)
}

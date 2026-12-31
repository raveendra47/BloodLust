//! Every state of the window with made-up content, for pictures and tests.

mod covens;
mod crypt;
mod sanctum;

use bloodlust_host::Inside;
use bloodlust_link::protocol::{
    After, Allocate, Beat, Browser, Category, Countdown, Detail, Download, Downloads, Draft,
    DraftItem, Event, Fault, FaultKind, LogLine, Look, Network, Notice, NoticeAction, Part,
    PartState, Proxy, Pulse, Queue, Settings, Status, System, Tone,
};
use rune::TextEdit;

use crate::app::{Menu, Page, State};
use crate::bridge::Dead;
use crate::dialogs::Ask;
use crate::figures;
use crate::list::select::Reach;
use crate::menu::About;
use crate::moves::SAMPLES;
use crate::peek::Peek;

pub(crate) type Scene = (&'static str, fn(&mut State));

pub(crate) const ALL: &[Scene] = &[
    ("hunt", hunt),
    ("hunt-alone", |state| {
        hunt(state);
        state.selection.clear();
    }),
    ("hunt-empty", |state| {
        state.apply(Event::Settings(settings()));
    }),
    ("hunt-long", |state| {
        hunt(state);
        rename(state, |id| {
            let words = "The Complete and Unabridged Chronicle of the Old House on the Hill";
            format!("{words}, volume {id}, restored from the glass plates of 1893.tar.zst")
        });
    }),
    ("hunt-rtl", |state| {
        hunt(state);
        rename(state, |id| {
            format!("الليل الطويل في القلعة القديمة {id}.zip")
        });
    }),
    ("hunt-many", many),
    ("table", |state| {
        many(state);
        drawn_as(state, "ledger");
    }),
    ("details", |state| {
        hunt(state);
        state.details = true;
    }),
    ("table-alone", |state| {
        many(state);
        drawn_as(state, "ledger");
        state.selection.clear();
    }),
    ("table-columns", |state| {
        many(state);
        drawn_as(state, "ledger");
        state.menu = Some(Menu::Columns([300.0, 200.0]));
    }),
    ("grid", |state| {
        many(state);
        drawn_as(state, "windows");
    }),
    ("menu", |state| {
        hunt(state);
        state.menu = Some(Menu::Rows(About::new(
            state,
            state.chosen(),
            [440.0, 560.0],
        )));
    }),
    ("menu-queue", |state| {
        hunt(state);
        state.menu = Some(Menu::RowsQueue(About::new(
            state,
            state.chosen(),
            [440.0, 560.0],
        )));
    }),
    ("several", |state| {
        hunt(state);
        for id in [2, 3, 5] {
            state.selection.press(id, Reach::Toggle, &[]);
        }
        state.watch();
    }),
    ("edit", |state| {
        hunt(state);
        state.selection.only(5);
        state.watch();
        state.edit(&[5]);
    }),
    ("remove-files", |state| {
        hunt(state);
        state.ask = Some(Ask::RemoveFiles((1..=9).collect()));
    }),
    ("quit", |state| {
        hunt(state);
        state.ask = Some(Ask::Quit(None));
    }),
    ("dead", |state| {
        hunt(state);
        state.dead = Some(Dead {
            message: "The part of BloodLust that downloads has stopped.".to_owned(),
            detail: "It ended with signal 9.".to_owned(),
        });
    }),
    ("welcome", |state| {
        // In a window that has just opened, only the settings are there.
        state.apply(Event::Settings(settings()));
        state.new = true;
    }),
    ("countdown", |state| {
        hunt(state);
        let all = state.core.downloads.values();
        let paused = all.map(|own| Download {
            status: match own.status {
                Status::Running | Status::Waiting => Status::Paused,
                other => other,
            },
            ..(**own).clone()
        });
        let changed = paused.collect();
        let gone = Vec::new();
        state.apply(Event::Downloads { changed, gone });
        state.apply(Event::Pulse(Pulse::default()));
        state.apply(Event::Countdown(Some(Countdown {
            after: After::ShutDown,
            at: figures::now() + 42_000,
            reason: "Nothing is running any more.".to_owned(),
        })));
    }),
    ("sanctum", sanctum::look),
    ("sanctum-downloads", sanctum::downloads),
    ("sanctum-menu", sanctum::menu),
    ("sanctum-network", sanctum::network),
    ("sanctum-browser", sanctum::browser),
    ("sanctum-system", sanctum::system),
    ("sanctum-categories", sanctum::categories),
    ("sanctum-category", sanctum::category),
    ("sanctum-no-sites", sanctum::no_sites),
    ("sanctum-sites", sanctum::sites),
    ("sanctum-site", sanctum::site),
    ("sanctum-about", sanctum::about),
    ("sanctum-licences", sanctum::licences),
    ("help", |state| {
        hunt(state);
        state.ask = Some(Ask::Help);
    }),
    ("sealed", |state| {
        hunt(state);
        let own = state.core.downloads.get(&3);
        let changed = own.map(|own| Download {
            status: Status::Finished,
            done: own.size.unwrap_or_default(),
            ..(**own).clone()
        });
        let changed = changed.into_iter().collect();
        let gone = Vec::new();
        state.apply(Event::Downloads { changed, gone });
        let mut beats = state.core.pulse.beats.clone();
        beats.retain(|beat| beat.id != 3);
        state.apply(Event::Pulse(all_of(beats)));
    }),
    ("toasts", |state| {
        hunt(state);
        let said = [
            (
                Tone::Good,
                "field-recordings-owls-and-bats.zip is finished.",
                NoticeAction::Show { id: 8 },
            ),
            (
                Tone::Bad,
                "The queue Night could not start.",
                NoticeAction::None,
            ),
            (
                Tone::Info,
                "3 downloads were removed.",
                NoticeAction::UndoRemove,
            ),
        ];
        for (tone, message, action) in said {
            let hint = String::new();
            let message = message.to_owned();
            state.apply(Event::Notice(Notice {
                tone,
                message,
                hint,
                action,
            }));
        }
    }),
    ("keyring", |state| {
        hunt(state);
        state.keyring.asked(1);
    }),
    ("crypt", crypt::usual),
    ("crypt-empty", crypt::none),
    ("crypt-one", crypt::one),
    ("crypt-missing", crypt::missing),
    ("crypt-chosen", crypt::chosen),
    ("crypt-several", crypt::several),
    ("crypt-long", crypt::long),
    ("crypt-many", crypt::many),
    ("crypt-nothing-found", crypt::nothing_found),
    ("covens", covens::usual),
    ("covens-empty", covens::none),
    ("covens-idle", covens::idle),
    ("covens-rules", covens::rules),
    ("covens-wrong", covens::wrong),
    ("covens-long", covens::long),
    ("covens-rtl", covens::rtl),
    ("covens-many", covens::many),
    ("covens-remove", covens::remove),
    ("covens-after", covens::after),
    ("offer-empty", |state| {
        hunt(state);
        state.apply(Event::Draft(Some(draft(Vec::new()))));
    }),
    ("offer", |state| {
        hunt(state);
        state.apply(Event::Draft(Some(draft(vec![link(
            0,
            "the-castle-of-otranto.epub",
            6,
        )]))));
    }),
    ("offer-zip", |state| {
        hunt(state);
        let one = link(0, "the-castle-of-otranto.zip", 6);
        let files = (1..=24).map(|night| Inside {
            name: format!("chapters/{night:02} The night in the gallery.txt"),
            size: night * 9000,
        });
        state.peek = Some(Peek::into_zip(one.key, files.collect()));
        state.apply(Event::Draft(Some(draft(vec![one]))));
    }),
    ("offer-page", |state| {
        hunt(state);
        let mut one = link(0, "lectures", 6);
        one.fault = Some(Fault {
            kind: FaultKind::Link,
            title: "This is a web page, not a file".to_owned(),
            ..Fault::default()
        });
        state.apply(Event::Draft(Some(draft(vec![one]))));
    }),
    ("offer-wrong", |state| {
        hunt(state);
        let one = link(0, "the-castle-of-otranto.epub", 6);
        state.apply(Event::Draft(Some(draft(vec![one]))));
        if let Some(form) = &mut state.form {
            form.checksum = TextEdit::new("sha256: 9f86d081");
        }
    }),
    ("offer-many", |state| {
        hunt(state);
        let names = (1..=24).map(|night| format!("lecture-{night:02}-the-gothic-novel.mp4"));
        let mut items: Vec<DraftItem> = names
            .zip(0..)
            .map(|(name, key)| link(key, &name, 3))
            .collect();
        if let [first, second, third, fourth, ..] = &mut *items {
            first.variants = vec![
                "1080p".to_owned(),
                "720p".to_owned(),
                "Sound only".to_owned(),
            ];
            second.looking = true;
            third.twin = Some(1);
            fourth.chosen = false;
            fourth.fault = Some(Fault {
                title: "The server has no such file".to_owned(),
                hint: "Look for a new link on the page.".to_owned(),
                ..Fault::default()
            });
        }
        state.apply(Event::Draft(Some(draft(items))));
    }),
];

fn link(key: u32, name: &str, category: u64) -> DraftItem {
    DraftItem {
        key,
        url: format!("https://library.example.org/{name}"),
        name: name.to_owned(),
        folder: "/home/mina/Downloads".to_owned(),
        category: Some(category),
        chosen: true,
        size: Some(u64::from(key % 7 + 2) * 48 * MB),
        resumable: Some(true),
        ..DraftItem::default()
    }
}

fn draft(items: Vec<DraftItem>) -> Draft {
    let chosen = items.iter().filter(|item| item.chosen);
    Draft {
        text: items
            .iter()
            .map(|item| &*item.url)
            .collect::<Vec<_>>()
            .join("\n"),
        size: chosen.clone().filter_map(|item| item.size).sum(),
        chosen: u32::try_from(chosen.count()).unwrap_or(0),
        free: Some(212_000 * MB),
        items,
        ..Draft::default()
    }
}

#[cfg(test)]
pub(crate) fn named(name: &str) -> Scene {
    ALL.iter()
        .copied()
        .find(|scene| scene.0 == name)
        .expect("there is such a scene")
}

/// The same downloads under other names.
fn rename(state: &mut State, name: impl Fn(u64) -> String) {
    let all = state.core.downloads.values();
    let changed = all
        .map(|old| Download {
            name: name(old.id),
            ..(**old).clone()
        })
        .collect();
    state.apply(Event::Downloads {
        changed,
        gone: Vec::new(),
    });
}

/// A Friday evening: 2026-10-30, 21:40 UTC.
const NOW: i64 = 1_793_396_400_000;
const MB: u64 = 1_000_000;

/// The settings of the first start, with the look that `BLOODLUST_LOOK` asks for.
pub(crate) fn settings() -> Settings {
    Settings {
        look: Look {
            theme: std::env::var("BLOODLUST_LOOK").unwrap_or_else(|_| "sanguine".to_owned()),
            list: "blades".to_owned(),
            scale: 100,
            motion: "full".to_owned(),
            plain_words: false,
            decimal_units: true,
            bits: false,
            sounds: false,
            detail: true,
            columns: ["name", "status", "progress", "size", "speed", "left"]
                .map(str::to_owned)
                .to_vec(),
            own_pointer: true,
        },
        downloads: Downloads {
            folder: "/home/mina/Downloads".to_owned(),
            at_once: 3,
            connections: 8,
            smallest_part: 1 << 20,
            retries: 5,
            limit: 5 * MB,
            limited: false,
            quota: 0,
            quota_hours: 24,
            allocate: Allocate::Sparse,
            part_ending: true,
            server_date: true,
            sort_into_categories: true,
            forget_missing: false,
            after: After::Nothing,
        },
        network: Network {
            user_agent: String::new(),
            proxy: Proxy::default(),
            patience: 30,
            trust_all: false,
        },
        browser: Browser {
            on: true,
            port: 6662,
            key: "raven-7f3a-91c2-d05e".to_owned(),
            quiet: false,
            small: false,
        },
        system: System {
            tray: true,
            start_with_system: false,
            notify_finished: true,
            notify_failed: true,
            watch_clipboard: false,
            keep_awake: true,
            check_updates: true,
        },
    }
}

/// The usual ones, as the core has them.
const CATEGORIES: [(&str, &str, &str); 7] = [
    ("Archives", "archive", "zip rar 7z tar gz bz2 xz zst cab"),
    (
        "Programs",
        "program",
        "exe msi deb rpm appimage flatpak apk pkg jar sh",
    ),
    ("Video", "film", "mp4 mkv webm avi mov m4v ts srt"),
    ("Music", "music", "mp3 flac m4a aac ogg opus wav"),
    ("Pictures", "picture", "jpg png gif webp avif svg tif"),
    ("Documents", "document", "pdf epub odt txt md csv ods"),
    ("Discs", "disc", "iso img dmg vhd qcow2"),
];

pub(crate) fn categories() -> Vec<Category> {
    let all = CATEGORIES.into_iter().zip(1..);
    all.map(|((name, sign, endings), id)| Category {
        id,
        name: name.to_owned(),
        sign: sign.to_owned(),
        folder: name.to_owned(),
        extensions: endings.split(' ').map(str::to_owned).collect(),
        sites: Vec::new(),
    })
    .collect()
}

fn download(id: u64, name: &str, category: u64, status: Status, size: u64, share: u64) -> Download {
    Download {
        id,
        name: name.to_owned(),
        folder: "/home/mina/Downloads".to_owned(),
        url: format!("https://files.example.org/{}", name.replace(' ', "%20")),
        status,
        size: Some(size),
        done: size / 100 * share,
        resumable: Some(true),
        category: Some(category),
        added: NOW - i64::try_from(id).unwrap_or(0) * 540_000,
        finished: if status == Status::Finished {
            NOW - 60_000
        } else {
            0
        },
        ..Download::default()
    }
}

fn hunt(state: &mut State) {
    let fault = Fault {
        kind: FaultKind::Login,
        title: "The server wants a login".to_owned(),
        hint: "Enter your name and password for this site.".to_owned(),
        detail: "HTTP 401".to_owned(),
    };
    let refused = Download {
        fault: Some(fault),
        ..download(
            6,
            "parish-registers-1741-1790.zip",
            1,
            Status::Failed,
            812 * MB,
            22,
        )
    };
    let changed = vec![
        download(
            1,
            "Nosferatu (1922) restored, 2160p.mkv",
            3,
            Status::Running,
            18_400 * MB,
            64,
        ),
        download(
            2,
            "castle-linux-12.1-amd64.iso",
            7,
            Status::Running,
            4_700 * MB,
            31,
        ),
        download(
            3,
            "Toccata and Fugue in D minor, organ of St. Elisabeth.flac",
            4,
            Status::Running,
            412 * MB,
            87,
        ),
        download(
            4,
            "carmilla-le-fanu-illustrated.epub",
            6,
            Status::Waiting,
            38 * MB,
            0,
        ),
        download(
            5,
            "belfry-sources-3.8.2.tar.xz",
            1,
            Status::Paused,
            156 * MB,
            48,
        ),
        refused,
        download(
            7,
            "Lichtspiel, eine Sammlung.zip",
            1,
            Status::Waiting,
            2_300 * MB,
            12,
        ),
        download(
            8,
            "field-recordings-owls-and-bats.zip",
            1,
            Status::Finished,
            640 * MB,
            100,
        ),
        download(
            9,
            "the-vampyre-polidori-1819.pdf",
            6,
            Status::Finished,
            12 * MB,
            100,
        ),
    ];
    state.apply(Event::Settings(settings()));
    state.apply(Event::Categories(categories()));
    state.apply(Event::Queues(vec![Queue {
        id: 1,
        name: "Night".to_owned(),
        ..Queue::default()
    }]));
    state.apply(Event::Downloads {
        changed,
        gone: Vec::new(),
    });
    state.selection.only(1);
    // The trace has seen some minutes already.
    for beat in 0..SAMPLES {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred")]
        let beat = beat as f64;
        let swing = (beat * 0.05).sin() * 0.12
            + (beat * 0.11 + 1.3).sin() * 0.07
            + (beat * 0.29).sin() * (beat * 0.047).sin() * 0.06
            + (beat * 0.013).cos() * 0.1;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "made up, and positive"
        )]
        let speed = (48.6e6 * (0.78 + swing)) as u64;
        state.apply(Event::Pulse(pulse(speed)));
    }
    state.apply(Event::Pulse(pulse(48_600_000)));
    state.watch();
    state.apply(Event::Detail(detail()));
    state.page = Page::Hunt;
}

pub(crate) fn pulse(speed: u64) -> Pulse {
    let beat = |id, size: u64, share: u64, part: u64, lanes| {
        let (done, speed) = (size * MB / 100 * share, speed / 100 * part);
        let left = (size * MB - done).checked_div(speed);
        Beat {
            id,
            done,
            size: Some(size * MB),
            speed,
            left,
            lanes,
        }
    };
    all_of(vec![
        beat(1, 18_400, 64, 62, 8),
        beat(2, 4_700, 31, 29, 6),
        beat(3, 412, 87, 9, 3),
    ])
}

/// The numbers of the head, which are those of the rows together.
fn all_of(beats: Vec<Beat>) -> Pulse {
    Pulse {
        speed: beats.iter().map(|beat| beat.speed).sum(),
        running: u32::try_from(beats.len()).unwrap_or(u32::MAX),
        waiting: 2,
        done: beats.iter().map(|beat| beat.done).sum(),
        size: beats.iter().filter_map(|beat| beat.size).sum(),
        beats,
    }
}

fn detail() -> Detail {
    let whole = 18_400 * MB;
    let shares = [100, 100, 86, 71, 64, 52, 38, 9];
    let step = whole / 8;
    let parts = shares
        .into_iter()
        .zip(0..)
        .map(|(share, at)| {
            let from = step * at;
            Part {
                from,
                at: from + step / 100 * share,
                until: from + step,
                state: if share == 100 {
                    PartState::Done
                } else {
                    PartState::Flowing
                },
            }
        })
        .collect();
    let said = [
        (0, "Added"),
        (2_000, "The server can go on where it stopped"),
        (2_400, "8 connections"),
        (
            71_000,
            "The server closed a connection. It was opened again.",
        ),
    ];
    Detail {
        id: 1,
        parts,
        whole: Some(whole),
        average: 27_400_000,
        log: said
            .into_iter()
            .map(|(after, text)| LogLine {
                at: NOW + after,
                text: text.to_owned(),
            })
            .collect(),
    }
}

/// Five thousand of them, in every state.
fn many(state: &mut State) {
    hunt(state);
    let status = [
        Status::Waiting,
        Status::Paused,
        Status::Finished,
        Status::Failed,
    ];
    let changed = (10..5_000)
        .zip(status.into_iter().cycle())
        .map(|(id, status)| {
            let name = format!("plate-{id:04}-of-the-atlas-of-bats.tif");
            download(id, &name, 5, status, id * MB, 40)
        })
        .collect();
    state.apply(Event::Downloads {
        changed,
        gone: Vec::new(),
    });
}

fn drawn_as(state: &mut State, style: &str) {
    state.change(|settings| style.clone_into(&mut settings.look.list));
}

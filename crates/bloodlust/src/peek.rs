//! What is behind a link, before anything of it is loaded: the files in a zip, and those that a web
//! page leads to.

use bloodlust_art::widgets::{Button, below, beside, line, spinner};
use bloodlust_art::{Look, Sign, space, type_};
use bloodlust_host::Inside;
use bloodlust_link::protocol::{Draft, DraftItem, FaultKind, FoundFile, Msg};
use rune::{El, ScrollSpec};

use crate::app::State;
use crate::figures;

/// Rows of a zip that are seen at once.
const SEEN: usize = 6;
/// The core says this of a link that leads to a page.
const PAGE: &str = "This is a web page, not a file";

#[derive(Debug, Default)]
pub(crate) struct Peek {
    /// The link of the draft that it is about.
    key: u32,
    /// Which question it was.
    number: u64,
    found: Found,
}

#[derive(Debug, Default)]
enum Found {
    #[default]
    Looking,
    Files(Vec<Inside>),
    /// In words for a person.
    Nothing(&'static str),
}

impl Peek {
    /// Whether its link is still in the dialog.
    pub(crate) fn is_of(&self, draft: &Draft) -> bool {
        draft.items.iter().any(|item| item.key == self.key)
    }
}

#[cfg(any(test, feature = "snap"))]
impl Peek {
    /// A zip that somebody has looked into.
    pub(crate) fn into_zip(key: u32, files: Vec<Inside>) -> Self {
        Self {
            key,
            number: 0,
            found: Found::Files(files),
        }
    }
}

/// Whether the name is that of a zip. Many files are one and have another ending, but there nobody
/// wants to see it.
fn is_zip(item: &DraftItem) -> bool {
    has_ending(item, "zip")
}

fn has_ending(item: &DraftItem, wanted: &str) -> bool {
    let ending = item.name.rsplit_once('.').map(|(_, ending)| ending);
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case(wanted))
}

fn is_page(item: &DraftItem) -> bool {
    let fault = item.fault.as_ref();
    fault.is_some_and(|fault| fault.kind == FaultKind::Link && fault.title == PAGE)
        || fault.is_none() && (has_ending(item, "html") || has_ending(item, "htm"))
}

impl State {
    /// Looks into the zip behind this link of the draft.
    fn peek(&mut self, key: u32) {
        let number = self.ask_behind(key);
        self.send(Msg::LookInside { number, key });
    }

    /// Finds the files that the page behind this link leads to.
    fn hunt_page(&mut self, key: u32, deep: bool) {
        let number = self.ask_behind(key);
        self.send(Msg::FindFiles { number, key, deep });
    }

    fn ask_behind(&mut self, key: u32) -> u64 {
        self.peeks += 1;
        let number = self.peeks;
        let found = Found::Looking;
        self.peek = Some(Peek { key, number, found });
        self.tell_awaited();
        number
    }

    /// Whoever looks for the answer hears whether somebody still waits for it.
    pub(crate) fn tell_awaited(&self) {
        if let Some(bridge) = &self.bridge {
            bridge.waits_for(self.peek.as_ref().map(|own| own.number));
        }
    }

    /// The answer to one question. Another one may have been asked since.
    pub(crate) fn peeked(&mut self, number: u64, files: Option<Vec<Inside>>) {
        if let Some(own) = self.peek.as_mut().filter(|own| own.number == number) {
            own.found = match files {
                Some(files) if files.is_empty() => Found::Nothing("This zip is empty."),
                Some(files) => Found::Files(files),
                None => Found::Nothing("This zip cannot be looked into."),
            };
        }
    }

    /// They go into the dialog, where a person picks from them.
    pub(crate) fn found_files(&mut self, number: u64, files: Option<Vec<FoundFile>>) {
        let Some(own) = self.peek.as_mut().filter(|own| own.number == number) else {
            return;
        };
        match files {
            None => own.found = Found::Nothing("The page cannot be read."),
            Some(files) if files.is_empty() => {
                own.found = Found::Nothing("There are no links to files on it.");
            }
            Some(files) => {
                let key = own.key;
                self.peek = None;
                self.send(Msg::OfferFound { key, files });
            }
        }
    }
}

/// In the dialog for a single link: the way to what is behind it, and what was found.
pub(crate) fn view(state: &State, look: &Look, item: &DraftItem) -> Option<El> {
    if item.looking || !(is_zip(item) || is_page(item)) {
        return None;
    }
    let peek = state.peek.as_ref().filter(|own| own.key == item.key);
    let whole = below(space::TIGHT).w_full().key("offer/peek");
    Some(match peek.map(|own| &own.found) {
        None => whole.child(ways(look, item)),
        Some(Found::Looking) => whole.child(
            beside(space::SNUG)
                .h(space::LINE)
                .child(spinner(look, 14.0, look.theme.ink_soft))
                .child(line("Looking", type_::SECOND, look.theme.ink_faint)),
        ),
        Some(Found::Nothing(words)) => whole
            .child(line(*words, type_::SECOND, look.theme.ink_soft))
            .child(ways(look, item)),
        Some(Found::Files(files)) => whole.child(list(state, look, files)),
    })
}

fn ways(look: &Look, item: &DraftItem) -> El {
    let key = item.key;
    let row = rune::row().ml(-space::GAP).gap(space::SNUG);
    let way = |own: &str, words: &str| Button::quiet(look, own, words).with(Sign::Search);
    // Some pages about a file have its name.
    if is_zip(item) && !is_page(item) {
        return row.child(
            way("peek/zip", "See what is inside")
                .on_press(move |state: &mut State| state.peek(key)),
        );
    }
    row.child(
        way("peek/page", "Find files on this page")
            .on_press(move |state: &mut State| state.hunt_page(key, false)),
    )
    .child(
        way("peek/deep", "And on the pages behind it")
            .on_press(move |state: &mut State| state.hunt_page(key, true)),
    )
}

fn list(state: &State, look: &Look, files: &[Inside]) -> El {
    let theme = &look.theme;
    let whole = files
        .iter()
        .map(|own| own.size)
        .fold(0, u64::saturating_add);
    let head = format!(
        "{}, {} unpacked",
        figures::count(files.len(), "file", "files"),
        state.units().size(whole)
    );
    let rows = rune::col()
        .w_full()
        .growth(look.motion.rows())
        .virtual_rows(
            files.len(),
            space::LINE,
            |_: &State, at| format!("peek/{at}").into(),
            |state: &State, at| {
                let files = state.peek.as_ref().map(|own| &own.found);
                let Some(Found::Files(files)) = files else {
                    return rune::el();
                };
                files
                    .get(at)
                    .map_or_else(rune::el, |own| row(state, &state.look(), own))
            },
        );
    #[expect(clippy::cast_precision_loss, reason = "a handful")]
    let high = files.len().min(SEEN) as f32 * space::LINE;
    below(0.0)
        .w_full()
        .child(line(head, type_::SECOND, theme.ink_soft))
        .child(
            below(0.0)
                .key("peek/list")
                .h(high)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
}

fn row(state: &State, look: &Look, own: &Inside) -> El {
    beside(space::SNUG)
        .w_full()
        .h(space::LINE)
        .child(
            line(&*own.name, type_::BODY, look.theme.ink)
                .help_when_truncated(&*own.name)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            line(
                state.units().size(own.size),
                type_::SECOND,
                look.theme.ink_soft,
            )
            .shrink_by(0.0),
        )
}

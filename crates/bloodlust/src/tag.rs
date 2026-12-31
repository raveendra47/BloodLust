//! The tag: a small window about one download from the browser. It asks what to do with the link,
//! then shows how far the file is, and at the end it opens it. The large window can stay closed.

use bloodlust_art::widgets::{Button, below, beside, line, stepper, uncut};
use bloodlust_art::{Blade, Edge, Look, Plate, Sign, blade, sign, space, type_};
use bloodlust_host::system::{middle_of_screen, to_the_top};
use bloodlust_link::protocol::{
    Download, Draft, DraftEdit, DraftItem, Event, Id, Msg, Start, Status,
};
use rune::{CloseResponse, Cx, El, SharedWindowSpec, Tx, WindowHandle, WindowOptions};

use crate::app::State;
use crate::dialogs::offer::{known, lack};
use crate::figures;
use crate::keys::Command;
use crate::list::is_measured;
use crate::pages::blades::state_of;
use crate::view::{around, at_hand, zoom};
use crate::{window, words};

pub(crate) const SIZE: (f32, f32) = (420.0, 196.0);
const TITLE: &str = "BloodLust, one download";
/// How far its corners are cut off.
const CUT: f32 = 10.0;
/// How high the blade is.
const STEEL: f32 = 16.0;

#[derive(Default)]
pub(crate) struct Tag {
    window: Option<WindowHandle>,
    /// How large everything in it is drawn.
    part: f32,
    /// The browser has sent a link, and the core has not said yet what it is.
    awaited: bool,
    /// It opens with the next frame.
    called: bool,
    about: About,
    /// Somebody has seen that the file is there.
    told: bool,
}

#[derive(Default)]
enum About {
    /// The links that are about to be added.
    #[default]
    Offer,
    /// This one was taken. The download that comes of it has the same link, and a higher number than
    /// all before.
    Taken {
        url: String,
        last: Id,
    },
    One(Id),
}

impl Tag {
    fn is_there(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| !window.is_closed())
    }

    fn close(&mut self) {
        if let Some(window) = self.window.take() {
            window.close();
        }
        self.about = About::Offer;
    }

    /// The large window goes on with new links. One that shows a download stays.
    pub(crate) fn give_way(&mut self) {
        self.awaited = false;
        self.called = false;
        if !matches!(self.about, About::One(_)) {
            self.close();
        }
    }
}

impl State {
    /// The browser sends a link that there is a question about. The one who writes in the large
    /// dialog already goes on there.
    pub(crate) fn ask_for_browser(&mut self) {
        let small = self.setting(|settings| settings.browser.small) == Some(true);
        let busy = self.form.is_some() && !self.is_asked_in_tag();
        if small && !busy && self.missed.is_none() {
            self.tag.awaited = true;
        } else {
            self.ask_in_window();
        }
    }

    /// The question about new links is in the large window from here on.
    pub(crate) fn ask_in_window(&mut self) {
        self.tag.give_way();
        window::show();
    }

    /// Whether the question about new links is in the small window, and not in the large one.
    pub(crate) fn is_asked_in_tag(&self) -> bool {
        self.tag.called || self.tag.is_there() && !matches!(self.tag.about, About::One(_))
    }

    /// Sees what the core makes of a link that the browser has sent.
    pub(crate) fn hear_for_tag(&mut self, event: &Event) {
        if !self.tag.awaited {
            return;
        }
        match event {
            Event::Draft(Some(_)) => {
                self.tag.awaited = false;
                self.tag.called = true;
                self.tag.about = About::Offer;
            }
            // There is nothing to ask, and the large window says why.
            Event::Notice(_) => {
                self.tag.awaited = false;
                window::show();
            }
            _ => {}
        }
    }

    /// Opens it, closes it when it is about nothing any more, and finds the download that has come
    /// of a link.
    pub(crate) fn tend_tag(&mut self, tx: &mut Tx) {
        if let About::Taken { url, last } = &self.tag.about
            && self.core.draft.is_none()
        {
            let mut all = self.core.downloads.values();
            let new = all.find(|own| own.id > *last && own.url == *url);
            self.tag.about = new.map_or(About::Offer, |own| About::One(own.id));
            self.tag.told = false;
        }
        let part = zoom(self);
        let size = (SIZE.0 * part, SIZE.1 * part);
        if std::mem::take(&mut self.tag.called) {
            if !self.tag.is_there() {
                self.tag.window = Some(tx.open_shared_window(spec(size)));
                self.tag.part = part;
            }
            to_the_top(TITLE);
        }
        if !self.tag.is_there() {
            return;
        }
        // The large window says what has happened, and nothing here can be answered any more.
        if self.dead.is_some() {
            self.tag.close();
            window::show();
            return;
        }
        let changed = (self.tag.part - part).abs() > 0.001;
        if let Some(window) = self.tag.window.as_ref().filter(|_| changed) {
            window.set_size_limits(Some(size), Some(size));
            window.resize_instant(size);
            self.tag.part = part;
        }
        let own = self.tagged().map(|own| own.status);
        if own == Some(Status::Finished) && !self.tag.told {
            self.tag.told = true;
            to_the_top(TITLE);
        }
        let over = match self.tag.about {
            About::One(_) => own.is_none(),
            About::Offer | About::Taken { .. } => self.core.draft.is_none(),
        };
        if over {
            self.tag.close();
        }
    }

    /// Closed in a way that the system has. The question goes with its links, and the window
    /// when the core has let them go: the large one would ask about them until then.
    fn may_close_tag(&mut self, _: &mut Tx) -> CloseResponse {
        if matches!(self.tag.about, About::One(_)) {
            self.tag.close();
            return CloseResponse::Close;
        }
        self.send(Msg::CloseDraft);
        CloseResponse::Defer
    }

    /// The download that it is about.
    fn tagged(&self) -> Option<&Download> {
        let About::One(id) = self.tag.about else {
            return None;
        };
        self.core.downloads.get(&id).map(|own| &**own)
    }

    fn take_tagged(&mut self, start: Start) {
        if !self.can_accept() {
            return;
        }
        let draft = self.core.draft.as_ref().filter(|draft| draft.chosen == 1);
        let alone = draft.and_then(|draft| draft.items.iter().find(|item| item.chosen));
        if let Some(item) = alone.filter(|_| start == Start::Now) {
            let url = item.url.clone();
            let last = self.core.downloads.keys().max().copied().unwrap_or(0);
            self.tag.about = About::Taken { url, last };
        }
        self.accept(start);
    }
}

fn spec(size: (f32, f32)) -> SharedWindowSpec<State> {
    let mut options = WindowOptions::default().min_size(size).max_size(size);
    options.transparent = true;
    options.borderless = true;
    options.resizable = false;
    let spec = SharedWindowSpec::new("tag", TITLE, size, view)
        .options(options)
        .open_inactive()
        .poll(State::poll)
        .on_close_request(State::may_close_tag)
        .on_placement(|_, placement, _| {
            window::note_tag(&placement);
            false
        });
    // The system would put it into a corner.
    match window::place_of_tag().or_else(|| middle_of_screen(size)) {
        Some(at) => spec.logical_position(at),
        None => spec,
    }
}

pub(crate) fn view(state: &State, cx: &mut Cx<State>) -> El {
    cx.zoom(zoom(state));
    let look = &state.look_of(&around(cx));
    cx.reduced_motion(look.motion.is_reduced());
    at_hand(look, cx);
    let theme = &look.theme;
    let draft = state.core.draft.as_deref();
    let inside = match state.tag.about {
        About::One(_) => state.tagged().map(|own| one(state, look, own)),
        About::Offer | About::Taken { .. } => draft.map(|draft| question(state, look, draft)),
    };
    let whole = below(space::SNUG)
        .key("tag")
        .size(SIZE.0, SIZE.1)
        .padding(space::WIDE)
        .role("region")
        .label(TITLE)
        .window_drag_only()
        .children(inside);
    Plate::new(Edge::Cut(CUT), theme.vault, theme.line).under(look, whole)
}

fn head(look: &Look, own: Sign, title: &str, close: El) -> El {
    beside(space::SNUG)
        .w_full()
        .child(sign(own, 20.0, look.theme.blood_bright))
        .child(line(title, type_::LABEL, look.theme.title).grow(1.0))
        .child(close)
}

fn foot(buttons: impl IntoIterator<Item = El>) -> El {
    beside(space::SNUG).w_full().children(buttons)
}

/// The words of a quiet button begin where all others do.
fn flush(button: El) -> El {
    rune::row().key("quiet").ml(-space::GAP).child(button)
}

fn name(look: &Look, name: &str) -> El {
    line(name, type_::NAME, look.theme.title)
        .w_full()
        .help_when_truncated(name)
}

fn question(state: &State, look: &Look, draft: &Draft) -> El {
    let ready = state.can_accept();
    let close = Button::sign(look, "tag/close", Sign::Close, "Cancel")
        .on_press(|state: &mut State| state.send(Msg::CloseDraft));
    let more = Button::quiet(look, "tag/more", "More").on_press(|state: &mut State| {
        state.ask_in_window();
    });
    let later = Button::plain(look, "tag/later", "Later")
        .disabled(!ready)
        .on_press(|state: &mut State| state.take_tagged(Start::Later));
    let now = Button::main(look, "tag/now", "Download")
        .disabled(!ready)
        .on_press(|state: &mut State| state.take_tagged(Start::Now))
        .autofocus();
    let ask = if draft.items.len() == 1 {
        "Download this file?"
    } else {
        "Download these files?"
    };
    let units = state.units();
    let (title, size, quality) = match &*draft.items {
        [only] => (
            only.name.clone(),
            known(state, look, only),
            quality(look, only),
        ),
        many => {
            let size = line(units.size(draft.size), type_::SECOND, look.theme.ink_soft);
            (figures::count(many.len(), "link", "links"), size, None)
        }
    };
    let size = match lack(state, draft) {
        Some(lack) => line(&*lack, type_::SECOND, look.theme.wound).help_when_truncated(&*lack),
        None => size,
    };
    let facts = beside(space::SNUG)
        .w_full()
        .h(space::LINE)
        .child(size)
        .children(quality);
    below(space::SNUG)
        .key("question")
        .w_full()
        .h_full()
        .role("dialog")
        .label(ask)
        .modal(false, |state: &mut State| state.send(Msg::CloseDraft))
        .child(head(look, Sign::Link, ask, close))
        .child(name(look, &title))
        .child(facts)
        .child(rune::el().grow(1.0))
        .child(foot([flush(more), rune::el().grow(1.0), later, now]))
}

/// The qualities of a stream. A menu would not fit into the window.
fn quality(look: &Look, item: &DraftItem) -> Option<El> {
    let most = u32::try_from(item.variants.len().checked_sub(1)?).ok()?;
    let shown = item.variants.get(usize::try_from(item.variant).ok()?)?;
    let key = item.key;
    // The best is the first of them, and more is better.
    let now = most.checked_sub(item.variant)?;
    let choose = move |state: &mut State, now: u32, _: &mut Tx| {
        let variant = most.saturating_sub(now);
        state.edit_draft(DraftEdit::Variant { key, variant });
    };
    (most > 0).then(|| {
        stepper(
            look,
            "tag/quality",
            "Quality",
            now,
            shown,
            [0, most],
            choose,
        )
    })
}

fn one(state: &State, look: &Look, own: &Download) -> El {
    let theme = &look.theme;
    let id = own.id;
    let status = words::status(own);
    let finished = own.status == Status::Finished;
    let numbers = state.moves.of(own, state.units());
    let quiet = |own: &crate::moves::Word| own.told(uncut("", type_::SECOND, theme.ink_soft));
    let steel = blade(
        look,
        "tag/blade",
        &format!("{}: {status}", own.name),
        Blade {
            state: state_of(own.status),
            share: &numbers.share,
            tide: &state.moves.tide,
            measured: is_measured(own),
            chosen: false,
            sign: None,
        },
        STEEL,
    );
    let facts = match &own.fault {
        Some(fault) => line(&*fault.title, type_::SECOND, theme.wound).help(&*fault.hint),
        None => beside(space::GAP)
            .w_full()
            .child(quiet(&numbers.amount).grow(1.0))
            .child(quiet(&numbers.speed))
            .child(quiet(&numbers.left)),
    };
    let close = Button::sign(look, "tag/close", Sign::Close, "Close")
        .on_press(|state: &mut State| state.tag.close());
    let gap = rune::el().key("gap").grow(1.0);
    let does = |key: &str, words: &str, command: Command| {
        let button = if command == Command::Open {
            Button::main(look, key, words)
        } else {
            Button::plain(look, key, words)
        };
        button.on_press(move |state: &mut State, tx: &mut Tx| {
            state.run_for(vec![id], command, tx);
            state.tag.close();
        })
    };
    let buttons = if finished && !own.missing {
        vec![
            gap,
            does("tag/folder", "Open folder", Command::Reveal),
            does("tag/open", "Open", Command::Open),
        ]
    } else {
        let all = Button::quiet(look, "tag/all", "All downloads")
            .on_press(|_: &mut State| window::show());
        let turn = state.turn_of(&[id]).map(|turn| {
            let (words, sign) = turn.words();
            Button::plain(look, "tag/turn", words)
                .with(sign)
                .on_press(move |state: &mut State| state.send(turn.message(vec![id])))
        });
        [flush(all), gap].into_iter().chain(turn).collect()
    };
    below(space::SNUG)
        .key("one")
        .w_full()
        .h_full()
        .on_escape(|state: &mut State, _: &mut Tx| state.tag.close())
        .child(head(look, Sign::Document, status, close))
        .child(name(look, &own.name))
        .child(steel)
        .child(facts)
        .child(rune::el().grow(1.0))
        .child(foot(buttons))
}

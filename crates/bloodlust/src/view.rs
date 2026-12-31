//! The window: the page, and what floats over it.

use bloodlust_art::widgets::{dark, help_look};
use bloodlust_art::{Around, Breadth, Look, POINTER, POINTER_LIT, backdrop, frame};
use bloodlust_link::protocol::Via;
use rune::{Cursor, Cx, El, Tx};

use crate::app::{Page, State};
use crate::dropped::drop_files;
use crate::pages::{covens, crypt, hunt, sanctum, stopped, welcome};
use crate::rail::{foot, rail};
use crate::title::{framed, handle, room};
use crate::{dialogs, figures, menu, pages, toasts};

/// Milliseconds after which nobody pulls at the window any more.
const STILL: i64 = 200;

pub(crate) fn view(state: &State, cx: &mut Cx<State>) -> El {
    let zoom = zoom(state);
    cx.zoom(zoom);
    let around = around(cx);
    let settled = settles(state, around.size, cx);
    let look = &*state.look_around(&Around { settled, ..around });
    cx.reduced_motion(look.motion.is_reduced());
    at_hand(look, cx);
    state.moves.tidy();

    let own_pointer = state.setting(|settings| settings.look.own_pointer);
    let pointer = own_pointer.unwrap_or(true).then(|| {
        cx.press_cursor(POINTER_LIT);
        POINTER
    });

    let narrow = look.breadth() == Breadth::Narrow;
    let own = cx.chrome_insets();
    let buttons = [own.leading / zoom, own.trailing / zoom];
    let framed = framed(look, cx.is_maximized());
    let [side, foot_room] = room(framed);
    state.room.set(pages::room(state, look, side));
    state.moves.see(look, state.room.get());
    let alive = state.dead.is_none();
    let whole = !alive || state.new;
    let places = match &state.dead {
        Some(dead) => [None, Some(stopped::view(look, dead))],
        None if state.new => [None, Some(welcome::view(state, look))],
        None => [
            (!narrow).then(|| rail(state, look)),
            Some(page(state, look, cx)),
        ],
    };
    let places = places.into_iter().flatten();
    rune::col()
        .key("window")
        .w_full()
        .h_full()
        .cursor(pointer.unwrap_or(Cursor::Default))
        .child(backdrop(look))
        .child(handle(look, cx, zoom))
        .child(
            rune::row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(side)
                .pb(foot_room)
                .children(places),
        )
        .children((!whole && narrow).then(|| foot(state, look)))
        .child(frame(look, "BloodLust", framed, buttons).key("frame"))
        .children(alive.then(|| over(state, look, cx)).into_iter().flatten())
        .on_paste(|state: &mut State, text: &str, _: &mut Tx| state.offer(Via::Clipboard, text))
        .on_drop_text(|state: &mut State, text: &str, _: &mut Tx| state.offer(Via::Drop, text))
        .on_drop_files(drop_files)
}

/// What the keyboard and the pointer find in a window.
pub(crate) fn at_hand(look: &Look, cx: &mut Cx<State>) {
    cx.press_on_return();
    cx.focus_ring(2.0, 2.0, look.theme.blood_bright);
    cx.help_look(help_look(look));
}

/// Whether the window has kept its size for a while, so that nobody is pulling at it.
fn settles(state: &State, size: (f32, f32), cx: &Cx<State>) -> bool {
    let now = figures::now();
    let (was, since) = state.size.get();
    let since = match was {
        Some(was) if was != size => now,
        Some(_) => since,
        // Nobody has pulled it to its first size.
        None => 0,
    };
    state.size.set((Some(size), since));
    // A clock can be set back.
    let pulled = (0..STILL).contains(&(now - since));
    if pulled {
        cx.wake_at_unix(since + STILL);
    }
    !pulled
}

/// What a window has around it.
pub(crate) fn around(cx: &Cx<State>) -> Around {
    let own = Around::of(cx);
    // Pictures have both, whatever they are painted with and whoever looks. Tests say it themselves,
    // so that they mean the same with this feature and without it.
    let picture = cfg!(all(feature = "snap", not(test)));
    Around {
        liquid: own.liquid || picture,
        active: own.active || picture,
        ..own
    }
}

/// How large everything is drawn, 1 being as designed.
pub(crate) fn zoom(state: &State) -> f32 {
    let settings = state.core.settings.as_ref();
    let percent = settings.map_or(100, |settings| settings.look.scale);
    f32::from(u16::try_from(percent.clamp(75, 200)).unwrap_or(100)) / 100.0
}

/// The page that is open.
fn page(state: &State, look: &Look, cx: &Cx<State>) -> El {
    let page = match state.page {
        Page::Hunt => hunt::view(state, look, cx),
        Page::Crypt => crypt::view(state, look, cx),
        Page::Covens => covens::view(state, look),
        Page::Sanctum => sanctum::view(state, look),
    };
    look.motion.page(
        rune::row()
            .key(state.page.key())
            .grow(1.0)
            .h_full()
            .min_w(0.0)
            .child(page),
    )
}

/// What floats over the page, the lowest first.
fn over(state: &State, look: &Look, cx: &Cx<State>) -> impl Iterator<Item = El> {
    let detail = pages::detail::over(state, look);
    let dialogs = [
        (!state.is_asked_in_tag())
            .then(|| dialogs::offer::dialog(state, look))
            .flatten(),
        dialogs::ask(state, look),
        dialogs::countdown::dialog(state, look, cx),
    ];
    // A question can come while an offer is open: the dark lies right under the uppermost.
    let upper = dialogs.iter().rposition(Option::is_some);
    let mut under = Some(dark(look, "dark/dialog", upper.is_some()));
    let dialogs = dialogs.into_iter().enumerate().flat_map(move |(at, own)| {
        let dark = under.take_if(|_| at == upper.unwrap_or_default());
        [dark, own]
    });
    let all = [
        Some(dark(look, "dark/detail", detail.is_some())),
        detail,
        toasts::toasts(state, look),
        menu::rows(state, look),
    ];
    all.into_iter().chain(dialogs).flatten()
}

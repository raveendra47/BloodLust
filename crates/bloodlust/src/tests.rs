//! The whole window without a display.

mod acts;
mod covens;
mod crypt;
mod door;
mod ends;
mod familiar;
mod hands;
mod keyring;
mod layout;
mod lists;
mod meanwhile;
mod offer;
mod places;
mod rail;
mod start;
mod tag;
mod written;

use bloodlust_link::protocol::{Download, Event, Pulse, Status};
use rune::{Env, RenderTier, Runtime};

use crate::app::State;
use crate::list::Filter;
use crate::scenes::{self, Scene};

const FRAME: f64 = 1.0 / 60.0;

/// The window with a scene in it, after everything has come to its place. Somebody works in it,
/// and a graphics card draws it.
fn window(size: (f32, f32), scene: Scene) -> Runtime<State> {
    // The time of a test is the one that it gives.
    let mut window = crate::app(State::poll_at).headless_runtime(size, Env::new(true, 1.0));
    window.set_render_tier(Some(RenderTier::HardwareGpu));
    window.window_focus(true);
    window.update(|state, _| (scene.1)(state));
    settle(&mut window);
    window
}

/// A link that the core has just made a question of.
fn offered() -> Event {
    let mut state = State::new();
    (scenes::named("offer").1)(&mut state);
    Event::Draft(state.core.draft.as_deref().cloned())
}

/// Lets everything come to its place. What is alive goes on for good.
fn settle(window: &mut Runtime<State>) {
    // A second, which is longer than anything takes. A spring does not care how it is cut.
    for _ in 0..8 {
        window.frame(1.0 / 8.0);
    }
}

/// What runs is paused, so that nothing in the window moves by itself.
fn nothing_runs(state: &mut State) {
    let mut changed: Vec<Download> = state
        .core
        .downloads
        .values()
        .map(|download| (**download).clone())
        .collect();
    for download in &mut changed {
        if Filter::of(download.status) == Filter::Running {
            download.status = Status::Paused;
        }
    }
    let gone = Vec::new();
    state.apply(Event::Downloads { changed, gone });
    state.apply(Event::Pulse(Pulse::default()));
}

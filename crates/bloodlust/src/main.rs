//! BloodLust: the window. What it shows comes from the core, a program of its own, and what a
//! person does here goes there.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod args;
mod bridge;
mod commands;
mod desk;
mod dialogs;
mod drag;
mod dropped;
mod echo;
mod familiar;
mod figures;
mod keyring;
mod keys;
mod knocks;
mod list;
mod menu;
mod moves;
mod offer;
mod pages;
mod peek;
mod rail;
#[cfg(any(test, feature = "snap"))]
mod scenes;
mod seals;
mod self_test;
mod sounds;
mod start;
mod stir;
mod tag;
#[cfg(test)]
mod tests;
mod title;
mod toasts;
mod tray;
mod view;
mod window;
mod words;

use std::process::ExitCode;

use bloodlust_host::{notify, system};
use rune::{App, AppSpec, Tx};

use app::State;
use bridge::Bridge;
use desk::Desk;
use start::Purpose;

/// The window's size at the first start, and the least it can be made.
const SIZE: (f32, f32) = (1280.0, 800.0);
const LEAST: (f32, f32) = (480.0, 420.0);

fn main() -> ExitCode {
    // Rune reads the arguments: which scene, and where to.
    #[cfg(feature = "snap")]
    if std::env::args_os().any(|arg| arg == "--snap") {
        app(State::poll).run();
        return ExitCode::SUCCESS;
    }
    // At log out, or Ctrl+C in a terminal. Without it a signal ends the program as it always did.
    let _ = system::on_end(window::quit);
    // A click on a message may be why the program was started, so this comes before the window.
    notify::on_click(|id| State::message_clicked(&id));
    start::start(std::env::args_os().skip(1), open)
}

/// Opens the window, or leaves it in the tray until somebody wants it.
fn open() {
    let mut app = app(State::poll);
    if let Some(Purpose {
        folders,
        background,
        ..
    }) = start::purpose()
    {
        if let Ok(folders) = folders {
            app = window::place(app, &folders.data);
        }
        if *background {
            app = app.windowless();
        }
    }
    window::known(app).run();
}

fn app(poll: fn(&mut State, f64, &mut Tx) -> bool) -> App<State> {
    // No sentence ends with one word on a line of its own.
    rune::text::set_pretty_wrap(true);
    App::new(AppSpec::<State> {
        min_size: Some(LEAST),
        setup: Some(|state, wake| {
            state.bridge = Some(bridge(wake));
            state.desk = Desk::around(start::purpose().is_some_and(|own| own.desktop));
            state.new |= window::is_new();
            state.knocks.extend(start::purpose().and_then(Purpose::knock));
        }),
        poll: Some(poll),
        on_key: Some(commands::last),
        fonts: &bloodlust_art::type_::FONTS,
        families: bloodlust_art::type_::FAMILIES,
        #[cfg(feature = "snap")]
        scenes: scenes::ALL,
        ..AppSpec::new(window::TITLE, SIZE, State::new, view::view)
    })
    .app_id("io.github.yappologistic.BloodLust")
    .titlebar(title::titlebar())
    .on_key_capture(commands::first)
    .on_quit_request_with_reason(State::may_quit)
    .on_close_request(State::may_close)
    .on_close(State::closed)
    .keep_running()
    .on_focus(State::is_here)
    .on_clipboard_change(State::clipboard_changed)
    .on_open_url(State::called)
    // Rune ends the process without dropping anything. The core has written all it knows when
    // this returns, and the windows are hidden by then.
    .on_quit(|state, _| {
        window::leave();
        state.desk.tray = None;
        let files = state.last_files();
        state.tell_origins(files);
        state.desk.finish();
        state.desk = Desk::default();
    })
}

/// A core would put its own state over that of a scene or a test, and those have no purpose.
fn bridge(wake: rune::Waker) -> Bridge {
    match start::purpose() {
        Some(purpose) => Bridge::start(purpose.folders.clone(), wake),
        None => Bridge::off(),
    }
}

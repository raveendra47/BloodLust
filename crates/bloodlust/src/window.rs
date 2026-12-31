//! The window as the system has it: brought back from the tray and to the front, changed from
//! other threads, and opened again where it was.

use std::cell::Cell;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use bloodlust_host::system::to_the_top;
use rune::prefs::Prefs;
use rune::{App, AppHandle, Display, Tx, WindowPlacement, displays};

use crate::app::State;
use crate::start;

/// There is one window, and it is asked for from the tray, the door and the command line.
static HANDLE: OnceLock<AppHandle<State>> = OnceLock::new();

/// What the window is called.
pub(crate) const TITLE: &str = "BloodLust";

/// Beside the core's own files.
const FILE: &str = "window.json";
const PLACE: &str = "place";
/// Where the small window is, in points.
const FAMILIAR: &str = "familiar";
/// Where the one about a download is.
const TAG: &str = "tag";
/// Whether the first start is over.
const MET: &str = "met";

thread_local! {
    /// Where the window is now. A window has one thread.
    static LAST: Cell<Option<WindowPlacement>> = const { Cell::new(None) };
    static FAMILIAR_LAST: Cell<Option<[f64; 2]>> = const { Cell::new(None) };
    static TAG_LAST: Cell<Option<[f64; 2]>> = const { Cell::new(None) };
}

/// Remembers the way to the window of this app.
pub(crate) fn known(app: App<State>) -> App<State> {
    let _ = HANDLE.set(app.handle());
    app
}

/// Shows the window and brings it to the front, wherever it is.
pub(crate) fn show() {
    if let Some(handle) = HANDLE.get() {
        handle.open();
        to_the_top(TITLE);
    }
}

/// Changes the state from any thread. What comes of it moves as if a hand had done it.
pub(crate) fn update(change: impl FnOnce(&mut State, &mut Tx) + Send + 'static) {
    if let Some(handle) = HANDLE.get() {
        handle.update(|state, tx| {
            tx.animated();
            change(state, tx);
        });
    }
}

/// Asks the program to end, as a person does.
pub(crate) fn ask_to_quit() {
    if let Some(handle) = HANDLE.get() {
        handle.request_quit();
    }
}

/// Ends the program without a question: the system wants it to.
pub(crate) fn quit() {
    update(|state, tx| {
        state.ending = true;
        tx.quit();
    });
}

/// Opens the window where it was, as `data` has it.
pub(crate) fn place(app: App<State>, data: &Path) -> App<State> {
    let saved = Prefs::at(data.join(FILE)).get::<Vec<i64>>(PLACE);
    let app = app.on_placement(|_, placement, _| {
        note(placement);
        false
    });
    match saved.as_deref().and_then(unpack) {
        Some(placement) => app.window_placement(placement),
        None => app,
    }
}

/// How large the window is in pixels, asked from any thread.
pub(crate) fn size() -> Option<(u32, u32)> {
    let (tell, heard) = std::sync::mpsc::channel();
    update(move |_, _| {
        let _ = tell.send(LAST.get().map(|placement| placement.content_size));
    });
    heard.recv_timeout(ANSWER).ok().flatten()
}

/// Longer than a busy window takes for a frame.
const ANSWER: Duration = Duration::from_secs(10);

/// The next window with this data opens here.
pub(crate) fn keep(data: &Path, placement: &WindowPlacement) {
    // Not worth a word: the window only opens at its usual size next time.
    let _ = Prefs::at(data.join(FILE)).set(PLACE, &pack(placement));
}

/// Writes down where the window is, as it closes.
pub(crate) fn leave() {
    let Some(folders) = start::folders_of_window() else {
        return;
    };
    let data = &folders.data;
    if let Some(placement) = LAST.take() {
        keep(data, &placement);
    }
    for (name, last) in [(FAMILIAR, &FAMILIAR_LAST), (TAG, &TAG_LAST)] {
        if let Some(at) = last.get() {
            let _ = Prefs::at(data.join(FILE)).set(name, &at);
        }
    }
}

/// Remembers where the small window is.
pub(crate) fn note_familiar(placement: &WindowPlacement) {
    FAMILIAR_LAST.set(Some(point_of(placement)));
}

/// Remembers where the one about a download is.
pub(crate) fn note_tag(placement: &WindowPlacement) {
    TAG_LAST.set(Some(point_of(placement)));
}

fn point_of(placement: &WindowPlacement) -> [f64; 2] {
    let point = |at: i32| f64::from(at) / placement.scale;
    [point(placement.position.0), point(placement.position.1)]
}

/// Where the small window was the last time.
pub(crate) fn place_of_familiar() -> Option<(f64, f64)> {
    last_place(FAMILIAR, FAMILIAR_LAST.get())
}

/// Where the one about a download was the last time.
pub(crate) fn place_of_tag() -> Option<(f64, f64)> {
    last_place(TAG, TAG_LAST.get())
}

fn last_place(name: &str, last: Option<[f64; 2]>) -> Option<(f64, f64)> {
    let saved = || {
        let folders = start::folders_of_window()?;
        Prefs::at(folders.data.join(FILE)).get(name)
    };
    let [x, y] = last.or_else(saved)?;
    let screens = displays();
    let is_there = is_on_screen((x, y), &screens) && (!cfg!(windows) || fits_all((x, y), &screens));
    is_there.then_some((x, y))
}

/// Whether it can be seen with the scale of any of them. Windows opens a window with one that may not
/// be that of the screen where it belongs.
fn fits_all((x, y): (f64, f64), screens: &[Display]) -> bool {
    screens.iter().all(|one| {
        let as_if = |screen: &Display| Display {
            scale: one.scale,
            ..screen.clone()
        };
        let screens: Vec<_> = screens.iter().map(as_if).collect();
        is_on_screen((x, y), &screens)
    })
}

/// Whether the upper left of a small window can be seen there. A screen may have gone since. The
/// place says nothing about its scale, so any screen that fits will do.
fn is_on_screen((x, y): (f64, f64), screens: &[Display]) -> bool {
    const GRIP: f64 = 40.0;
    let within = |at: f64, start: i32, length: u32, scale: f64| {
        let start = f64::from(start) / scale;
        at + GRIP > start && at + GRIP < start + f64::from(length) / scale
    };
    let mut fitting = screens.iter().filter(|screen| {
        within(x, screen.position.0, screen.size.0, screen.scale)
            && within(y, screen.position.1, screen.size.1, screen.scale)
    });
    screens.is_empty() || fitting.next().is_some()
}

/// Whether nobody has used the program with this data yet.
pub(crate) fn is_new() -> bool {
    let folders = start::folders_of_window();
    folders.is_some_and(|own| !Prefs::at(own.data.join(FILE)).get(MET).unwrap_or(false))
}

/// The first start is over, for good.
pub(crate) fn met() {
    if let Some(folders) = start::folders_of_window() {
        // Not worth a word: it only says hello once more.
        let _ = Prefs::at(folders.data.join(FILE)).set(MET, &true);
    }
}

/// Remembers where the window is, unless it is hidden or fills the screen for a while.
fn note(placement: WindowPlacement) {
    if !placement.minimized && !placement.full_screen {
        LAST.set(Some(placement));
    }
}

/// The numbers that are kept: where, how large, the scale in hundredths, and whether it fills the
/// screen.
fn pack(placement: &WindowPlacement) -> Vec<i64> {
    let usual = (placement.position, placement.content_size);
    let (at, size) = placement.restore.unwrap_or(usual);
    #[expect(clippy::cast_possible_truncation, reason = "a scale of a few hundred")]
    let scale = (placement.scale * 100.0).round() as i64;
    vec![
        at.0.into(),
        at.1.into(),
        size.0.into(),
        size.1.into(),
        scale,
        placement.maximized.into(),
    ]
}

fn unpack(numbers: &[i64]) -> Option<WindowPlacement> {
    let [x, y, width, height, scale, maximized] = *numbers else {
        return None;
    };
    let within = |number: i64, least: u32, most: u32| {
        let number = u32::try_from(number).ok()?;
        (least..=most).contains(&number).then_some(number)
    };
    let position = (i32::try_from(x).ok()?, i32::try_from(y).ok()?);
    Some(WindowPlacement {
        position,
        content_position: position,
        content_size: (within(width, 200, 20_000)?, within(height, 200, 20_000)?),
        scale: f64::from(within(scale, 50, 800)?) / 100.0,
        maximized: maximized != 0,
        ..WindowPlacement::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> WindowPlacement {
        WindowPlacement {
            position: (-40, 80),
            content_position: (-40, 80),
            content_size: (1400, 900),
            scale: 1.25,
            maximized: true,
            ..WindowPlacement::default()
        }
    }

    #[test]
    fn a_window_comes_back_as_it_was() {
        assert_eq!(unpack(&pack(&some())), Some(some()));
    }

    #[test]
    fn a_window_that_filled_the_screen_goes_back_to_its_own_size() {
        let placement = WindowPlacement {
            restore: Some(((10, 20), (1200, 800))),
            ..some()
        };
        let back = unpack(&pack(&placement)).unwrap();
        assert_eq!((back.position, back.content_size), ((10, 20), (1200, 800)));
        assert!(back.maximized);
    }

    #[test]
    fn a_window_that_is_hidden_as_it_closes_comes_back_where_it_was_seen() {
        note(some());
        note(WindowPlacement {
            minimized: true,
            position: (-32_000, -32_000),
            ..some()
        });
        assert_eq!(LAST.take(), Some(some()));
    }

    #[test]
    fn a_small_window_does_not_come_back_on_a_screen_that_is_gone() {
        let screen = |x: i32, scale: f64| Display {
            id: None,
            name: None,
            position: (x, 0),
            size: (1920, 1080),
            scale,
            primary: x == 0,
        };
        let both = [screen(0, 1.0), screen(1920, 1.0)];
        assert!(is_on_screen((2400.0, 300.0), &both));
        assert!(!is_on_screen((2400.0, 300.0), &both[..1]));
        assert!(is_on_screen((-10.0, -10.0), &both));
        // Where windows go that are hidden.
        assert!(!is_on_screen((-32_000.0, -32_000.0), &both));
        assert!(!is_on_screen((1200.0, 100.0), &[screen(0, 2.0)]));
        let mixed = [screen(0, 2.0), screen(1920, 1.0)];
        assert!(is_on_screen((2400.0, 300.0), &mixed) && !fits_all((2400.0, 300.0), &mixed));
        assert!(fits_all((1000.0, 100.0), &mixed) && fits_all((2400.0, 300.0), &both));
        // Not every system says what screens there are.
        assert!(is_on_screen((5.0, 5.0), &[]));
    }

    #[test]
    fn nonsense_in_the_file_opens_the_window_as_new() {
        for numbers in [
            &[][..],
            &[0; 6],
            &[0, 0, 1280, 800, 9000, 0],
            &[i64::MAX; 6],
        ] {
            assert_eq!(unpack(numbers), None);
        }
    }
}

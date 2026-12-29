//! The browser hands its downloads over. The extension there knows a key.

use bloodlust_art::widgets::{Button, below, beside, line, section, words};
use bloodlust_art::{Look, Sign, space, type_};
use bloodlust_host::door;
use bloodlust_link::protocol::{Settings, Tone};
use rune::{El, Tx};

use super::control::{filled, long, turned};
use super::written::{What, field};
use crate::app::State;

/// Store listings and manual installation fallback.
const CHROME_STORE: &str =
    "https://chromewebstore.google.com/detail/bloodlust/<CWS_EXTENSION_ID>";
const FIREFOX_ADDONS: &str = "https://addons.mozilla.org/firefox/addon/<AMO_SLUG>/";
const HOW: &str = "https://github.com/yappologistic/BloodLust/blob/main/docs/browser.md";

pub(super) fn view(state: &State, look: &Look) -> Vec<El> {
    let on = [
        "Take downloads from the browser",
        "The extension talks to BloodLust on this computer and to nobody else.",
    ];
    let quiet = [
        "Add them without a question",
        "Otherwise you can choose the folder and the queue first.",
    ];
    let mut all = vec![
        section(look, "Browser", None),
        turned(state, look, "browser", on, |settings| {
            &mut settings.browser.on
        }),
    ];
    if state.setting(|settings| settings.browser.on) == Some(true) {
        let hint = "Change it only when another program has it.";
        all.extend([
            turned(state, look, "quiet", quiet, |settings| {
                &mut settings.browser.quiet
            }),
            filled(
                look,
                What::Port.label(),
                hint,
                field(state, look, What::Port),
            ),
            section(look, "Pair a browser", None),
            steps(look),
            long(look, "Key for the extension", key(state, look)),
        ]);
    }
    all
}

/// What the extension wants to know, in one text.
fn pairing(settings: &Settings) -> String {
    format!("{}:{}", settings.browser.port, settings.browser.key)
}

fn steps(look: &Look) -> El {
    let steps = [
        "1. Install the extension from your browser's store.",
        "2. Copy the key, paste it into the settings of the extension and press Pair.",
    ];
    let steps = steps.map(|step| words(step, type_::BODY, look.theme.ink_soft));
    let chrome = Button::quiet(look, "sanctum/chrome", "Chrome Web Store")
        .with(Sign::Open)
        .on_press(|state: &mut State, tx: &mut Tx| state.browse(CHROME_STORE, tx));
    let firefox = Button::quiet(look, "sanctum/firefox", "Firefox Add-ons")
        .with(Sign::Open)
        .on_press(|state: &mut State, tx: &mut Tx| state.browse(FIREFOX_ADDONS, tx));
    let manual = Button::quiet(look, "sanctum/how", "Manual install")
        .with(Sign::Open)
        .on_press(|state: &mut State, tx: &mut Tx| state.browse(HOW, tx));
    below(space::TIGHT)
        .py(space::SNUG)
        .children(steps)
        .child(
            beside(space::GAP)
                .ml(-space::GAP)
                .child(chrome)
                .child(firefox)
                .child(manual),
        )
}

fn key(state: &State, look: &Look) -> El {
    let pairing = state.setting(|settings| pairing(settings));
    let pairing = pairing.unwrap_or_default();
    let shown = line(&*pairing, type_::BODY, look.theme.ink)
        .grow(1.0)
        .min_w(0.0);
    let copy = Button::main(look, "sanctum/copy", "Copy key").on_press(
        move |state: &mut State, tx: &mut Tx| {
            tx.copy(pairing.clone());
            state.tell(Tone::Good, "The key is copied.", "");
        },
    );
    let renew = Button::quiet(look, "sanctum/renew", "New key").on_press(renew);
    beside(space::GAP)
        .w_full()
        .child(shown)
        .child(renew)
        .child(copy)
}

/// Nobody who knew the old one gets in any more.
fn renew(state: &mut State) {
    match door::fresh_key() {
        Ok(key) => {
            state.change(|settings| settings.browser.key = key);
            let hint = "Every browser has to be paired once more.";
            state.tell(Tone::Info, "There is a new key.", hint);
        }
        Err(problem) => {
            state.tell(Tone::Bad, "There is no new key.", &problem.to_string());
        }
    }
}
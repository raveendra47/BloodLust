//! What the program does with the rest of the desktop: messages and sounds, links that are
//! copied, the start with the system, and a computer that stays awake.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bloodlust_host::awake::Awake;
use bloodlust_host::{notify, sound, system};
use bloodlust_link::protocol::{Category, Download, Event, Id, Omen, Settings, Status, Tone, Via};
use rune::{ClipboardContent, CloseResponse, Tx};

use crate::app::State;
use crate::args::is_link;
use crate::bridge::{Bridge, Incoming};
use crate::figures;
use crate::sounds;
use crate::tray::Sign;
use crate::window;

/// How long the end of the program waits for a virus scanner.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct Desk {
    pub(crate) tray: Option<Sign>,
    awake: Option<Awake>,
    /// Whether a person is in the window now, and sees everything without a message.
    here: bool,
    /// Whether there is a desktop at all. On some systems it may only be touched while the loop of
    /// a real window runs, so nothing here does anything without it.
    there: bool,
    /// Those that tell the system where a file is from.
    marking: Vec<JoinHandle<()>>,
    /// Taken from the list while they ran. The file of one that was almost there stays, and gets
    /// its name later.
    left: HashMap<Id, Arc<Download>>,
}

impl Desk {
    /// The desktop around a window. `there` is false for a window that only a test looks into.
    pub(crate) fn around(there: bool) -> Self {
        Self {
            there,
            ..Self::default()
        }
    }

    /// Waits for what must not be cut off, but not for long.
    pub(crate) fn finish(&mut self) {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end && self.marking.iter().any(|own| !own.is_finished()) {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.marking.clear();
    }

    /// Nothing that was taken from the list can finish any more.
    pub(crate) fn nothing_runs(&mut self) {
        self.left.clear();
    }
}

/// What came to an end since the last look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ends {
    pub(crate) finished: Vec<Id>,
    pub(crate) failed: Vec<Id>,
}

/// Those of `changed` that end now. What was so before does not end, and what nobody had heard
/// of is an old one that the core tells about as it starts.
pub(crate) fn ends(before: &HashMap<Id, Arc<Download>>, changed: &[Download]) -> Ends {
    let mut ends = Ends::default();
    for new in changed {
        let Some(old) = before.get(&new.id).filter(|old| old.status != new.status) else {
            continue;
        };
        match new.status {
            Status::Finished if !old.missing => ends.finished.push(new.id),
            Status::Failed => ends.failed.push(new.id),
            _ => {}
        }
    }
    ends
}

impl State {
    /// Another state of the settings has come. `old` is `None` at the start.
    pub(crate) fn settle(&mut self, old: Option<&Settings>) {
        let Some(settings) = self.core.settings.clone() else {
            return;
        };
        let problem = self
            .bridge
            .as_ref()
            .and_then(|bridge| bridge.let_browsers_in(&settings.browser).err());
        if let Some(problem) = problem {
            let hint = format!("Try another port in the settings. {problem}");
            self.tell(Tone::Bad, "The browser cannot reach BloodLust.", &hint);
        }
        if !self.desk.there {
            return;
        }
        let system = &settings.system;
        if system.tray != self.desk.tray.is_some() {
            self.desk.tray = system.tray.then(Sign::hang).flatten();
        }
        if let Some(old) = old
            && old.system.start_with_system != system.start_with_system
        {
            start_with_system(system.start_with_system);
        }
        self.stay_awake();
    }

    /// Holds the computer awake for as long as something runs, and tells the tray.
    pub(crate) fn stay_awake(&mut self) {
        if !self.desk.there {
            return;
        }
        let settings = self.core.settings.as_ref();
        let wanted = settings.is_some_and(|settings| settings.system.keep_awake)
            && self.core.pulse.running > 0;
        if wanted != self.desk.awake.is_some() {
            self.desk.awake = wanted
                .then(|| Awake::hold("Downloads are running"))
                .flatten();
        }
        if let Some(tray) = &self.desk.tray {
            tray.tell(&self.core.pulse);
        }
    }

    pub(crate) fn is_here(&mut self, here: bool, _: &mut Tx) {
        self.desk.here = here;
    }

    /// The window is closed, and the program may go on in the tray. Nobody says then that the
    /// person has left the window.
    pub(crate) fn closed(&mut self, _: &mut Tx) {
        self.leave_fields();
        self.desk.here = false;
        self.moves.unsee();
        window::leave();
    }

    /// Says what came to an end, where a person who looks elsewhere notices it.
    pub(crate) fn announce(&mut self, ends: &Ends) {
        self.tell_origins(self.files_of(&ends.finished));
        let Some(settings) = self.core.settings.as_ref().filter(|_| self.desk.there) else {
            return;
        };
        let (system, sounds) = (&settings.system, settings.look.sounds);
        if sounds && !ends.finished.is_empty() {
            play(sounds::bell);
        } else if sounds && !ends.failed.is_empty() {
            play(sounds::knock);
        }
        if self.desk.here {
            return;
        }
        let all = [
            (system.notify_finished, "Finished", &ends.finished),
            (system.notify_failed, "Failed", &ends.failed),
        ];
        for (wanted, title, ids) in all {
            if let Some((body, id)) = self.message(ids).filter(|_| wanted) {
                // The desktop may take its time to answer.
                std::thread::spawn(move || notify::post(title, &body, &id));
            }
        }
    }

    /// These files, and where they are from.
    fn files_of(&self, ids: &[Id]) -> Vec<(PathBuf, String)> {
        let found = ids.iter().filter_map(|id| self.core.downloads.get(id));
        let file = |one: &Arc<Download>| Path::new(&one.folder).join(&one.name);
        found.map(|one| (file(one), one.url.clone())).collect()
    }

    /// Ends the core. The files are those that it finished since the window last heard of it.
    pub(crate) fn last_files(&mut self) -> Vec<(PathBuf, String)> {
        let mut files = Vec::new();
        for incoming in self.bridge.take().map_or_default(Bridge::end) {
            match incoming {
                Incoming::Event(Event::Downloads { changed, gone }) => {
                    let ends = ends(&self.core.downloads, &changed);
                    self.leaves(&gone);
                    self.core.apply(Event::Downloads { changed, gone });
                    files.extend(self.files_of(&ends.finished));
                }
                Incoming::Event(Event::Omen(Omen::Finished { id, name })) => {
                    files.extend(self.finished_after_all(id, &name));
                }
                _ => {}
            }
        }
        files
    }

    /// Lets the system know that these files are from the network.
    pub(crate) fn tell_origins(&mut self, files: Vec<(PathBuf, String)>) {
        if files.is_empty() || !self.desk.there {
            return;
        }
        self.desk.marking.retain(|own| !own.is_finished());
        // A virus scanner may take its time.
        self.desk.marking.push(std::thread::spawn(move || {
            for (file, url) in files {
                system::came_from(&file, &url);
            }
        }));
    }

    /// Keeps in mind those that are taken from the list while they run.
    pub(crate) fn leaves(&mut self, gone: &[Id]) {
        let runs = |own: &&Arc<Download>| {
            matches!(
                own.status,
                Status::Preparing | Status::Running | Status::Finishing
            )
        };
        let found = gone.iter().filter_map(|id| self.core.downloads.get(id));
        let left = found.filter(runs).map(|own| (own.id, Arc::clone(own)));
        self.desk.left.extend(left);
    }

    /// The file of one that is not in the list any more, and where it is from. The others are
    /// announced when their state changes.
    pub(crate) fn finished_after_all(&mut self, id: Id, name: &str) -> Option<(PathBuf, String)> {
        let own = self.desk.left.remove(&id)?;
        let is_back = self.core.downloads.contains_key(&id);
        (!is_back).then(|| (Path::new(&own.folder).join(name), own.url.clone()))
    }

    /// The words of a message, and the name under which a click on it comes back.
    fn message(&self, ids: &[Id]) -> Option<(String, String)> {
        let first = self.core.downloads.get(ids.first()?)?;
        let body = match ids.len() - 1 {
            0 => first.name.clone(),
            more => format!("{} and {} more", first.name, figures::grouped(more)),
        };
        Some((body, first.id.to_string()))
    }

    /// Somebody clicked on a message.
    pub(crate) fn message_clicked(id: &str) {
        window::show();
        if let Ok(id) = id.parse() {
            window::update(move |state, tx| state.show(id, tx));
        }
    }

    /// Something was copied somewhere.
    pub(crate) fn clipboard_changed(&mut self, tx: &mut Tx) {
        let settings = self.core.settings.as_ref();
        let wanted = settings.is_some_and(|settings| settings.system.watch_clipboard);
        // What is copied in this window comes from the list. A dialog is not to be disturbed.
        if wanted && !self.desk.here && self.form.is_none() {
            tx.read_clipboard(|state: &mut Self, content: &ClipboardContent, _| {
                let links = files_in(content.text(), &state.core.categories);
                if !links.is_empty() {
                    window::show();
                    state.offer(Via::Clipboard, links.join("\n"));
                }
            });
        }
    }

    /// Whether everything can go on without the window, and be found again.
    pub(crate) fn is_in_tray(&self) -> bool {
        self.desk.tray.as_ref().is_some_and(Sign::is_seen)
    }

    /// The button that closes the window, or its key. With a sign in the tray everything goes on.
    pub(crate) fn may_close(&mut self, tx: &mut Tx) -> CloseResponse {
        // From either of them it can be opened again.
        if self.familiar.is_there() || self.is_in_tray() {
            return CloseResponse::Close;
        }
        tx.request_quit();
        CloseResponse::Defer
    }
}

/// The first time a sound has to be made, and some systems wait for the one before.
fn play(sound: fn() -> &'static [u8]) {
    std::thread::spawn(move || sound::play(sound()));
}

/// The desktop may take its time, and may refuse.
fn start_with_system(on: bool) {
    std::thread::spawn(move || {
        let refused = match system::start_with_system(on) {
            Ok(now) if now == on => return,
            Ok(_) => "Allow it in the settings of your system.".to_owned(),
            Err(problem) => problem,
        };
        window::update(move |state, _| {
            state.tell(
                Tone::Bad,
                "The start with the system could not be changed.",
                &refused,
            );
        });
    });
}

/// The links in a copied text, when it is nothing but links to files. An address that somebody
/// copies to send it to a friend is none of our business.
fn files_in<'a>(text: &'a str, categories: &[Category]) -> Vec<&'a str> {
    let is_file = |link: &str| {
        let endings = categories.iter().flat_map(|own| &own.extensions);
        is_file_with(link, endings)
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.iter().all(|word| is_link(word) && is_file(word)) {
        words
    } else {
        Vec::new()
    }
}

/// Whether an address ends like a file of these kinds.
pub(crate) fn is_file_with<'a>(link: &str, endings: impl IntoIterator<Item = &'a String>) -> bool {
    let path = link.split(['?', '#']).next().unwrap_or_default();
    let name = path
        .splitn(4, '/')
        .nth(3)
        .and_then(|path| path.rsplit('/').next());
    let name = name.unwrap_or_default().to_ascii_lowercase();
    // One may have more than one part, such as `tar.gz`.
    let mut endings = endings.into_iter().map(|own| own.to_ascii_lowercase());
    endings.any(|own| {
        name.strip_suffix(&own)
            .is_some_and(|name| name.ends_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use bloodlust_link::protocol::Pulse;
    use rune::Env;

    use super::*;

    /// Some systems end a program that touches the desktop without the loop of a window.
    #[test]
    fn a_window_that_only_a_test_sees_leaves_the_desktop_alone() {
        let mut state = State::new();
        state.apply(Event::Pulse(Pulse {
            running: 1,
            ..Pulse::default()
        }));
        let mut settings = crate::scenes::settings();
        settings.system.tray = true;
        settings.system.keep_awake = true;
        state.apply(Event::Settings(settings));
        assert!(state.desk.tray.is_none() && state.desk.awake.is_none());
    }

    /// In the tray, messages are all that a person hears of it.
    #[test]
    fn nobody_is_in_a_window_that_is_closed() {
        let mut window =
            crate::app(State::poll_at).headless_runtime((800.0, 600.0), Env::new(true, 1.0));
        window.update(|state, tx| {
            state.is_here(true, tx);
            state.closed(tx);
            assert!(!state.desk.here);
        });
    }

    fn of(id: Id, status: Status) -> Download {
        Download {
            id,
            status,
            ..Download::default()
        }
    }

    #[test]
    fn only_what_ends_now_is_announced() {
        let before = [
            of(1, Status::Running),
            of(2, Status::Finished),
            of(3, Status::Running),
            of(4, Status::Failed),
            of(5, Status::Running),
        ];
        let before = before.map(|own| (own.id, Arc::new(own))).into();
        let changed = [
            of(1, Status::Finished),
            of(2, Status::Finished),
            of(3, Status::Failed),
            of(4, Status::Failed),
            of(5, Status::Paused),
            // The core tells about an old one.
            of(6, Status::Finished),
        ];
        let wanted = Ends {
            finished: vec![1],
            failed: vec![3],
        };
        assert_eq!(ends(&before, &changed), wanted);
    }

    #[test]
    fn a_file_that_finishes_after_its_removal_is_not_forgotten() {
        let mut state = State::new();
        let own = |id, status| Download {
            folder: "saved".to_owned(),
            url: format!("https://example.org/{id}"),
            ..of(id, status)
        };
        let changed = vec![own(1, Status::Finishing), own(2, Status::Paused)];
        let gone = Vec::new();
        state.apply(Event::Downloads { changed, gone });
        let (changed, gone) = (Vec::new(), vec![1, 2]);
        state.apply(Event::Downloads { changed, gone });
        let wanted = (
            Path::new("saved").join("a.zip"),
            "https://example.org/1".to_owned(),
        );
        assert_eq!(state.finished_after_all(1, "a.zip"), Some(wanted));
        assert_eq!(state.finished_after_all(1, "a.zip"), None);
        assert_eq!(state.finished_after_all(2, "b.zip"), None);
    }

    fn list(changed: Vec<Download>, gone: Vec<Id>) -> Event {
        Event::Downloads { changed, gone }
    }

    /// Whoever cancels a hundred thousand downloads has no use for them any more.
    #[test]
    fn what_was_cancelled_is_forgotten_when_nothing_runs() {
        let mut state = State::new();
        state.apply(list(vec![of(1, Status::Running)], Vec::new()));
        state.apply(list(Vec::new(), vec![1]));
        assert_eq!(state.desk.left.len(), 1);
        state.apply(Event::Pulse(Pulse::default()));
        assert!(state.desk.left.is_empty());
    }

    /// The window does not listen any more then, and the next start takes them for old ones.
    #[test]
    fn a_file_that_finishes_while_the_program_ends_is_not_forgotten() {
        let mut state = State::new();
        let own = |id, status| Download {
            name: format!("{id}.zip"),
            ..of(id, status)
        };
        let all = vec![own(1, Status::Finishing), own(2, Status::Finishing)];
        state.apply(list(all, Vec::new()));
        let bridge = Bridge::off();
        let finished = |id: Id| {
            let name = format!("{id}.zip");
            Event::Omen(Omen::Finished { id, name })
        };
        for event in [
            list(Vec::new(), vec![2]),
            finished(2),
            finished(1),
            list(vec![own(1, Status::Finished)], Vec::new()),
        ] {
            bridge.say(Incoming::Event(event));
        }
        state.bridge = Some(bridge);
        let files = state.last_files().into_iter().map(|(file, _)| file);
        let files: Vec<_> = files.collect();
        assert_eq!(files, [Path::new("2.zip"), Path::new("1.zip")]);
        assert!(state.bridge.is_none());
    }

    #[test]
    fn only_links_to_files_are_worth_a_question() {
        let categories = [Category {
            extensions: vec!["iso".to_owned(), "zip".to_owned()],
            ..Category::default()
        }];
        let of = |text| files_in(text, &categories).len();
        assert_eq!(of("https://example.org/a.iso"), 1);
        assert_eq!(
            of("https://example.org/a.ISO?key=1#top\n http://example.org/b/c.zip "),
            2
        );
        for text in [
            "",
            "https://example.org",
            "https://example.iso",
            "https://example.org/news.html",
            "https://example.org/a.iso/",
            "look at https://example.org/a.iso",
            "a.iso",
        ] {
            assert_eq!(of(text), 0, "{text}");
        }
        let packed = ["tar.gz".to_owned()];
        assert!(is_file_with("https://example.org/a.Tar.gz?b", &packed));
        assert!(!is_file_with("https://example.org/a.gz", &packed));
    }
}

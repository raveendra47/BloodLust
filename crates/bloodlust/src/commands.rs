//! What the keys, the menus and the buttons of the window do.

use std::path::PathBuf;
use std::sync::Arc;

use bloodlust_art::Sign;
use bloodlust_link::protocol::{Download, Id, Msg, Status, Tone, Via};
use rune::{CloseResponse, KeyEvent, Tx};

use crate::app::{Page, State};
use crate::dialogs::Ask;
use crate::dialogs::edit::Edit;
use crate::keys::{self, Command};
use crate::list::Filter;
use crate::pages::detail;
use crate::pages::hunt::SEARCH;
use crate::window;

/// The sizes of everything that the keys go through, in percent.
pub(crate) const SCALES: [u32; 8] = [75, 90, 100, 110, 125, 150, 175, 200];
const USUAL: u32 = 100;

/// The limit of the speed that the fields for one give as an example.
const FIRST_LIMIT: &str = "2 MB/s";

/// The next larger or smaller one, or the same where there is none.
pub(crate) fn scale_after(now: u32, larger: bool) -> u32 {
    let next = if larger {
        SCALES.into_iter().find(|scale| *scale > now)
    } else {
        SCALES.into_iter().rfind(|scale| *scale < now)
    };
    next.unwrap_or(now)
}

/// Hears every key before whatever has the focus.
pub(crate) fn first(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let command = keys::first(event, tx.text_focused());
    command.is_some_and(|command| state.take_key(command, tx))
}

/// Hears the keys that nothing else wanted. A field leaves some, but they were not meant for a list.
pub(crate) fn last(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let command = keys::last(event).filter(|_| !tx.text_focused());
    command.is_some_and(|command| state.take_key(command, tx))
}

/// Hears the keys of a row before they press it: they mean what is chosen. A button in the row
/// keeps its own.
pub(crate) fn of_row(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    tx.key_on_focused() && last(state, event, tx)
}

impl State {
    /// Whether something stands over the page, with the dark under it or in its place.
    pub(crate) fn is_covered(&self) -> bool {
        self.dead.is_some()
            || self.new
            || self.core.countdown.is_some()
            || self.form.is_some() && !self.is_asked_in_tag()
            || self.ask.is_some()
    }

    /// Whether the page has a list, and shows it.
    fn is_list_seen(&self) -> bool {
        match self.page {
            Page::Hunt | Page::Crypt => true,
            Page::Covens => self.covens.shows_list(&self.look()),
            Page::Sanctum => false,
        }
    }

    /// Whatever stands over the page has the keys for itself, but the program can always be ended.
    fn take_key(&mut self, command: Command, tx: &mut Tx) -> bool {
        let over = self.is_covered() || self.menu.is_some();
        let unseen = !self.is_list_seen() && command.is_of_list();
        if over && command != Command::Quit || unseen {
            return false;
        }
        self.run(command, tx);
        true
    }

    /// Those that a command is about, in the order of the list.
    pub(crate) fn chosen(&self) -> Vec<Id> {
        self.selection.in_order(self.list.shown())
    }

    fn all_of(&self, ids: &[Id]) -> Vec<&Arc<Download>> {
        ids.iter()
            .filter_map(|id| self.core.downloads.get(id))
            .collect()
    }

    /// Of these the one that an act for a single one is about.
    fn one_of(&self, ids: &[Id]) -> Option<Arc<Download>> {
        let own = |id: &Id| ids.contains(id);
        let one = self.selection.one(self.list.shown()).filter(own);
        let one = one.or_else(|| ids.first().copied())?;
        self.core.downloads.get(&one).cloned()
    }

    /// Does it with the chosen downloads.
    pub(crate) fn run(&mut self, command: Command, tx: &mut Tx) {
        self.run_for(self.chosen(), command, tx);
    }

    /// Does it with these, whatever is chosen.
    pub(crate) fn run_for(&mut self, ids: Vec<Id>, command: Command, tx: &mut Tx) {
        match command {
            Command::Add => self.offer(Via::Window, ""),
            Command::Search => {
                if !matches!(self.page, Page::Hunt | Page::Crypt) {
                    self.go(Page::Hunt);
                }
                tx.focus_when_shown(SEARCH, true);
            }
            Command::Go(page) => self.go(page),
            Command::PauseAll => self.send(Msg::PauseAll),
            Command::ResumeAll => self.send(Msg::ResumeAll),
            Command::Limit => self.turn_limit(),
            Command::SelectAll => {
                self.selection.all(self.list.shown());
                self.watch();
            }
            Command::Toggle => {
                if let Some(turn) = self.turn_of(&ids) {
                    self.send(turn.message(ids));
                }
            }
            Command::Open => self.open(&ids, tx),
            Command::Reveal => self.reveal(&ids, tx),
            Command::CopyLinks => {
                let links: Vec<&str> = self.all_of(&ids).iter().map(|own| &*own.url).collect();
                if !links.is_empty() {
                    tx.copy(links.join("\n"));
                }
            }
            Command::Edit => self.edit(&ids),
            Command::Remove if !ids.is_empty() => self.send(Msg::Remove { ids, files: false }),
            Command::RemoveFiles if !ids.is_empty() => self.ask = Some(Ask::RemoveFiles(ids)),
            Command::UndoRemove => self.send(Msg::UndoRemove),
            Command::Earlier => self.shift(&ids, false),
            Command::Later => self.shift(&ids, true),
            Command::Step(by, extend) => self.step(self.step_of(by), extend, tx),
            Command::Beside(by, extend) if self.has_beside() => self.step(by, extend, tx),
            Command::Remove | Command::RemoveFiles | Command::Beside(..) => {}
            Command::Details => {
                let shown = detail::is_shown(self, &self.look());
                self.show_details(!shown);
            }
            Command::Larger => self.scale(|now| scale_after(now, true)),
            Command::Smaller => self.scale(|now| scale_after(now, false)),
            Command::UsualSize => self.scale(|_| USUAL),
            Command::Familiar => self.turn_familiar(tx),
            Command::Help => self.ask = Some(Ask::Help),
            Command::CloseWindow => {
                if self.may_close(tx) == CloseResponse::Close {
                    tx.close_window();
                }
            }
            Command::Quit => tx.request_quit(),
            Command::Close => {
                self.selection.clear();
                self.watch();
            }
        }
    }

    /// The limit of the speed on or off. What it is stays. Where nobody has set one yet it gets
    /// the first one, because a limit of nothing would hold nothing back.
    pub(crate) fn turn_limit(&mut self) {
        let first = self.units().read(FIRST_LIMIT).unwrap_or_default();
        self.change(|settings| {
            let own = &mut settings.downloads;
            own.limited = !own.limited;
            if own.limited && own.limit == 0 {
                own.limit = first;
            }
        });
    }

    fn step(&mut self, by: isize, extend: bool, tx: &mut Tx) {
        if let Some(id) = self.selection.step(by, extend, self.list.shown()) {
            tx.scroll_into_view(format!("row/{id}"));
            self.watch();
        }
    }

    /// Whether these are to pause or to go on.
    pub(crate) fn turn_of(&self, ids: &[Id]) -> Option<Turn> {
        Turn::of(self.all_of(ids).into_iter().map(|own| own.status))
    }

    /// The file when it is there, and what is known about it when it is not.
    fn open(&mut self, ids: &[Id], tx: &mut Tx) {
        let Some(download) = self.one_of(ids) else {
            return;
        };
        if download.status == Status::Finished && !download.missing {
            if tx.open_path(path_of(&download)).is_err() {
                self.tell(Tone::Bad, "No program here opens this file.", "");
                // It may have been asked from outside of it, and only it says so.
                window::show();
            }
        } else {
            self.show_details(true);
        }
    }

    fn reveal(&mut self, ids: &[Id], tx: &mut Tx) {
        let Some(download) = self.one_of(ids) else {
            return;
        };
        let there = download.status == Status::Finished && !download.missing;
        let shown = if there {
            tx.reveal_path(path_of(&download))
        } else {
            tx.open_path(&download.folder)
        };
        if shown.is_err() {
            self.tell(
                Tone::Bad,
                "The folder could not be opened.",
                &download.folder,
            );
            window::show();
        }
    }

    /// Opens the dialog in which everything about one can be changed.
    pub(crate) fn edit(&mut self, ids: &[Id]) {
        if let Some(download) = self.one_of(ids) {
            let edit = Edit::new(&download, self.units());
            self.ask = Some(Ask::Edit(Box::new(edit)));
        }
    }

    /// Moves them one place in the order of starting, among those that the page shows.
    fn shift(&self, ids: &[Id], later: bool) {
        let order = self.core.order.iter().copied();
        let seen: Vec<Id> = order.filter(|id| self.list.shows(*id)).collect();
        if let Some(other) = passed(&seen, ids, later) {
            self.put_beside(ids, other, later);
        }
    }

    fn scale(&mut self, next: impl FnOnce(u32) -> u32) {
        self.change(|settings| settings.look.scale = next(settings.look.scale));
    }

    /// Opens a page in the browser.
    pub(crate) fn browse(&mut self, page: &str, tx: &mut Tx) {
        if tx.open_url(page).is_err() {
            self.tell(Tone::Bad, "No browser could be opened.", page);
        }
    }
}

/// What one press does to all that are chosen: its words, its sign and its act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    Pause,
    Resume,
}

impl Turn {
    /// They pause when one of them runs or waits to run. What is finished has nothing to do.
    fn of(all: impl Iterator<Item = Status>) -> Option<Self> {
        let turn = |status| match Filter::of(status) {
            Filter::Running | Filter::Waiting => Some(Self::Pause),
            Filter::Finished => None,
            _ => Some(Self::Resume),
        };
        all.filter_map(turn)
            .min_by_key(|turn| *turn == Self::Resume)
    }

    pub(crate) fn words(self) -> (&'static str, Sign) {
        match self {
            Self::Pause => ("Pause", Sign::Pause),
            Self::Resume => ("Resume", Sign::Play),
        }
    }

    pub(crate) fn message(self, ids: Vec<Id>) -> Msg {
        match self {
            Self::Pause => Msg::Pause { ids },
            Self::Resume => Msg::Resume { ids },
        }
    }
}

pub(crate) fn path_of(download: &Download) -> PathBuf {
    PathBuf::from(&download.folder).join(&download.name)
}

/// The one that `ids` pass when they move by one place. `None` when they are at the end already.
fn passed(order: &[Id], ids: &[Id], later: bool) -> Option<Id> {
    let own = |id: &Id| ids.contains(id);
    if later {
        let last = order.iter().rposition(own)?;
        order.iter().copied().nth(last + 1)
    } else {
        let first = order.iter().position(own)?;
        order.iter().take(first).next_back().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_passes_one_and_stops_at_the_ends() {
        let order = [1, 2, 3, 4, 5];
        for (ids, later, other) in [
            (&[3][..], false, Some(2)),
            (&[2], true, Some(3)),
            (&[1], false, None),
            (&[5], true, None),
            (&[], true, None),
            (&[3, 4], false, Some(2)),
            (&[2, 3], true, Some(4)),
            (&[2, 5], false, Some(1)),
            (&[1, 3], true, Some(4)),
            (&[1, 3], false, None),
            (&[3, 5], true, None),
        ] {
            assert_eq!(passed(&order, ids, later), other, "{ids:?} {later}");
        }
    }
}

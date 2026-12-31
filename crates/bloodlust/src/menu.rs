//! What can be done with the chosen downloads: the menu at the pointer, and the bar over the list
//! when there are several.

use bloodlust_art::widgets::{Button, Line, Menu, Place, beside, uncut};
use bloodlust_art::{Look, Sign, space, type_};
use bloodlust_link::protocol::{Id, Msg};
use rune::{Align, El, Tx};

use crate::app::{self, Page, State};
use crate::commands::Turn;
use crate::dropped::save_links;
use crate::figures;
use crate::keys::{Command, caps};

/// The longest words and their keys beside each other.
const WIDE: f32 = 300.0;

/// The downloads that a menu is about, from its opening to its end, and where it stands. What it
/// says of them stays too: no line may move away under a hand that is about to press it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct About {
    ids: Vec<Id>,
    at: [f32; 2],
    one: bool,
    turn: Option<Turn>,
}

impl About {
    pub(crate) fn new(state: &State, ids: Vec<Id>, at: [f32; 2]) -> Self {
        Self {
            one: ids.len() == 1,
            turn: state.turn_of(&ids),
            ids,
            at,
        }
    }
}

impl app::Menu {
    /// Without these downloads. `None` when it is about nothing any more.
    pub(crate) fn without(mut self, gone: &[Id]) -> Option<Self> {
        if let Self::Rows(about) | Self::RowsQueue(about) | Self::RowsCategory(about) = &mut self {
            about.ids.retain(|id| !gone.contains(id));
            if about.ids.is_empty() {
                return None;
            }
        }
        Some(self)
    }
}

/// What a line of the menu does.
#[derive(Clone, Debug)]
enum Act {
    Do(Command),
    /// What the line said, even when they have changed since.
    Turn(Turn),
    Restart,
    SaveLinks,
    /// The next menu, in the place of this one.
    Then(app::Menu),
    /// Shows the panel about it.
    Details,
    Rule,
}

pub(crate) fn rows(state: &State, look: &Look) -> Option<El> {
    match state.menu.as_ref()? {
        app::Menu::Rows(about) => Some(all(look, about)),
        app::Menu::RowsQueue(about) => {
            let own = state
                .core
                .queues
                .iter()
                .map(|own| (own.id, own.name.clone()));
            let message = |ids, queue| Msg::SetQueue { ids, queue };
            Some(one_of(look, about, "No queue", own.collect(), message))
        }
        app::Menu::RowsCategory(about) => {
            let own = state
                .core
                .categories
                .iter()
                .map(|own| (own.id, own.name.clone()));
            let message = |ids, category| Msg::SetCategory { ids, category };
            Some(one_of(look, about, "No category", own.collect(), message))
        }
        _ => None,
    }
}

fn all(look: &Look, about: &About) -> El {
    let About { one, turn, at, .. } = *about;
    let ids = about.ids.clone();
    let named = |words: &str, sign, command| Line::new(words).sign(sign).keys(caps(command));
    let line = |words: &str, sign, command| (named(words, sign, command), Act::Do(command));
    let mut lines = Vec::new();
    if one {
        lines.push(if turn.is_some() {
            (named("Details", Sign::Eye, Command::Open), Act::Details)
        } else {
            line("Open", Sign::Document, Command::Open)
        });
        lines.push(line("Show in folder", Sign::Folder, Command::Reveal));
        lines.push((Line::rule(), Act::Rule));
    }
    if let Some(turn) = turn {
        let (words, sign) = turn.words();
        lines.push((named(words, sign, Command::Toggle), Act::Turn(turn)));
        lines.push(line("Start earlier", Sign::Up, Command::Earlier));
        lines.push(line("Start later", Sign::Down, Command::Later));
    }
    lines.push((Line::new("Start over").sign(Sign::Retry), Act::Restart));
    lines.push((Line::rule(), Act::Rule));
    let queue = Act::Then(app::Menu::RowsQueue(about.clone()));
    lines.push((Line::new("Move to a queue").sign(Sign::Coven), queue));
    let category = Act::Then(app::Menu::RowsCategory(about.clone()));
    lines.push((Line::new("Put in a category").sign(Sign::Sort), category));
    if one {
        lines.push(line("Edit", Sign::Edit, Command::Edit));
    }
    lines.push(line(
        if one { "Copy link" } else { "Copy links" },
        Sign::Link,
        Command::CopyLinks,
    ));
    let save = if one {
        "Save link to a file"
    } else {
        "Save links to a file"
    };
    lines.push((Line::new(save).sign(Sign::Document), Act::SaveLinks));
    lines.push((Line::rule(), Act::Rule));
    lines.push(line("Remove from the list", Sign::Close, Command::Remove));
    let (files, act) = line("Remove with its file", Sign::Trash, Command::RemoveFiles);
    lines.push((files.danger(), act));

    let (lines, acts): (Vec<Line>, Vec<Act>) = lines.into_iter().unzip();
    Menu::new(look, "rows/menu", Place::Point(at))
        .least(WIDE)
        .lines(lines)
        .el(
            move |state: &mut State, at, tx: &mut Tx| {
                state.menu = None;
                match acts.get(at) {
                    Some(Act::Do(command)) => state.run_for(ids.clone(), *command, tx),
                    Some(Act::Turn(turn)) => state.send(turn.message(ids.clone())),
                    Some(Act::Restart) => state.send(Msg::Restart { ids: ids.clone() }),
                    Some(Act::SaveLinks) => save_links(state, &ids, tx),
                    Some(Act::Then(menu)) => state.menu = Some(menu.clone()),
                    Some(Act::Details) => {
                        if let [id] = *ids {
                            state.selection.only(id);
                            state.watch();
                            state.show_details(true);
                        }
                    }
                    Some(Act::Rule) | None => {}
                }
            },
            |state: &mut State, _: &mut Tx| state.menu = None,
        )
}

/// One of the queues or categories for all that the menu is about, or none.
fn one_of(
    look: &Look,
    about: &About,
    none: &str,
    all: Vec<(Id, String)>,
    message: fn(Vec<Id>, Option<Id>) -> Msg,
) -> El {
    let (own, names): (Vec<Id>, Vec<String>) = all.into_iter().unzip();
    let lines = [Line::new(none)]
        .into_iter()
        .chain(names.into_iter().map(Line::new));
    let ids = about.ids.clone();
    Menu::new(look, "rows/one-of", Place::Point(about.at))
        .lines(lines)
        .el(
            move |state: &mut State, at, _: &mut Tx| {
                state.menu = None;
                let own = at.checked_sub(1).and_then(|at| own.get(at)).copied();
                state.send(message(ids.clone(), own));
            },
            |state: &mut State, _: &mut Tx| state.menu = None,
        )
}

/// What can be done with several at once. It stands where the filters are otherwise, so nothing
/// moves when it comes.
pub(crate) fn bar(state: &State, look: &Look) -> Option<El> {
    let many = state.selection.len();
    if many < 2 {
        return None;
    }
    let button = |key: &str, sign, label: &str, command: Command| {
        Button::sign(look, format!("bar/{key}"), sign, label)
            .keys(caps(command))
            .on_press(move |state: &mut State, tx: &mut Tx| state.run(command, tx))
    };
    let send = |key: &str, sign, label: &str, message: fn(Vec<Id>) -> Msg| {
        Button::sign(look, format!("bar/{key}"), sign, label)
            .on_press(move |state: &mut State| state.send(message(state.chosen())))
    };
    let told = format!("{} chosen", figures::grouped(many));
    // What is finished has nothing to pause.
    let runs = (state.page != Page::Crypt).then(|| {
        let pause = send("pause", Sign::Pause, "Pause", |ids| Msg::Pause { ids });
        let resume = send("resume", Sign::Play, "Resume", |ids| Msg::Resume { ids });
        [pause, resume]
    });
    let bar = beside(space::TIGHT)
        .key("bar")
        .role("toolbar")
        .label("The chosen downloads")
        .w_full()
        .h(space::LINE)
        .child(button("none", Sign::Close, "Choose none", Command::Close))
        .child(uncut(told, type_::LABEL, look.theme.title).grow(1.0))
        .children(runs.into_iter().flatten())
        .child(button("copy", Sign::Link, "Copy links", Command::CopyLinks))
        .child(button(
            "remove",
            Sign::Close,
            "Remove from the list",
            Command::Remove,
        ))
        .child(button(
            "files",
            Sign::Trash,
            "Remove with their files",
            Command::RemoveFiles,
        ));
    Some(bar)
}

/// What a press on the slot with this key does.
pub(crate) fn opens(menu: app::Menu, key: &str) -> impl Fn(&mut State, &mut Tx) + 'static {
    let key = key.to_owned();
    move |_, tx| State::toggle_under(menu.clone(), key.clone(), tx)
}

/// The menu under a slot with this key.
pub(crate) fn under(
    state: &State,
    look: &Look,
    key: &str,
    lines: impl IntoIterator<Item = Line>,
    choose: impl Fn(&mut State, usize) + 'static,
) -> El {
    let place = Place::Key(key.to_owned(), Align::Start);
    Menu::new(look, format!("{key}/menu"), place)
        .least(state.slot)
        .lines(lines)
        .el(
            move |state: &mut State, at, _: &mut Tx| {
                state.menu = None;
                choose(state, at);
            },
            |state: &mut State, _: &mut Tx| state.menu = None,
        )
}

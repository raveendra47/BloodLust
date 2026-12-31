//! Everything about a download that can be changed after it was added.

use bloodlust_art::widgets::{Button, Dialog, Field, below, beside, stepper, words};
use bloodlust_art::{Look, Sign, space, type_};
use bloodlust_link::protocol::{Download, DownloadChange, Id, Msg};
use rune::{El, FileDialogOptions, FileDialogResult, TextEdit, Tx};

use super::{Ask, MOST_CONNECTIONS, close, named, pair};
use crate::app::State;
use crate::args::is_link;
use crate::figures::Units;
use crate::list::Filter;
use crate::offer::is_checksum;

/// What is written in the dialog.
#[derive(Clone, Debug)]
pub(crate) struct Edit {
    /// As it was when the dialog opened. What the core has changed since is not to be taken back.
    own: Download,
    name: TextEdit,
    folder: TextEdit,
    url: TextEdit,
    page: TextEdit,
    user: TextEdit,
    /// The core never says what it is, so an empty one means that it stays.
    password: TextEdit,
    limit: TextEdit,
    checksum: TextEdit,
    /// 0 for as many as the settings say.
    connections: u32,
    /// Whether the rarer things are shown.
    more: bool,
}

impl Edit {
    pub(crate) fn new(own: &Download, units: Units) -> Self {
        let limit = if own.limit == 0 {
            String::new()
        } else {
            units.speed(own.limit)
        };
        let checksum = own
            .checksum
            .as_ref()
            .map_or("", |checksum| &checksum.expected);
        Self {
            name: TextEdit::new(&own.name),
            folder: TextEdit::new(&own.folder),
            url: TextEdit::new(&own.url),
            page: TextEdit::new(&own.page),
            user: TextEdit::new(&own.user),
            password: TextEdit::default(),
            limit: TextEdit::new(&limit),
            checksum: TextEdit::new(checksum),
            connections: own.connections,
            more: false,
            own: own.clone(),
        }
    }

    pub(crate) fn id(&self) -> Id {
        self.own.id
    }

    /// What the person has changed.
    fn changes(&self, units: Units) -> Result<Vec<DownloadChange>, Wrong> {
        let new = |edit: &TextEdit, old: &str| {
            let text = edit.text.trim();
            (text != old.trim()).then(|| text.to_owned())
        };
        let own = &self.own;
        let before = Self::new(own, units);
        let mut changes = Vec::new();
        if let Some(name) = new(&self.name, &own.name) {
            if name.is_empty() {
                return Err(Wrong::Name);
            }
            changes.push(DownloadChange::Name(name));
        }
        if let Some(folder) = new(&self.folder, &own.folder) {
            if folder.is_empty() {
                return Err(Wrong::Folder);
            }
            changes.push(DownloadChange::Folder(folder));
        }
        if let Some(url) = new(&self.url, &own.url) {
            if !is_link(&url) {
                return Err(Wrong::Url);
            }
            changes.push(DownloadChange::Url(url));
        }
        if let Some(page) = new(&self.page, &own.page) {
            changes.push(DownloadChange::Page(page));
        }
        let password = self.password.text.clone();
        if new(&self.user, &own.user).is_some() || !password.is_empty() {
            let user = self.user.text.trim().to_owned();
            changes.push(DownloadChange::Login { user, password });
        }
        if self.connections != own.connections {
            changes.push(DownloadChange::Connections(self.connections));
        }
        if let Some(limit) = new(&self.limit, &before.limit.text) {
            let limit = units.limit(&limit).ok_or(Wrong::Limit)?;
            changes.push(DownloadChange::Limit(limit));
        }
        if let Some(checksum) = new(&self.checksum, &before.checksum.text) {
            if !is_checksum(&checksum) {
                return Err(Wrong::Checksum);
            }
            changes.push(DownloadChange::Checksum(checksum));
        }
        Ok(changes)
    }
}

/// The field that says something that cannot be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrong {
    Name,
    Folder,
    Url,
    Limit,
    Checksum,
}

impl Wrong {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Name => "A file needs a name.",
            Self::Folder => "Choose a folder for the file.",
            Self::Url => "A link starts with http://, https:// or ftp://.",
            Self::Limit => "Enter a limit like 2 MB/s, or leave it empty.",
            Self::Checksum => "Not an MD5, SHA-1, SHA-256 or SHA-512 checksum.",
        }
    }
}

/// One of the fields, while the dialog is open.
type Of = fn(&mut Edit) -> &mut TextEdit;

fn field(state: &mut State, of: Of) -> Option<&mut TextEdit> {
    match &mut state.ask {
        Some(Ask::Edit(edit)) => Some(of(edit)),
        _ => None,
    }
}

/// Sends what is new. The dialog stays when something in it cannot be.
fn save(state: &mut State) {
    let units = state.units();
    let Some(Ask::Edit(edit)) = &state.ask else {
        return;
    };
    let id = edit.own.id;
    if let Ok(changes) = edit.changes(units) {
        for change in changes {
            state.send(Msg::EditDownload { id, change });
        }
        close(state);
    }
}

pub(super) fn dialog(state: &State, look: &Look, edit: &Edit) -> El {
    let theme = &look.theme;
    let changes = edit.changes(state.units());
    let wrong = changes.as_ref().err().copied();
    let ready = changes.is_ok_and(|changes| !changes.is_empty());
    let input = |key: &str, label: &str, now: &TextEdit, bad: Option<Wrong>, of: Of| {
        Field::new(look, format!("edit/{key}"), now, label)
            .placeholder(match bad {
                Some(Wrong::Limit) => "None",
                Some(Wrong::Checksum) => "MD5, SHA-1, SHA-256 or SHA-512",
                _ => "",
            })
            .invalid(wrong.is_some() && wrong == bad)
            .el(|input| {
                let input = hang(input, of);
                // The field itself has to say it. What is around it cannot be written in.
                if bad == Some(Wrong::Name) {
                    input.autofocus()
                } else {
                    input
                }
            })
    };
    let password = Field::new(look, "edit/password", &edit.password, "Password")
        .placeholder(if edit.user.text.is_empty() {
            ""
        } else {
            "Unchanged"
        })
        .secret()
        .el(|input| hang(input, |edit| &mut edit.password));
    let name = input("name", "Name", &edit.name, Some(Wrong::Name), |edit| {
        &mut edit.name
    });
    let url = input("url", "Link", &edit.url, Some(Wrong::Url), |edit| {
        &mut edit.url
    });
    let page = input("page", "Page with the link", &edit.page, None, |edit| {
        &mut edit.page
    });
    let user = input("user", "User name", &edit.user, None, |edit| &mut edit.user);
    let limit = input(
        "limit",
        "Speed limit",
        &edit.limit,
        Some(Wrong::Limit),
        |edit| &mut edit.limit,
    );
    let checksum = input(
        "checksum",
        "Checksum",
        &edit.checksum,
        Some(Wrong::Checksum),
        |edit| &mut edit.checksum,
    );
    // The file cannot be moved while it is written to, and that may have begun since.
    let now = state.core.downloads.get(&edit.own.id);
    let busy = now.is_some_and(|own| Filter::of(own.status) == Filter::Running);
    let (hint, ink) = match wrong {
        Some(wrong) => (wrong.words(), theme.wound),
        None if busy => (
            "The folder can be changed while it is paused.",
            theme.ink_faint,
        ),
        None => ("", theme.ink_faint),
    };
    let toggle = Button::quiet(look, "edit/more", "More")
        .with(if edit.more { Sign::Up } else { Sign::Down })
        .on_press(|state: &mut State| {
            if let Some(Ask::Edit(edit)) = &mut state.ask {
                edit.more = !edit.more;
            }
        });
    let more = edit.more.then(|| {
        below(space::GAP)
            .key("edit/rest")
            .w_full()
            .child(named(look, "Page with the link", page))
            .child(pair([
                named(look, "Connections", connections(state, look, edit)),
                named(look, "Speed limit", limit),
            ]))
            .child(pair([
                named(look, "User name", user),
                named(look, "Password", password),
            ]))
            .child(named(look, "Checksum", checksum))
    });
    let body = below(space::GAP)
        .w_full()
        .child(named(look, "Name", name))
        .child(named(look, "Folder", folder(look, edit, wrong)))
        .child(named(look, "Link", url))
        .child(beside(0.0).child(toggle))
        .children(more)
        .child(
            words(hint, type_::SECOND, ink)
                .key("edit/hint")
                .min_h(type_::SECOND.line_height),
        );
    let cancel = Button::quiet(look, "edit/cancel", "Cancel").on_press(close);
    let done = Button::main(look, "edit/save", "Save")
        .disabled(!ready)
        .on_press(save);
    Dialog::new(look, "ask", "Edit")
        .wide()
        .body(body)
        .foot([cancel, done])
        .el(|state: &mut State, _: &mut Tx| close(state))
}

fn hang(input: El, of: Of) -> El {
    input
        .on_edit_opt(move |state: &mut State| field(state, of))
        .on_submit(|state: &mut State, _| save(state))
}

fn folder(look: &Look, edit: &Edit, wrong: Option<Wrong>) -> El {
    let browse = Button::sign(look, "edit/browse", Sign::Folder, "Choose a folder")
        .on_iron()
        .on_press(|_: &mut State, tx: &mut Tx| {
            let options = FileDialogOptions::new();
            tx.open_folder(options, |state: &mut State, answer: FileDialogResult, _| {
                let own = field(state, |edit| &mut edit.folder);
                if let (Ok(Some(folder)), Some(own)) = (answer, own) {
                    *own = TextEdit::new(folder.to_string_lossy());
                }
            });
        });
    Field::new(look, "edit/folder", &edit.folder, "Folder")
        .invalid(wrong == Some(Wrong::Folder))
        .trailing(browse)
        .el(|input| hang(input, |edit| &mut edit.folder))
}

fn connections(state: &State, look: &Look, edit: &Edit) -> El {
    let usual = state
        .core
        .settings
        .as_ref()
        .map_or(1, |settings| settings.downloads.connections);
    let now = if edit.connections == 0 {
        usual
    } else {
        edit.connections
    };
    stepper(
        look,
        "edit/connections",
        "Connections",
        now,
        &now.to_string(),
        [1, MOST_CONNECTIONS],
        |state: &mut State, connections, _: &mut Tx| {
            if let Some(Ask::Edit(edit)) = &mut state.ask {
                edit.connections = connections;
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use bloodlust_link::protocol::Checksum;

    use super::*;

    const UNITS: Units = Units {
        decimal: true,
        bits: false,
    };

    fn own() -> Download {
        Download {
            id: 7,
            name: "moonrise.iso".to_owned(),
            folder: "/home/mina/Downloads".to_owned(),
            url: "https://files.example.org/moonrise.iso".to_owned(),
            user: "mina".to_owned(),
            limit: 2_500_000,
            connections: 4,
            checksum: Some(Checksum {
                expected: "ab".repeat(32),
                ..Checksum::default()
            }),
            ..Download::default()
        }
    }

    #[test]
    fn what_was_not_touched_is_not_sent() {
        assert_eq!(Edit::new(&own(), UNITS).changes(UNITS), Ok(Vec::new()));
        let plain = Download::default();
        assert_eq!(Edit::new(&plain, UNITS).changes(UNITS), Ok(Vec::new()));
    }

    #[test]
    fn every_field_is_sent_when_it_is_new() {
        let mut edit = Edit::new(&own(), UNITS);
        edit.name = TextEdit::new(" moonset.iso ");
        edit.folder = TextEdit::new("/mnt/crypt");
        edit.url = TextEdit::new("https://mirror.example.org/moonset.iso");
        edit.page = TextEdit::new("https://example.org/moon");
        edit.password = TextEdit::new("garlic ");
        edit.limit = TextEdit::new("");
        edit.checksum = TextEdit::new(format!("md5:{}", "cd".repeat(16)));
        edit.connections = 1;
        let wanted = vec![
            DownloadChange::Name("moonset.iso".to_owned()),
            DownloadChange::Folder("/mnt/crypt".to_owned()),
            DownloadChange::Url("https://mirror.example.org/moonset.iso".to_owned()),
            DownloadChange::Page("https://example.org/moon".to_owned()),
            // A password can end with a space.
            DownloadChange::Login {
                user: "mina".to_owned(),
                password: "garlic ".to_owned(),
            },
            DownloadChange::Connections(1),
            DownloadChange::Limit(0),
            DownloadChange::Checksum(format!("md5:{}", "cd".repeat(16))),
        ];
        assert_eq!(edit.changes(UNITS), Ok(wanted));
    }

    #[test]
    fn what_cannot_be_is_said_and_not_sent() {
        let wrong = |change: fn(&mut Edit)| {
            let mut edit = Edit::new(&own(), UNITS);
            change(&mut edit);
            edit.changes(UNITS)
        };
        assert_eq!(
            wrong(|edit| edit.name = TextEdit::new("  ")),
            Err(Wrong::Name)
        );
        assert_eq!(
            wrong(|edit| edit.folder = TextEdit::new("")),
            Err(Wrong::Folder)
        );
        assert_eq!(
            wrong(|edit| edit.url = TextEdit::new("moon")),
            Err(Wrong::Url)
        );
        assert_eq!(
            wrong(|edit| edit.limit = TextEdit::new("fast")),
            Err(Wrong::Limit)
        );
        assert_eq!(
            wrong(|edit| edit.checksum = TextEdit::new("xyz")),
            Err(Wrong::Checksum)
        );
        assert_eq!(
            wrong(|edit| edit.checksum = TextEdit::new("abc")),
            Err(Wrong::Checksum)
        );
    }
}

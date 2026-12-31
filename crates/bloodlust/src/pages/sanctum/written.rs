//! The fields of the settings. What is written holds as soon as the field is left, and while it
//! cannot hold, the field says so.

use bloodlust_art::Look;
use bloodlust_art::widgets::Field;
use bloodlust_link::protocol::Settings;
use rune::{El, TextEdit, Tx};

use crate::app::State;
use crate::args::is_web;
use crate::figures::Units;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    Folder,
    Limit,
    Quota,
    UserAgent,
    ProxyAddress,
    ProxyUser,
    ProxyPassword,
    ProxyExcept,
    Port,
}

impl What {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Folder => "Download folder",
            Self::Limit => "Speed limit",
            Self::Quota => "Data limit",
            Self::UserAgent => "User agent",
            Self::ProxyAddress => "Address",
            Self::ProxyUser => "User name",
            Self::ProxyPassword => "Password",
            Self::ProxyExcept => "Except for these hosts",
            Self::Port => "Port",
        }
    }

    fn placeholder(self, settings: &Settings) -> &'static str {
        match self {
            Self::Folder => "Your system's download folder",
            Self::Limit => "No limit, or e.g. 2 MB/s",
            Self::Quota => "No limit, or e.g. 20 GB",
            Self::UserAgent => "Default",
            Self::ProxyAddress => "http://, https:// or socks5://, then host and port",
            Self::ProxyPassword if settings.network.proxy.has_password => "Unchanged",
            Self::ProxyUser | Self::ProxyPassword => "None",
            Self::ProxyExcept => "localhost, *.example.org",
            Self::Port => "17866",
        }
    }

    /// How the settings have it now.
    fn shown(self, settings: &Settings, units: Units) -> String {
        let proxy = &settings.network.proxy;
        match self {
            Self::Folder => settings.downloads.folder.clone(),
            Self::Limit if settings.downloads.limit == 0 => String::new(),
            Self::Limit => units.speed(settings.downloads.limit),
            Self::Quota if settings.downloads.quota == 0 => String::new(),
            Self::Quota => units.size(settings.downloads.quota),
            Self::UserAgent => settings.network.user_agent.clone(),
            Self::ProxyAddress => proxy.address.clone(),
            Self::ProxyUser => proxy.user.clone(),
            Self::ProxyPassword => String::new(),
            Self::ProxyExcept => proxy.except.join(", "),
            Self::Port => settings.browser.port.to_string(),
        }
    }

    /// The field while nobody writes in it. Rune reaches for the text of a password that does not
    /// know yet that it is one, and that would end the writing in any other field.
    fn still(self, settings: &Settings, units: Units) -> TextEdit {
        let mut still = TextEdit::new(self.shown(settings, units));
        still.set_secure(self == Self::ProxyPassword);
        still
    }

    /// Puts `text` into the settings. `None` when it cannot hold.
    fn write(self, text: &str, settings: &mut Settings, units: Units) -> Option<()> {
        let whole = text;
        let text = text.trim();
        let proxy = &mut settings.network.proxy;
        match self {
            Self::Folder => text.clone_into(&mut settings.downloads.folder),
            Self::Limit => {
                let limit = if text.is_empty() {
                    0
                } else {
                    units.read(text)?
                };
                settings.downloads.limit = limit;
                settings.downloads.limited = limit > 0;
            }
            // It is a size, so a bare number is never in bits.
            Self::Quota => {
                settings.downloads.quota = Units {
                    bits: false,
                    ..units
                }
                .limit(text)?;
            }
            Self::UserAgent => text.clone_into(&mut settings.network.user_agent),
            Self::ProxyAddress => {
                if !text.is_empty() && !is_proxy(text) {
                    return None;
                }
                text.clone_into(&mut proxy.address);
            }
            Self::ProxyUser => {
                text.clone_into(&mut proxy.user);
                proxy.has_password &= !text.is_empty();
            }
            // The one that is there is never shown, so an empty field leaves it.
            Self::ProxyPassword if whole.is_empty() => {}
            Self::ProxyPassword => {
                whole.clone_into(&mut proxy.password);
                proxy.has_password = true;
            }
            Self::ProxyExcept => proxy.except = listed(text),
            Self::Port => {
                settings.browser.port = text.parse().ok().filter(|port| *port >= LOWEST_PORT)?;
            }
        }
        Some(())
    }
}

/// Those below belong to the system.
const LOWEST_PORT: u16 = 1024;
const SOCKS: &str = "socks5://";

fn is_proxy(address: &str) -> bool {
    let start = address.get(..SOCKS.len()).unwrap_or_default();
    is_web(address) || start.eq_ignore_ascii_case(SOCKS)
}

/// The words of a list, however a person writes it.
pub(crate) fn listed(text: &str) -> Vec<String> {
    let between = |sign: char| sign == ',' || sign == ';' || sign.is_whitespace();
    let words = text.split(between).filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

/// The field for one of them.
pub(super) fn field(state: &State, look: &Look, what: What) -> El {
    let Some(settings) = &state.core.settings else {
        return rune::el();
    };
    let units = state.units();
    let own = state.sanctum.written.as_ref();
    let own = own.filter(|(own, _)| *own == what);
    let still = what.still(settings, units);
    let edit = own.map_or(&still, |(_, edit)| edit);
    let wrong = own.is_some_and(|(_, edit)| {
        let mut tried = (**settings).clone();
        what.write(&edit.text, &mut tried, units).is_none()
    });
    let field = Field::new(look, format!("sanctum/{what:?}"), edit, what.label())
        .placeholder(what.placeholder(settings))
        .invalid(wrong);
    let field = if what == What::ProxyPassword {
        field.secret()
    } else {
        field
    };
    let field = field.el(|input| {
        input
            .on_edit_opt(move |state: &mut State| state.write_in(what))
            .on_submit(|state: &mut State, _: &mut Tx| state.entered())
            .on_focus_change(move |state: &mut State, on, _: &mut Tx| {
                // Whoever goes on to another field is in that one already.
                let own = state.sanctum.written.as_ref();
                if !on && own.is_some_and(|(own, _)| *own == what) {
                    let _ = state.written();
                }
            })
    });
    field.w_full()
}

impl State {
    fn write_in(&mut self, what: What) -> Option<&mut TextEdit> {
        let own = self.sanctum.written.as_ref();
        if own.is_none_or(|(own, _)| *own != what) {
            let _ = self.written();
            let shown = what.still(self.core.settings.as_ref()?, self.units());
            self.sanctum.written = Some((what, shown));
        }
        self.sanctum.written.as_mut().map(|(_, edit)| edit)
    }

    /// The window goes, and with it whoever is in a field that is sent when it is left.
    pub(crate) fn leave_fields(&mut self) {
        let _ = self.written();
        self.keep_texts();
    }

    /// Return is pressed. It counts like leaving the field, but whoever writes stays in it.
    fn entered(&mut self) {
        let own = self.written();
        if let (Some((what, mut edit)), Some(settings)) = (own, &self.core.settings) {
            edit.replace_text(what.shown(settings, self.units()));
            self.sanctum.written = Some((what, edit));
        }
    }

    /// The field is left. What cannot hold is forgotten, and what held before is there again.
    fn written(&mut self) -> Option<(What, TextEdit)> {
        let units = self.units();
        let (what, edit) = self.sanctum.written.take()?;
        let settings = self.core.settings.as_ref()?;
        let mut new = (**settings).clone();
        if edit.text != what.shown(settings, units)
            && what.write(&edit.text, &mut new, units).is_some()
        {
            self.change(|settings| *settings = new);
        }
        Some((what, edit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [What; 9] = [
        What::Folder,
        What::Limit,
        What::Quota,
        What::UserAgent,
        What::ProxyAddress,
        What::ProxyUser,
        What::ProxyPassword,
        What::ProxyExcept,
        What::Port,
    ];

    fn some() -> Settings {
        let mut settings = crate::scenes::settings();
        "/data/downloads".clone_into(&mut settings.downloads.folder);
        settings.downloads.limit = 2_500_000;
        settings.downloads.limited = true;
        settings.downloads.quota = 20_000_000_000;
        "Mozilla/5.0".clone_into(&mut settings.network.user_agent);
        "socks5://127.0.0.1:9050".clone_into(&mut settings.network.proxy.address);
        "mina".clone_into(&mut settings.network.proxy.user);
        settings.network.proxy.has_password = true;
        settings.network.proxy.except = vec!["localhost".to_owned(), "*.example.org".to_owned()];
        settings.browser.port = 17_866;
        settings
    }

    #[test]
    fn what_a_field_shows_means_what_holds() {
        let units = Units {
            decimal: true,
            bits: false,
        };
        for what in ALL {
            let mut settings = some();
            let shown = what.shown(&settings, units);
            let held = what.write(&shown, &mut settings, units);
            assert_eq!(held, Some(()), "{what:?}");
            assert_eq!(settings, some(), "{what:?}");
        }
    }

    #[test]
    fn what_cannot_hold_changes_nothing() {
        let units = Units::default();
        let wrong = [
            (What::Limit, "fast"),
            (What::Quota, "a lot"),
            (What::ProxyAddress, "ftp://example.org:21"),
            (What::Port, "80"),
            (What::Port, "70000"),
            (What::Port, ""),
        ];
        for (what, text) in wrong {
            let mut settings = some();
            assert_eq!(what.write(text, &mut settings, units), None, "{text}");
            assert_eq!(settings, some(), "{text}");
        }
    }

    #[test]
    fn without_a_user_there_is_no_password() {
        let mut settings = some();
        What::ProxyUser.write("", &mut settings, Units::default());
        assert!(!settings.network.proxy.has_password);
    }

    #[test]
    fn a_password_may_begin_and_end_with_a_space() {
        let mut settings = some();
        What::ProxyPassword.write(" bat ", &mut settings, Units::default());
        assert_eq!(settings.network.proxy.password, " bat ");
    }

    #[test]
    fn an_empty_limit_is_none() {
        let mut settings = some();
        What::Limit.write("  ", &mut settings, Units::default());
        let downloads = &settings.downloads;
        assert_eq!((downloads.limit, downloads.limited), (0, false));
    }

    #[test]
    fn a_data_limit_is_a_size_even_where_speeds_are_in_bits() {
        let units = Units {
            decimal: true,
            bits: true,
        };
        let mut settings = some();
        What::Quota.write("500", &mut settings, units);
        assert_eq!(settings.downloads.quota, 500_000_000);
        What::Quota.write("", &mut settings, units);
        assert_eq!(settings.downloads.quota, 0);
    }

    #[test]
    fn a_list_is_read_however_it_is_written() {
        let words = listed(" a.org,b.org;  c.org\nd.org,, ");
        assert_eq!(words, ["a.org", "b.org", "c.org", "d.org"]);
    }
}

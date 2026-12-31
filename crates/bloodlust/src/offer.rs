//! New links on their way into the list: what the person writes in the dialog about them. What is
//! known of the links themselves is in the core's draft.

use bloodlust_link::protocol::{Draft, DraftEdit, Id, Msg, Offer, Start, Via};
use rune::{TextEdit, Tx};

use crate::app::State;
use crate::dialogs::edit::Wrong;
use crate::echo::Echo;

/// The field for the name of a link.
pub(crate) const NAME: &str = "offer/name";

/// The dialog's own state. It is there as long as the core has a draft.
#[derive(Debug, Default)]
pub(crate) struct Form {
    pub(crate) links: Echo,
    pub(crate) folder: Echo,
    /// The one whose name is being written, and the name.
    pub(crate) naming: Option<u32>,
    pub(crate) name: Echo,
    /// Somebody is writing that name. The core may take only a part of it, and half a word can be
    /// one that no file may have, so what became of it is shown when the field is left.
    writing: bool,
    pub(crate) user: Echo,
    pub(crate) password: TextEdit,
    pub(crate) limit: TextEdit,
    pub(crate) checksum: TextEdit,
    /// Why there is nothing of a file that was opened here.
    pub(crate) unread: Option<String>,
    /// Whether the rarer things are shown.
    pub(crate) more: bool,
}

impl Form {
    fn take(&mut self, draft: &Draft) {
        self.unread = None;
        self.links.heard(&draft.text);
        self.folder
            .heard(draft.folder.as_deref().unwrap_or_default());
        self.user.heard(&draft.user);
        // One alone needs no press to be renamed.
        if let [only] = &*draft.items
            && self.naming != Some(only.key)
        {
            self.naming = Some(only.key);
            self.writing = false;
        }
        let named = draft
            .items
            .iter()
            .find(|item| Some(item.key) == self.naming);
        match named {
            Some(_) if self.writing => {}
            Some(item) => self.name.heard(&item.name),
            None => self.naming = None,
        }
    }
}

impl State {
    /// Opens the dialog, empty or with a text that may have links in it.
    pub(crate) fn offer(&mut self, via: Via, text: impl Into<String>) {
        self.tag.give_way();
        self.send(Msg::Offer(Offer {
            via,
            text: text.into(),
            ..Offer::default()
        }));
    }

    /// The core has another draft, or none any more.
    pub(crate) fn draft_changed(&mut self) {
        if let Some(draft) = &self.core.draft {
            self.form.get_or_insert_default().take(draft);
            self.peek = self.peek.take().filter(|peek| peek.is_of(draft));
        } else {
            self.form = None;
            self.peek = None;
            self.missed = None;
            self.menu = self.menu.take().filter(|menu| !menu.is_of_offer());
        }
        self.tell_awaited();
    }

    pub(crate) fn edit_draft(&self, edit: DraftEdit) {
        self.send(Msg::EditDraft(edit));
    }

    /// Writes another name for this one.
    pub(crate) fn name_link(&mut self, key: u32, tx: &mut Tx) {
        let items = self.core.draft.iter().flat_map(|draft| &draft.items);
        let Some(item) = items.into_iter().find(|item| item.key == key) else {
            return;
        };
        let name = Echo::new(&item.name);
        if let Some(form) = &mut self.form {
            form.naming = Some(key);
            form.name = name;
            form.writing = false;
        }
        tx.focus_when_shown(NAME, true);
    }

    pub(crate) fn links_typed(&mut self) {
        if let Some(form) = &mut self.form {
            let text = form.links.typed();
            self.edit_draft(DraftEdit::Text(text));
        }
    }

    pub(crate) fn name_typed(&mut self) {
        if let Some(form) = &mut self.form
            && let Some(key) = form.naming
        {
            let name = form.name.typed();
            form.writing = true;
            self.edit_draft(DraftEdit::Name { key, name });
        }
    }

    /// The field with the name is left, and shows what the core has made of it.
    pub(crate) fn name_left(&mut self) {
        if let (Some(form), Some(draft)) = (&mut self.form, &self.core.draft) {
            form.writing = false;
            form.take(draft);
        }
    }

    pub(crate) fn folder_typed(&mut self) {
        if let Some(form) = &mut self.form {
            let folder = form.folder.typed();
            self.edit_draft(DraftEdit::Folder((!folder.is_empty()).then_some(folder)));
        }
    }

    pub(crate) fn login_typed(&mut self) {
        if let Some(form) = &mut self.form {
            let user = form.user.typed();
            let password = form.password.text.clone();
            self.edit_draft(DraftEdit::Login { user, password });
        }
    }

    pub(crate) fn limit_typed(&self) {
        if let Some(form) = &self.form
            && let Some(limit) = self.units().limit(&form.limit.text)
        {
            self.edit_draft(DraftEdit::Limit(limit));
        }
    }

    pub(crate) fn checksum_typed(&self) {
        if let Some(form) = &self.form
            && is_checksum(&form.checksum.text)
        {
            let checksum = form.checksum.text.trim().to_owned();
            self.edit_draft(DraftEdit::Checksum(checksum));
        }
    }

    /// The field of the dialog that nobody can read. Before it is right nothing is accepted: what
    /// is written there would be left out without a word.
    pub(crate) fn wrong_in_form(&self) -> Option<Wrong> {
        let (draft, form) = (self.core.draft.as_ref()?, self.form.as_ref()?);
        if self.units().limit(&form.limit.text).is_none() {
            return Some(Wrong::Limit);
        }
        // Only a single link has the field.
        let alone = draft.items.len() == 1;
        (alone && !is_checksum(&form.checksum.text)).then_some(Wrong::Checksum)
    }

    /// Whether there is anything that could be taken into the list, and nothing wrong about it.
    pub(crate) fn can_accept(&self) -> bool {
        let draft = self.core.draft.as_ref();
        draft.is_some_and(|draft| draft.chosen > 0) && self.wrong_in_form().is_none()
    }

    pub(crate) fn accept(&self, start: Start) {
        if self.can_accept() {
            self.send(Msg::AcceptDraft { start });
        }
    }

    /// The queue that new ones go to.
    pub(crate) fn queue_name(&self, queue: Option<Id>) -> &str {
        let own = self.core.queues.iter().find(|own| Some(own.id) == queue);
        own.map_or("None", |own| &own.name)
    }
}

/// Whether the core can read this, as people find it beside a file: the digits alone, with the name
/// of the kind before them (`sha256:ab12..`), or with the name of the file behind them. Nothing at
/// all is right too, and means none.
pub(crate) fn is_checksum(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return true;
    }
    let digits = match text.split_once(':') {
        Some((kind, digits)) if kind.len() < 8 => digits.trim(),
        _ => text,
    };
    let digits = digits.split(' ').next().unwrap_or_default();
    matches!(digits.len(), 32 | 40 | 64 | 128)
        && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::is_checksum;

    #[test]
    fn a_checksum_is_read_as_people_find_it() {
        let hex = |many: usize| "aB".repeat(many / 2);
        for right in [
            String::new(),
            " ".to_owned(),
            hex(32),
            hex(40),
            format!(" {} ", hex(64)),
            hex(128),
            format!("SHA256: {}", hex(64)),
            format!("md5:{}", hex(32)),
            format!("{}  moonrise.iso", hex(64)),
            format!("{} *moon:rise.iso", hex(40)),
        ] {
            assert!(is_checksum(&right), "{right}");
        }
        for wrong in [
            "ab12".to_owned(),
            hex(62),
            hex(66),
            "g".repeat(64),
            format!("moonrise.iso  {}", hex(64)),
            format!("sha256sums:{}", hex(64)),
            "sha256:".to_owned(),
        ] {
            assert!(!is_checksum(&wrong), "{wrong}");
        }
    }
}

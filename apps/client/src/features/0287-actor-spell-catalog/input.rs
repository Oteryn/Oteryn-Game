use crate::play::{PlayLink, activity_scope::PanelRead, mailbox::lock};
use oteryn_input_actions::NormalizedInputEvent;
impl PlayLink {
    pub fn spell_catalog_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::spell_catalog::toggle_key(events) {
            self.spell_list_toggle();
            return true;
        }
        if !oteryn_client_ui::spell_catalog::open_key(events) {
            return false;
        }
        self.spell_catalog_open();
        true
    }
    pub fn spell_catalog_assign(&self, slot: usize) -> bool {
        assign(&mut crate::play::mailbox::lock(&self.mailbox), slot)
    }
    pub fn magical_archive_open(&self) {
        crate::play::mailbox::lock(&self.mailbox)
            .spell_catalog
            .archive_open = true;
    }
    /// ToggleSpellListWidget: closes the spell list (catalogue or spellbook) when shown, else opens it.
    pub fn spell_list_toggle(&self) {
        {
            let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
            if mailbox.spell_catalog.open || mailbox.spellbook_details.open {
                mailbox.spell_catalog.open = false;
                mailbox.spellbook_details.open = false;
                return;
            }
        }
        self.spell_catalog_open();
    }
    pub fn spell_catalog_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        forget_search(&mut mailbox);
        mailbox.spell_catalog.open = !mailbox.spellbook_details.selected;
        mailbox.spellbook_details.open |= mailbox.spellbook_details.selected;
        mailbox.request_panel_read(
            PanelRead::SpellCatalogue,
            &self.commands,
            |mailbox, commands| {
                crate::play::feature_0500_server_info::protocol::request_catalog(mailbox, commands);
                if super::view::open_book(mailbox, commands) {
                    mailbox.spell_catalog.open = false;
                }
            },
        );
    }
}

/// As in OTClient, a window opened anew starts with every vocation and without a search.
fn forget_search(mailbox: &mut crate::play::mailbox::Mailbox) {
    let panel = &mut mailbox.spell_catalog;
    let book = &mut mailbox.spellbook_details;
    if book.open || panel.open || panel.archive_open {
        return;
    }
    if !book.filter.search.is_empty() || book.filter.vocation > 0 {
        book.filter.search.clear();
        book.filter.vocation = 0;
        book.edit = crate::play::feature_0017_attack::view::next_edit();
    }
    if !panel.filter.is_empty() || panel.vocation.is_some() || panel.filter_error {
        panel.filter.clear();
        panel.vocation = None;
        panel.filter_error = false;
        panel.page = 0;
        panel.selection = 0;
    }
}

pub(super) fn assign(mailbox: &mut crate::play::mailbox::Mailbox, slot: usize) -> bool {
    let Some(spell) = mailbox
        .spell_catalog
        .selected_spell()
        .and_then(|entry| std::num::NonZeroU32::new(entry.cast_index))
    else {
        return false;
    };
    if !super::view::assign_cast_index(mailbox, slot, Some(spell.get())) {
        return false;
    }
    mailbox.spell_bar.feedback = format!("Selected spell assigned to slot {}", slot + 1);
    true
}

impl PlayLink {
    pub fn spell_catalog_search(
        &self,
        search: &str,
        level: &str,
        group: &str,
        learned: bool,
        vocation: &str,
    ) -> bool {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        filter(
            &mut mailbox,
            &[
                search.into(),
                level.into(),
                group.into(),
                u8::from(learned).to_string(),
                vocation.into(),
            ],
        )
    }
}
pub(super) fn filter(mailbox: &mut crate::play::mailbox::Mailbox, values: &[String]) -> bool {
    use oteryn_client_ui::spell_catalog::protocol;
    if values.len() != 5 || !matches!(values[3].as_str(), "0" | "1") {
        mailbox.spell_catalog.filter_error = true;
        return false;
    }
    if !protocol::set_filters(
        &mut mailbox.spell_catalog,
        &values[1],
        &values[2],
        values[3] == "1",
    ) || !protocol::set_vocation(&mut mailbox.spell_catalog, &values[4])
    {
        return false;
    }
    if mailbox.spell_catalog.filter != values[0] {
        protocol::navigate(&mut mailbox.spell_catalog, &values[0], 0);
    }
    true
}

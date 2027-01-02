use crate::play::{
    Outbox,
    mailbox::{lock, logout::ExchangeSlot},
    activity_scope::PanelRead,
};
use oteryn_client_runtime::raw_feature::GatedCommandResult;
use oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel;
#[path = "receipt.rs"]
pub mod receipt;

impl Outbox {
    pub(in crate::play) fn weapon_proficiency_state_initialize(&self, selected: bool) {
        lock(&self.0).weapon_proficiency.state_selected = selected;
    }
    pub(in crate::play) fn weapon_proficiency_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let owned = mailbox.owns_exchange_slot(ExchangeSlot::Proficiency);
        let keep_open = mailbox.panel_read_pending(PanelRead::Proficiency);
        let panel = &mut mailbox.weapon_proficiency;
        if owned {
            // The projection carried the request identity. Observations belong to the old scope.
            panel.advancements.clear();
            panel.next_poll = None;
            panel.catalogue = None;
            panel.catalogue_next = None;
            panel.progress_next = None;
            panel.page = None;
            panel.shaping = None;
            panel.state_refresh_needed = false;
        } else {
            let open = panel.open && keep_open;
            *panel = WeaponProficiencyPanel { open, ..Default::default() };
        }
        panel.selected = selected;
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn apply_weapon_proficiency_result(&mut self, result: &GatedCommandResult) {
        let panel = &mut self.weapon_proficiency;
        #[cfg(bevy_shell)]
        let before: std::collections::BTreeMap<_, _> = panel
            .catalogue
            .iter()
            .flat_map(|p| &p.entries)
            .map(|entry| {
                (
                    entry.definition,
                    oteryn_client_ui::weapon_proficiency::progress_level(entry),
                )
            })
            .collect();
        oteryn_client_ui::weapon_proficiency::apply_result(panel, result);
        #[cfg(bevy_shell)]
        {
            let notices: Vec<_> = panel
                .catalogue
                .iter()
                .flat_map(|p| &p.entries)
                .filter(|entry| {
                    before.get(&entry.definition).is_some_and(|old| {
                        oteryn_client_ui::weapon_proficiency::progress_level(entry) > *old
                    })
                })
                .map(|entry| format!("Weapon proficiency improved: {}", entry.name))
                .collect();
            self.achievement_banners.extend(notices);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Outbox {
    pub(in crate::play) fn weapon_proficiency_result(&self, result: &GatedCommandResult) {
        if !self.settle_fixture_feature(|command| matches!(command.capability, 195 | 448), result) {
            lock(&self.0).apply_weapon_proficiency_result(result);
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_proficiency_initialize(&self) {
        self.weapon_proficiency_initialize(true);
    }
    pub fn bevy_proficiency_result(&self, result: &GatedCommandResult) {
        self.weapon_proficiency_result(result);
    }
    pub fn bevy_proficiency_state_initialize(&self) {
        self.weapon_proficiency_state_initialize(true);
    }
}

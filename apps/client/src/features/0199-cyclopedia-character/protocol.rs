use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::{
    cyclopedia_character::{CharacterTab, decode_tab_request},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
impl Outbox {
    pub(in crate::play) fn blessings_details_initialize(&self, selected: bool) {
        lock(&self.0)
            .cyclopedia_character
            .blessings
            .details_selected = selected;
    }

    pub(in crate::play) fn blessing_holdings_initialize(&self, selected: bool) {
        lock(&self.0).cyclopedia_character.blessings.holdings_selected = selected;
    }

    pub(in crate::play) fn blessing_holdings_result(&self, result: &GatedCommandResult) {
        oteryn_client_ui::cyclopedia_character::apply_blessing_holdings(
            &mut lock(&self.0).cyclopedia_character.blessings,
            result,
        );
    }

    #[cfg(test)]
    pub(in crate::play) fn cyclopedia_character_initialize(&self, selected: bool) {
        self.cyclopedia_character_initialize_with_gallery(selected, false);
    }

    pub(in crate::play) fn cyclopedia_character_initialize_with_gallery(
        &self,
        selected: bool,
        owned_selected: bool,
    ) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.cyclopedia_character;
        panel.selected = selected;
        panel.blessings = Default::default();
        panel.gallery = Default::default();
        panel.gallery.owned_selected = owned_selected;
    }
    /// Capabilities 487 and 488 append fields to the tab replies of a session that selected them.
    pub(in crate::play) fn cyclopedia_character_extensions(&self, vocation: bool, deaths: bool) {
        lock(&self.0).cyclopedia_character.extensions =
            oteryn_client_ui::cyclopedia_character::TabExtensions {
                vocation,
                death_details: deaths,
            };
    }
    pub(in crate::play) fn kill_credits_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let credits = &mut mailbox.cyclopedia_character.kill_credits;
        *credits = Default::default();
        credits.selected = selected;
    }
    pub(in crate::play) fn movement_speed_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.cyclopedia_character.movement_speed_selected = selected;
        mailbox.cyclopedia_character.movement_speed = None;
    }
    pub(in crate::play) fn holdings_initialize(&self, selected: bool) {
        lock(&self.0).cyclopedia_character.holdings_selected = selected;
    }
    /// Capture the local request ID before the session awaits its wire-validated reply.
    pub(in crate::play) fn own_statistics_request_id(&self, command: &FeatureCommand) -> Option<u64> {
        if command.capability != 199
            || command.kind != 388
            || !decode_tab_request(&command.payload)
                .is_ok_and(|query| query.tab == CharacterTab::GeneralStats && query.target.is_none())
        {
            return None;
        }
        lock(&self.0).cyclopedia_character.own_statistics.pending_id()
    }

    pub(in crate::play) fn cyclopedia_character_result_for_request(
        &self,
        statistics_request_id: Option<u64>,
        result: &GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        if mailbox.cyclopedia_character.own_statistics.pending_id() != statistics_request_id {
            return;
        }
        if mailbox.store_inbox_discard_holdings_reply
            && mailbox.cyclopedia_character.items.pending_offset.is_some()
        {
            mailbox.store_inbox_discard_holdings_reply = false;
            mailbox.cyclopedia_character.items.cancel_request();
            mailbox.cyclopedia_character.pending = false;
        } else {
            oteryn_client_ui::cyclopedia_character::apply_result(
                &mut mailbox.cyclopedia_character,
                result,
            );
        }
        super::input::after_reply(&mut mailbox);
    }

    #[cfg(test)]
    pub(in crate::play) fn cyclopedia_character_result(&self, result: &GatedCommandResult) {
        let request_id = lock(&self.0).cyclopedia_character.own_statistics.pending_id();
        self.cyclopedia_character_result_for_request(request_id, result);
    }
}
impl Outbox {
    /// Capability 497: the own sanction record window; a new session starts without a record.
    pub(in crate::play) fn sanction_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.sanctions = Default::default();
        mailbox.sanctions.selected = selected;
    }
    pub(in crate::play) fn sanction_record_result(&self, result: &GatedCommandResult) {
        oteryn_client_ui::sanction_record::apply_result(&mut lock(&self.0).sanctions, result);
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_cyclopedia_initialize(&self, selected: bool, vocation: bool, deaths: bool) {
        self.cyclopedia_character_initialize(selected);
        self.cyclopedia_character_extensions(vocation, deaths);
    }
    pub(crate) fn bevy_holdings_initialize(&self) {
        self.holdings_initialize(true);
    }
    pub(crate) fn bevy_blessings_details_initialize(&self) {
        self.blessings_details_initialize(true);
    }
    pub(crate) fn bevy_blessing_holdings_initialize(&self) {
        self.blessing_holdings_initialize(true);
    }
    pub(crate) fn bevy_blessing_holdings_result(&self, result: &GatedCommandResult) {
        self.blessing_holdings_result(result);
    }
    pub(crate) fn bevy_cyclopedia_result(&self, result: &GatedCommandResult) {
        self.cyclopedia_character_result(result);
    }
    pub(crate) fn bevy_own_statistics_request_id(&self, command: &FeatureCommand) -> Option<u64> {
        self.own_statistics_request_id(command)
    }
    pub(crate) fn bevy_cyclopedia_result_for_request(
        &self,
        request_id: u64,
        result: &GatedCommandResult,
    ) {
        self.cyclopedia_character_result_for_request(Some(request_id), result);
    }
}

use super::input::{self, ReplyFor};
use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
impl Outbox {
    pub(in crate::play) fn blessings_details_initialize(&self, selected: bool) {
        lock(&self.0)
            .cyclopedia_character
            .blessings
            .details_selected = selected;
    }

    pub(in crate::play) fn blessing_holdings_initialize(&self, selected: bool) {
        lock(&self.0)
            .cyclopedia_character
            .blessings
            .holdings_selected = selected;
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
        // A bound scope carries its opening into destination initialization.
        let blessings_open =
            mailbox.scope_session.is_some() && mailbox.cyclopedia_character.blessings.open;
        let panel = &mut mailbox.cyclopedia_character;
        panel.selected = selected;
        panel.blessings = Default::default();
        panel.blessings.open = blessings_open;
        panel.gallery = Default::default();
        panel.gallery.owned_selected = owned_selected;
    }
    pub(in crate::play) fn cyclopedia_achievement_filter_initialize(&self, selected: bool) {
        use oteryn_client_runtime::cyclopedia_character::achievements::Completion;
        let mut mailbox = lock(&self.0);
        // The admitted Character UUID is captured by PlayLink::world_channels before the task starts.
        let own_character = oteryn_platform_client::native_login::parse_uuid_v7(
            &mailbox.connection.channel_character,
        );
        let panel = &mut mailbox.cyclopedia_character;
        panel.achievement_character = own_character;
        panel.achievement_completion =
            selected.then_some(panel.achievement_completion.unwrap_or(Completion::Completed));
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
    pub(in crate::play) fn start_cyclopedia_exchange(
        &self,
        command: &FeatureCommand,
    ) -> Option<ReplyFor> {
        input::start_exchange(&mut lock(&self.0), command)
    }

    pub(in crate::play) fn cyclopedia_reply(&self, reply: ReplyFor, result: &GatedCommandResult) {
        input::resolve_reply(&mut lock(&self.0), reply, result);
    }

    // Fixtures that feed replies directly still advance the production dispatch phase.
    #[cfg(test)]
    pub(crate) fn poll_cyclopedia_command(
        &self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    ) -> Result<crate::combat_input::PlayCommand, tokio::sync::mpsc::error::TryRecvError> {
        input::drain_cyclopedia_intents(&mut lock(&self.0));
        commands.try_recv()
    }

    #[cfg(test)]
    pub(in crate::play) fn cyclopedia_character_result(&self, result: &GatedCommandResult) {
        input::test_reply(&mut lock(&self.0), None, false, result);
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
    pub(crate) fn bevy_kill_credits_initialize(&self) {
        self.kill_credits_initialize(true);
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
        input::test_reply(&mut lock(&self.0), None, true, result);
    }
    pub(crate) fn bevy_start_cyclopedia_exchange(&self, command: &FeatureCommand) -> bool {
        self.start_cyclopedia_exchange(command).is_some()
    }

    pub(crate) fn bevy_cyclopedia_result(&self, result: &GatedCommandResult) {
        self.cyclopedia_character_result(result);
    }
    pub(crate) fn bevy_own_statistics_request_id(&self, command: &FeatureCommand) -> Option<u64> {
        input::test_request_id(&lock(&self.0), command)
    }
    pub(crate) fn bevy_cyclopedia_result_for_request(
        &self,
        request_id: u64,
        result: &GatedCommandResult,
    ) {
        input::test_reply(&mut lock(&self.0), Some(request_id), false, result);
    }
}

//! Logout requests and receipts, including the offline-training batch handoff.
use super::{Mailbox, Outbox, PlayEvent, PlayLink, lock};
use crate::combat_input::PlayCommand;
use oteryn_session::LogoutResult;

impl Mailbox {
    pub(in crate::play) fn cancel_target_walk_for_logout(&mut self) {
        oteryn_client_ui::target_move::cancel(&mut self.target_walk);
    }
}

impl Outbox {
    pub(in crate::play) fn logout_refused(&self, result: Option<LogoutResult>) {
        let mut mailbox = lock(&self.0);
        mailbox.logout_requested = None;
        #[cfg(bevy_shell)]
        mailbox.training_logout_batch.clear();
        mailbox.logout_refused = Some(result);
    }

    pub(in crate::play) fn logged_out(&self) {
        self.finish_logout(false);
    }

    pub(in crate::play) fn accepted_logout_request(&self) {
        self.finish_logout(true);
    }

    fn finish_logout(&self, _requested: bool) {
        self.market_details_end();
        self.performance_reset();
        self.inventory_end();
        self.container_end();
        let mut mailbox = lock(&self.0);
        #[cfg(bevy_shell)]
        if !_requested {
            mailbox.training_logout_batch.clear();
        }
        mailbox.end_custom_hotkeys();
        if let Some(launcher) = &mailbox.connection.coin_shop {
            launcher.end();
        }
        mailbox.arena.end();
        mailbox.properties.end();
        mailbox.task_board = Default::default();
        mailbox.premium_game = Default::default();
        mailbox.end_wheel_visuals();
        mailbox.item_forge.resource_dialog.reset();
        mailbox.weapon_proficiency = Default::default();
        mailbox.imbue = Default::default();
        mailbox.analyser = Default::default();
        mailbox.capture_player_hits = Default::default();
        mailbox.combat_capture = Default::default();
        mailbox.cast_chat = Default::default();
        mailbox.cast_control = Default::default();
        mailbox.spellbook_details = Default::default();
        mailbox.server_info = Default::default();
        mailbox.quest_info_revision = None;
        mailbox.spell_catalog = Default::default();
        mailbox.hud_resource = Default::default();
        mailbox.spell_bar = Default::default();
        mailbox.bar_actions = Default::default();
        mailbox.boss_encounter_end();
        mailbox.player_trade = Default::default();
        mailbox.battle_end();
        mailbox.actor_live_state = Default::default();
        mailbox.player_status = Default::default();
        mailbox.stash_end();
        mailbox.depot = Default::default();
        mailbox.depot_shutdown = true;
        mailbox.imbue_shutdown = true;
        #[cfg(bevy_shell)]
        mailbox.achievement_banners.clear();
        mailbox.achievement_notices = Default::default();
        mailbox.achievements = Default::default();
        mailbox.highscores = Default::default();
        mailbox.highscores_shutdown = true;
        mailbox.sanctions = Default::default();
        mailbox.tutorial_vocation = Default::default();
        mailbox.chat.guild = Default::default();
        mailbox.chat.guild_selected = false;
        mailbox.chat.guild_open = false;
        mailbox.npc_shop = Default::default();
        mailbox.dialogue = Default::default();
        mailbox.dialogue_shutdown = true;
        mailbox.chat_public.speech_selected = false;
        mailbox.chat_public.pending = false;
        mailbox.animus = Default::default();
        mailbox.loyalty_skills = Default::default();
        mailbox.condition_status = Default::default();
        mailbox.mechanics_status = Default::default();
        mailbox.rest_status = Default::default();
        mailbox.battle_instinct_status = Default::default();
        mailbox.skill_progress = Default::default();
        mailbox.party_effects = Default::default();
        mailbox.potion_durations = Default::default();
        mailbox.ended.get_or_insert(PlayEvent::LoggedOut);
    }
}

impl PlayLink {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        lock(&self.mailbox).logout_requested.is_some()
    }

    pub fn request_logout(&self) {
        self.send_logout_with(
            #[cfg(bevy_shell)]
            Vec::new(),
        );
    }

    fn send_logout_with(
        &self,
        #[cfg(bevy_shell)] batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.cancel_target_walk_for_logout();
        #[cfg(bevy_shell)]
        if !batch.is_empty() && mailbox.world_input_blocked() {
            return;
        }
        if !mailbox.scope_pending
            && mailbox.logout_requested.is_none()
            && self.commands.send(PlayCommand::Logout).is_ok()
        {
            mailbox.logout_requested = Some(std::time::Instant::now());
            #[cfg(bevy_shell)]
            {
                mailbox.training_logout_batch = batch;
            }
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn request_training_logout(
        &self,
        batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        self.send_logout_with(batch);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn take_training_logout_batch(
        &self,
    ) -> Vec<crate::character_selection::TrainingSelection> {
        std::mem::take(&mut lock(&self.mailbox).training_logout_batch)
    }

    #[cfg(any(bevy_shell, test))]
    pub(crate) fn take_multi_training_offer(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        std::mem::take(&mut mailbox.multi_training_offered) && !mailbox.world_input_blocked()
    }
}

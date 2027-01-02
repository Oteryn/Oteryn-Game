//! Session outbox delivery and command lifecycle; state remains owned by the mailbox.
use super::*;
impl Mailbox {
    pub(in crate::play) fn apply_step_outcome(&mut self, mut outcome: StepOutcome) {
        if let Some(delta) = &mut outcome.world_spatial_delta {
            self.observe_actor_position(delta.value.actor_position);
            delta.value.actor_position = self.wire_frame().to_native(delta.value.actor_position);
        }
        self.movement_turn = None;
        let older = std::mem::take(&mut self.pushed);
        self.before.absorb(older);
        self.check_server_messages();
        self.stepped = Some(Box::new(outcome));
    }
}
impl Outbox {
    pub(in crate::play) fn session_cancelled(&self) -> bool {
        let mailbox = lock(&self.0);
        mailbox.player_typing_shutdown || mailbox.terminal_claimed()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn stepped(&self, outcome: StepOutcome) {
        self.fixture_step_result(outcome);
    }

    /// Delivers validated session events to the native view (also used by the headless harness).
    pub fn push(&self, events: Vec<SessionEvent>) {
        lock(&self.0).push_events(events);
    }
}

impl Outbox {
    pub(in crate::play) fn entities(&self, entities: Vec<WorldSpatialEntity>) {
        lock(&self.0).entities(entities);
    }

    /// The first end wins.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn end(&self, class: PublicClass) {
        if lock(&self.0).claim_fault(class, None) {
            self.clear_end_panels();
        }
    }

    pub(in crate::play) fn end_with_error(&self, error: &oteryn_session::SessionError) {
        eprintln!("[DBG] end {error:?}");
        if lock(&self.0).claim_fault(crate::play::public_class(error), Some(error)) {
            self.clear_end_panels();
        }
    }

    pub(super) fn clear_end_panels(&self) {
        self.market_details_end();
        self.performance_reset();
        self.flush_support_settlements();
        self.inventory_end();
        self.container_end();
        let mut mailbox = lock(&self.0);
        mailbox.end_custom_hotkeys();
        if let Some(launcher) = &mailbox.connection.coin_shop {
            launcher.end();
        }
        mailbox.arena.end();
        mailbox.discovery.end();
        mailbox.properties.end();
        mailbox.subarea = Default::default();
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
        #[cfg(any(bevy_shell, test, feature = "test-support"))]
        mailbox.achievement_banners.clear();
        mailbox.achievement_notices = Default::default();
        mailbox.achievements = Default::default();
        mailbox.highscores = Default::default();
        mailbox.highscores_shutdown = true;
        mailbox.sanctions = Default::default();
        mailbox.notices.tutorial.clear();
        mailbox.notices.tutorial_ids.clear();
        mailbox.tutorial_vocation = Default::default();
        mailbox.chat.guild = Default::default();
        mailbox.chat.guild_selected = false;
        mailbox.chat.guild_open = false;
        mailbox.npc_shop = Default::default();
        mailbox.dialogue = Default::default();
        mailbox.npc_reply_expected = None;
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
    }
}

/// The shell's end of the session task: steps out, a bounded mailbox in, neither ever blocking.
#[derive(Debug)]
pub struct PlayLink {
    pub(in crate::play) owns_session: bool,
    pub(in crate::play) commands: UnboundedSender<PlayCommand>,
    pub(in crate::play) mailbox: SharedMailbox,
}

impl PlayLink {
    pub fn admitted_play_channel(
        world: &str,
        character: &str,
    ) -> (Self, UnboundedReceiver<PlayCommand>, Outbox) {
        let character = oteryn_platform_client::native_login::parse_uuid_v7(world)
            .filter(|_| !character.is_empty())
            .map(|world| (world, character.to_owned()));
        play_channel_with_proficiency_character(character)
    }

    #[cfg(bevy_shell)]
    pub fn market_finish_open_book(&self, present: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let mailbox = &mut *mailbox;
        let opened = mailbox.market_shortcut.finish(&mut mailbox.market, present);
        if opened {
            mailbox.publish_market_statistics();
        }
        opened
    }

    /// Select a shared desktop frontend before presenting any admitted game UI.
    /// Stored in the connection mailbox so all non-owning links use the same presenter.
    pub fn use_shared_frontend(&self) {
        lock(&self.mailbox).shared_frontend = true;
    }

    #[must_use]
    pub fn uses_shared_frontend(&self) -> bool {
        lock(&self.mailbox).shared_frontend
    }

    /// Shares the admitted session's byte counters with every link of this connection.
    pub fn set_traffic(&self, traffic: Arc<crate::traffic::Traffic>) {
        lock(&self.mailbox).traffic = Some(traffic);
    }

    /// `(sent, received)` bytes of the admitted session, for diagnostics.
    #[must_use]
    pub fn traffic_bytes(&self) -> Option<(u64, u64)> {
        lock(&self.mailbox)
            .traffic
            .as_ref()
            .map(|traffic| traffic.bytes())
    }

    pub fn request(&self, direction: StepDir) {
        self.try_ordered_step(direction);
    }

    pub fn request_combat(&self, command: CombatCommand) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.world_input_blocked() {
            mailbox.cancel_walk_for_combat(command);
            let sent = self.commands.send(PlayCommand::Combat(command)).is_ok();
            if sent && matches!(command, CombatCommand::Modes(_)) {
                // The next mode button starts from these modes.
                mailbox.battle.sending(command);
            }
        }
    }

    #[cfg(bevy_shell)]
    pub fn stalled_logout(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        let mailbox = lock(&self.mailbox);
        mailbox
            .logout_gate()
            .requested_at()
            .filter(|sent| {
                now.saturating_duration_since(*sent) >= std::time::Duration::from_secs(5)
            })
            .or_else(|| {
                mailbox.traffic.as_ref()?.last_read().filter(|read| {
                    // Two missed five-second idle probes allow ordinary network jitter.
                    now.saturating_duration_since(*read) >= std::time::Duration::from_secs(10)
                })
            })
    }

    #[cfg(bevy_shell)]
    pub fn set_session_task(&self, handle: tokio::task::AbortHandle) {
        lock(&self.mailbox).connection.session_task = Some(handle);
    }

    #[cfg(bevy_shell)]
    pub fn force_disconnect(&self, sent: std::time::Instant) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let current = mailbox.logout_gate().requested_at() == Some(sent)
            || mailbox
                .traffic
                .as_ref()
                .and_then(|traffic| traffic.last_read())
                == Some(sent);
        if !current || !mailbox.claim_fault(PublicClass::SessionUnavailable, None) {
            return false;
        }
        if let Some(task) = &mailbox.connection.session_task {
            task.abort();
        }
        true
    }

    /// The next event: pushes older than the step outcome, the outcome, coalesced pushes, then end.
    pub fn poll(&self) -> Option<PlayEvent> {
        self.poll_weekly_results();
        let mut mailbox = lock(&self.mailbox);
        // The frame loop polls, so an action that waited for an answer goes out here.
        mailbox.run_queued(&self.commands);
        if mailbox.before != Pushed::default() {
            return Some(PlayEvent::Pushed(Box::new(std::mem::take(
                &mut mailbox.before,
            ))));
        }
        if let Some(outcome) = mailbox.stepped.take() {
            return Some(PlayEvent::Stepped(outcome));
        }
        // Retire the local step prediction before presenting authoritative movement
        // received while Logout was pending.
        if let Some(result) = mailbox.logout_refused.take() {
            return Some(PlayEvent::LogoutRefused(result));
        }
        if !mailbox.publishing && mailbox.pushed != Pushed::default() {
            return Some(PlayEvent::Pushed(Box::new(std::mem::take(
                &mut mailbox.pushed,
            ))));
        }
        if let Some(feedback) = mailbox.action_feedback.take() {
            return Some(PlayEvent::ActionFeedback(feedback));
        }
        if let Some(report) = mailbox.combat.pop_front() {
            return Some(PlayEvent::Combat(report));
        }
        mailbox.take_terminal_event()
    }
}

/// The channel pair between the shell and `run_session`.
pub fn play_channel() -> (PlayLink, UnboundedReceiver<PlayCommand>, Outbox) {
    play_channel_with_proficiency_character(None)
}

fn play_channel_with_proficiency_character(
    proficiency_character: Option<Character>,
) -> (PlayLink, UnboundedReceiver<PlayCommand>, Outbox) {
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let mailbox = Arc::new(Mutex::new(Mailbox {
        connection: ConnectionInputs {
            proficiency_character,
            ..ConnectionInputs::default()
        },
        ..Mailbox::default()
    }));
    lock(&mailbox).cyclopedia_commands = Some(commands.downgrade());
    let link = PlayLink {
        owns_session: true,
        commands,
        mailbox: Arc::clone(&mailbox),
    };
    if let Some(directory) = crate::support_delivery::directory() {
        link.queue_support_at(&directory);
    }
    (link, command_rx, Outbox(mailbox))
}

impl Drop for PlayLink {
    fn drop(&mut self) {
        if !self.owns_session {
            return;
        }
        lock(&self.mailbox).terminate_exchanges();
        self.channel_switch_close();
        let mut mailbox = lock(&self.mailbox);
        mailbox.end_custom_hotkeys();
        if let Some(launcher) = &mailbox.connection.coin_shop {
            launcher.end();
        }
        mailbox.properties.end();
        mailbox.subarea = Default::default();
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
        mailbox.world_event_shutdown = true;
        mailbox.highscores_shutdown = true;
        mailbox.npc_shop = Default::default();
        mailbox.dialogue = Default::default();
        mailbox.npc_reply_expected = None;
        mailbox.dialogue_shutdown = true;
        mailbox.vip.open = false;
        mailbox.inventory_shutdown = true;
        mailbox.containers.end();
        mailbox.browse_field.open = false;
        mailbox.item_forge.open = false;
        mailbox.quest_shutdown = true;
        mailbox.wheel_shutdown = true;
        mailbox.prey_shutdown = true;
        mailbox.depot_shutdown = true;
        mailbox.imbue_shutdown = true;
        mailbox.market_shutdown = true;
        mailbox.hireling_shutdown = true;
        // An armed summon-location pick and its target end with the session, so the next
        // map click is not taken as a summon location.
        mailbox.hireling_picking = false;
        mailbox.hireling.feedback = None;
        mailbox.hireling.target = None;
        mailbox.cyclopedia_character_shutdown = true;
        // CL26s1
        mailbox.chat_public_shutdown = true;
        // CL26s2: stop the player-typing native panel with the session.
        mailbox.player_typing_shutdown = true;
        // CL26s3
        mailbox.daily_reward_shutdown = true;
        // CL26s4
        mailbox.boss_encounter_shutdown = true;
        mailbox.boss_rewards_shutdown = true;
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "window_lifetime_tests.rs"]
mod window_lifetime_tests;

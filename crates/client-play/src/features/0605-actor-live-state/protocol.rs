use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, PlayLink, Stepper,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::actor_live_state::{self, state::QueryError};
#[cfg(bevy_shell)]
use oteryn_client_ui::player_status;
use oteryn_session::{
    CommandStatus, EntityKind, EntityRef, GatedCommandResult, SessionEvent, WorldSpatialEntity,
    live_status::*,
};

fn visible(entities: &[WorldSpatialEntity], target: EntityRef, players_only: bool) -> bool {
    entities.iter().any(|entity| {
        entity.entity == target
            && (entity.kind == EntityKind::Player
                || (!players_only && entity.kind == EntityKind::Creature))
    })
}

pub(in crate::play) fn handles(command: &FeatureCommand) -> bool {
    matches!(
        (command.capability, command.kind),
        (
            CAPABILITY_PLAYER_STATUS_V1,
            COMMAND_TYPE_PLAYER_STATUS_QUERY
        ) | (
            CAPABILITY_ACTOR_LIVE_STATE_V1,
            COMMAND_TYPE_FOLLOW_STATE | COMMAND_TYPE_MANA_SHIELD_REMAINING,
        )
    )
}

/// Lets a query without an answer be asked again; the confirmed values stay.
pub(in crate::play) fn query_dropped(mailbox: &mut Mailbox, command: &FeatureCommand) {
    match command.kind {
        COMMAND_TYPE_PLAYER_STATUS_QUERY => {
            if let Some(target) = decode_player_status_query(&command.payload) {
                mailbox.player_status.finish(target, None);
            }
        }
        COMMAND_TYPE_FOLLOW_STATE => mailbox.actor_live_state.follow_pending = false,
        kind => {
            debug_assert_eq!(kind, COMMAND_TYPE_MANA_SHIELD_REMAINING);
            mailbox.actor_live_state.shield_pending = false;
        }
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub fn quick_loot_premium(&self) -> (bool, Option<bool>) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.premium_game.selected,
            mailbox.premium_game.view.current_premium(),
        )
    }

    pub fn player_status_panel(&self) -> (bool, Option<(EntityRef, PlayerStatus)>) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.player_status.selected,
            mailbox.player_status.value(),
        )
    }

    pub fn request_player_status(&self, target: EntityRef) {
        let Some(command) = player_status::protocol::request(target) else {
            return;
        };
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.world_input_blocked()
            && visible(&mailbox.entities_wire, target, true)
            && mailbox.player_status.begin(target)
            && self.commands.send(PlayCommand::Feature(command)).is_err()
        {
            mailbox.player_status.finish(target, None);
        }
    }

    pub fn actor_live_state(&self) -> actor_live_state::state::ActorLiveState {
        lock(&self.mailbox).actor_live_state
    }

    pub fn refresh_actor_live_state(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() || !mailbox.actor_live_state.selected {
            return false;
        }
        // The caller's gap in the walk takes one read; a standing player leaves room for both.
        let both = mailbox.take_quiet_read();
        let shield_turn = mailbox.live_state_shield_turn;
        mailbox.live_state_shield_turn = !both && !shield_turn;
        if !mailbox.actor_live_state.follow_pending && (both || !shield_turn) {
            self.queue_follow_state(&mut mailbox);
        }
        let state = &mut mailbox.actor_live_state;
        let request = |command| self.commands.send(PlayCommand::Feature(command)).is_ok();
        if !state.shield_pending && (both || shield_turn) {
            state.shield_pending = request(actor_live_state::protocol::shield_request());
            if !state.shield_pending {
                state.shield = Some(Err(QueryError::Unavailable));
            }
        }
        state.follow_pending || state.shield_pending
    }
}

impl PlayLink {
    pub(in crate::play) fn queue_follow_state(&self, mailbox: &mut Mailbox) {
        let state = &mut mailbox.actor_live_state;
        if !state.selected {
            return;
        }
        // The session queue executes reads in order. A Follow intent requires its own
        // read even when an earlier HUD poll is still waiting for a reply.
        if self
            .commands
            .send(PlayCommand::Feature(
                actor_live_state::protocol::follow_request(),
            ))
            .is_ok()
        {
            state.follow_pending = true;
        } else if !state.follow_pending {
            state.follow = Some(Err(QueryError::Unavailable));
        }
    }
}

impl Outbox {
    pub(in crate::play) async fn refresh_shield_after_cast(
        &self,
        session: &mut impl Stepper,
    ) -> Result<(), oteryn_session::SessionError> {
        {
            let mut mailbox = lock(&self.0);
            if mailbox.world_input_blocked()
                || !mailbox.actor_live_state.selected
                || mailbox.actor_live_state.shield_pending
            {
                return Ok(());
            }
            mailbox.actor_live_state.shield_pending = true;
        }
        let command = actor_live_state::protocol::shield_request();
        let result = session.feature(&command).await;
        self.live_status_result(&command, result.as_ref().ok());
        result.map(|_| ())
    }

    pub(in crate::play) fn live_status_initialize(&self, session: &impl Stepper) {
        let mut mailbox = lock(&self.0);
        mailbox.player_status.selected = session.feature_selected(CAPABILITY_PLAYER_STATUS_V1);
        mailbox.actor_live_state.selected =
            session.feature_selected(CAPABILITY_ACTOR_LIVE_STATE_V1);
        mailbox.reset_live_status();
    }

    pub(in crate::play) fn live_status_preflight(&self, command: &FeatureCommand) -> bool {
        if !handles(command) || self.live_status_begin(command) {
            return true;
        }
        self.live_status_result(command, None);
        false
    }

    fn live_status_begin(&self, command: &FeatureCommand) -> bool {
        let mut mailbox = lock(&self.0);
        !mailbox.world_input_blocked()
            && match command.kind {
                COMMAND_TYPE_PLAYER_STATUS_QUERY => decode_player_status_query(&command.payload)
                    .is_some_and(|target| {
                        mailbox.player_status.is_current(target)
                            && visible(&mailbox.entities_wire, target, true)
                    }),
                COMMAND_TYPE_FOLLOW_STATE if mailbox.actor_live_state.selected => {
                    // An earlier reply may have released the pending flag while this
                    // read was still queued behind the Follow intent.
                    mailbox.actor_live_state.follow_pending = true;
                    true
                }
                COMMAND_TYPE_MANA_SHIELD_REMAINING => mailbox.actor_live_state.shield_pending,
                _ => false,
            }
    }

    pub(in crate::play) fn apply_live_status(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        if handles(command) {
            // Apply after the session has published any visibility or scope changes.
            self.live_status_result(command, Some(result));
        }
    }

    fn live_status_result(&self, command: &FeatureCommand, result: Option<&GatedCommandResult>) {
        let mut mailbox = lock(&self.0);
        let blocked = mailbox.world_input_blocked();
        match command.kind {
            COMMAND_TYPE_PLAYER_STATUS_QUERY => {
                if let Some(target) = decode_player_status_query(&command.payload) {
                    let current = !blocked
                        && mailbox.player_status.is_current(target)
                        && visible(&mailbox.entities_wire, target, true);
                    let value = result
                        .filter(|result| {
                            current
                                && matches!(
                                    result.status,
                                    CommandStatus::Accepted | CommandStatus::DuplicateReplay
                                )
                        })
                        .and_then(|result| PlayerStatus::decode(&result.payload));
                    mailbox.player_status.finish(target, value);
                    if current && let Some(result) = result {
                        const REFUSED: &str = "Player status query was refused.";
                        const INVALID: &str = "Invalid player status reply.";
                        const EXPIRED: &str = "Player status query result expired.";
                        let feedback = match result.status {
                            CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                                value.is_none().then_some(INVALID)
                            }
                            CommandStatus::Rejected => Some(REFUSED),
                            CommandStatus::DuplicateOutcomeExpired => Some(EXPIRED),
                        };
                        if feedback.is_some()
                            || matches!(mailbox.battle.feedback, Some(REFUSED | INVALID | EXPIRED))
                        {
                            mailbox.battle.feedback = feedback;
                        }
                    }
                }
            }
            COMMAND_TYPE_FOLLOW_STATE => {
                let target = live_query_payload(result, blocked).and_then(|bytes| {
                    decode_follow_state(bytes)
                        .map(|target| {
                            target.filter(|&target| visible(&mailbox.entities_wire, target, false))
                        })
                        .map_err(|_| QueryError::InvalidReply)
                });
                mailbox.actor_live_state.finish_follow(target);
            }
            kind => {
                debug_assert_eq!(kind, COMMAND_TYPE_MANA_SHIELD_REMAINING);
                let capacity = live_query_payload(result, blocked).and_then(|bytes| {
                    decode_mana_shield_status(bytes).ok_or(QueryError::InvalidReply)
                });
                mailbox.actor_live_state.finish_shield(capacity);
            }
        }
    }
}

fn live_query_payload(
    result: Option<&GatedCommandResult>,
    blocked: bool,
) -> Result<&[u8], QueryError> {
    match result.filter(|_| !blocked) {
        Some(result) => match result.status {
            CommandStatus::Accepted | CommandStatus::DuplicateReplay => Ok(&result.payload),
            CommandStatus::Rejected => Err(QueryError::Refused),
            CommandStatus::DuplicateOutcomeExpired => Err(QueryError::Expired),
        },
        None => Err(QueryError::Unavailable),
    }
}

impl Mailbox {
    pub(in crate::play) fn reset_live_status(&mut self) {
        self.player_status.reset();
        self.actor_live_state.reset();
    }

    pub(in crate::play) fn retain_live_status_targets(&mut self, entities: &[WorldSpatialEntity]) {
        self.player_status
            .retain_visible(|target| visible(entities, target, true));
        self.actor_live_state
            .retain_visible(|target| visible(entities, target, false));
    }

    pub(in crate::play) fn live_status_visibility(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                self.player_status
                    .retain_visible(|target| !delta.value.leave.contains(&target));
                self.actor_live_state
                    .retain_visible(|target| !delta.value.leave.contains(&target));
            }
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
mod audit_lane02 {
    use super::*;
    use crate::{
        combat_input::{CombatCommand, CombatReport},
        play::{PlayView, play_channel},
    };
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, LogoutResult, SessionError, SpellCastDisposition,
        StepDirection, StepOutcome,
    };

    struct CastPeer;

    impl Stepper for CastPeer {
        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Ok(CombatReport::Cast(SpellCastDisposition::Cast))
        }

        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            assert_eq!(command.kind, COMMAND_TYPE_MANA_SHIELD_REMAINING);
            Ok(GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: 42_u32.to_le_bytes().to_vec(),
            })
        }

        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn serve(&mut self, _: std::time::Duration) -> Result<(), SessionError> {
            Ok(())
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            vec![]
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }
    }

    fn follow_fixture(
        link: &PlayLink,
    ) -> Result<(PlayView, EntityRef), Box<dyn std::error::Error>> {
        let target = EntityRef {
            identity: [3; 16],
            generation: 7,
        };
        let actor = WorldSpatialEntity {
            entity: target,
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            position: ActorPosition {
                x: 101,
                y: 100,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.target_move_selected = true;
            mailbox.actor_live_state.selected = true;
            mailbox.entities_wire.push(actor);
        }
        let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![actor])?;
        Ok((view, target))
    }

    #[test]
    fn a_gap_in_the_walk_takes_one_live_state_read() -> Result<(), Box<dyn std::error::Error>> {
        let (link, mut commands, _outbox) = play_channel();
        lock(&link.mailbox).actor_live_state.selected = true;
        let gap = || {
            let now = std::time::Instant::now();
            let mut mailbox = lock(&link.mailbox);
            mailbox.quiet_reads.hold(true, true, now);
            mailbox.quiet_reads.hold(true, false, now);
        };
        for kind in [
            COMMAND_TYPE_FOLLOW_STATE,
            COMMAND_TYPE_MANA_SHIELD_REMAINING,
        ] {
            gap();
            assert!(link.quiet_read());
            assert!(link.refresh_actor_live_state());
            assert!(
                matches!(commands.try_recv()?, PlayCommand::Feature(query) if query.kind == kind)
            );
            assert!(
                commands.try_recv().is_err(),
                "a second read delays the step"
            );
        }
        Ok(())
    }

    #[test]
    fn follow_reissues_read_after_outstanding_hud_poll() -> Result<(), Box<dyn std::error::Error>> {
        let (link, mut commands, outbox) = play_channel();
        let (mut view, target) = follow_fixture(&link)?;
        assert!(link.refresh_actor_live_state());
        let PlayCommand::Feature(old_read) = commands.try_recv()? else {
            return Err("HUD follow poll missing".into());
        };
        assert_eq!(old_read.kind, COMMAND_TYPE_FOLLOW_STATE);
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(query) if query.kind == COMMAND_TYPE_MANA_SHIELD_REMAINING)
        );
        assert!(view.follow_context(&link, target));
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(_)
        ));
        outbox.apply_live_status(
            &old_read,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: oteryn_protocol_oteryn::attack::encode_attack_target_intent(None)
                    .map_err(|error| format!("{error:?}"))?,
            },
        );
        let Ok(PlayCommand::Feature(read)) = commands.try_recv() else {
            return Err("Follow must reissue the read after the HUD poll completes".into());
        };
        assert_eq!(read.kind, COMMAND_TYPE_FOLLOW_STATE);
        assert!(outbox.live_status_preflight(&read));
        outbox.apply_live_status(
            &read,
            &GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::Accepted,
                payload: oteryn_protocol_oteryn::attack::encode_attack_target_intent(Some(&target))
                    .map_err(|error| format!("{error:?}"))?,
            },
        );
        assert_eq!(link.actor_live_state().follow_target(), Some(target));
        Ok(())
    }

    #[tokio::test]
    async fn follow_intent_and_cast_refresh_their_live_state_before_polling()
    -> Result<(), Box<dyn std::error::Error>> {
        let (link, mut commands, outbox) = play_channel();
        let (mut view, target) = follow_fixture(&link)?;
        assert!(view.follow_context(&link, target));
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(_)
        ));
        assert!(
            matches!(commands.try_recv(), Ok(PlayCommand::Feature(query)) if query.kind == COMMAND_TYPE_FOLLOW_STATE),
            "the follow action must queue its own read"
        );
        outbox
            .battle_run(
                &mut CastPeer,
                PlayCommand::Combat(CombatCommand::Cast(std::num::NonZeroU32::MIN)),
            )
            .await?;
        assert_eq!(
            link.actor_live_state().shield_capacity(),
            Some(ManaShieldStatus {
                remaining: 42,
                maximum: None
            })
        );
        Ok(())
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    /// The server's follow read names `target`; target movement is negotiated.
    pub fn bevy_follow_target(&self, target: oteryn_session::EntityRef) {
        let mut mailbox = lock(&self.0);
        mailbox.target_move_selected = true;
        mailbox.actor_live_state.selected = true;
        mailbox.actor_live_state.follow = Some(Ok(Some(target)));
    }

    /// The server's mana shield read answered `left`.
    pub fn bevy_mana_shield(&self, left: u32) {
        lock(&self.0).actor_live_state.shield = Some(Ok(ManaShieldStatus {
            remaining: left,
            maximum: None,
        }));
    }
}

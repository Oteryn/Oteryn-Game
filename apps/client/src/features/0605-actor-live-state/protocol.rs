use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
#[cfg(bevy_shell)]
use crate::{combat_input::PlayCommand, play::PlayLink};
use oteryn_client_runtime::raw_feature::FeatureCommand;
#[cfg(bevy_shell)]
use oteryn_client_ui::{actor_live_state, player_status};
use oteryn_client_ui::actor_live_state::state::QueryError;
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

fn handles(command: &FeatureCommand) -> bool {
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

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn player_status_panel(&self) -> (bool, Option<(EntityRef, PlayerStatus)>) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.player_status.selected,
            mailbox.player_status.value(),
        )
    }

    pub(crate) fn request_player_status(&self, target: EntityRef) {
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

    pub(crate) fn actor_live_state(&self) -> actor_live_state::state::ActorLiveState {
        lock(&self.mailbox).actor_live_state
    }

    pub(crate) fn refresh_actor_live_state(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() || !mailbox.actor_live_state.selected {
            return false;
        }
        let state = &mut mailbox.actor_live_state;
        let request = |command| self.commands.send(PlayCommand::Feature(command)).is_ok();
        if !state.follow_pending {
            state.follow_pending = request(actor_live_state::protocol::follow_request());
            if !state.follow_pending {
                state.follow = Some(Err(QueryError::Unavailable));
            }
        }
        if !state.shield_pending {
            state.shield_pending = request(actor_live_state::protocol::shield_request());
            if !state.shield_pending {
                state.shield = Some(Err(QueryError::Unavailable));
            }
        }
        state.follow_pending || state.shield_pending
    }
}

impl Outbox {
    pub(in crate::play) fn live_status_initialize(&self, session: &impl Stepper) {
        let mut mailbox = lock(&self.0);
        mailbox.player_status.selected = session.feature_selected(CAPABILITY_PLAYER_STATUS_V1);
        mailbox.actor_live_state.selected =
            session.feature_selected(CAPABILITY_ACTOR_LIVE_STATE_V1);
        mailbox.reset_live_status();
    }

    pub(in crate::play) fn live_status_preflight(&self, command: &FeatureCommand) -> bool {
        if !handles(command) || self.live_status_current(command) {
            return true;
        }
        self.live_status_result(command, None);
        false
    }

    fn live_status_current(&self, command: &FeatureCommand) -> bool {
        let mailbox = lock(&self.0);
        !mailbox.world_input_blocked()
            && match command.kind {
                COMMAND_TYPE_PLAYER_STATUS_QUERY => decode_player_status_query(&command.payload)
                    .is_some_and(|target| {
                        mailbox.player_status.is_current(target)
                            && visible(&mailbox.entities_wire, target, true)
                    }),
                COMMAND_TYPE_FOLLOW_STATE => mailbox.actor_live_state.follow_pending,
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
                        .map(|target| target.filter(|&target| visible(&mailbox.entities_wire, target, false)))
                        .map_err(|_| QueryError::InvalidReply)
                });
                mailbox.actor_live_state.finish_follow(target);
            }
            kind => {
                debug_assert_eq!(kind, COMMAND_TYPE_MANA_SHIELD_REMAINING);
                let capacity = live_query_payload(result, blocked).and_then(|bytes| {
                    decode_mana_shield_remaining(bytes).ok_or(QueryError::InvalidReply)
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

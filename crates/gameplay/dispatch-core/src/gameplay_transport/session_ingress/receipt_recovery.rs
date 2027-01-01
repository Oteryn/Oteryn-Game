//! Core part of `gameplay_transport::session_ingress::receipt_recovery`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmittedSession;
use super::CommandId;
use super::PendingDelivery;
use super::SessionCommandStream;
use super::SessionCommands;
use crate::durability::command_receipt::ReplyReceipt;
use crate::gameplay_transport::team_finder_leader::TeamFinderNotice;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::boss_difficulty;
use oteryn_protocol_oteryn::container_batch;
use oteryn_protocol_oteryn::container_sort;
use oteryn_protocol_oteryn::guild_bank;
use oteryn_protocol_oteryn::hazard;
use oteryn_protocol_oteryn::player_report;
use oteryn_protocol_oteryn::team_finder;
use oteryn_protocol_oteryn::team_finder_members;
use oteryn_protocol_oteryn::world_event;

/// Add the read-only keyed lookup in durability. A receipt with follow-up effects
/// remains pending until its owner reconciles those effects.
fn receipt_for(
    session: crate::foundation::GameSessionId,
    command: ClientCommandView<'_>,
) -> Option<ReplyReceipt> {
    match command.command_type {
        boss_difficulty::COMMAND_TYPE_BOSS_DIFFICULTY => {
            boss_difficulty::decode_request(command.payload)
                .ok()
                .map(|request| {
                    if matches!(request, boss_difficulty::Request::Start { .. }) {
                        ReplyReceipt::BossDifficultyStart
                    } else {
                        ReplyReceipt::BossDifficulty
                    }
                })
        }
        oteryn_protocol_oteryn::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS
            if oteryn_protocol_oteryn::bosstiary_slots::BossSlotRequest::decode(
                command.payload,
            )
            .is_some_and(|request| {
                use oteryn_protocol_oteryn::bosstiary_slots::BossSlotRequest;
                let action = match &request {
                    BossSlotRequest::Detailed(inner) => inner.as_ref(),
                    plain => plain,
                };
                !matches!(action, BossSlotRequest::Query)
            }) =>
        {
            Some(ReplyReceipt::BossSlot(
                super::super::npc_trade_command::derived(
                    b"boss-slot:occurrence",
                    session,
                    command.command_id,
                ),
            ))
        }
        oteryn_protocol_oteryn::exiva::COMMAND_TYPE_EXIVA_SETTINGS
            if oteryn_protocol_oteryn::exiva::Request::decode(command.payload).is_some_and(
                |request| {
                    !matches!(
                        request.operation,
                        oteryn_protocol_oteryn::exiva::Operation::List
                            | oteryn_protocol_oteryn::exiva::Operation::GuildList
                    )
                },
            ) =>
        {
            Some(ReplyReceipt::ExivaSettings)
        }
        container_sort::COMMAND_TYPE_CONTAINER_SORT => Some(ReplyReceipt::ContainerSort),
        guild_bank::COMMAND_TYPE_GUILD_BANK_INTENT
            if guild_bank::decode_guild_bank_intent(command.payload).is_ok_and(|intent| {
                !matches!(intent.action, guild_bank::GuildBankAction::Disband(_))
            }) =>
        {
            Some(ReplyReceipt::GuildBank)
        }
        hazard::COMMAND_TYPE_HAZARD
            if hazard::decode_request(command.payload)
                .is_ok_and(|selection| selection.is_some()) =>
        {
            Some(ReplyReceipt::Hazard)
        }
        container_batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE
        | container_batch::COMMAND_TYPE_STASH_CONTAINER
            if matches!(
                container_batch::Request::decode(command.payload),
                Some(container_batch::Request::Confirm { .. })
            ) =>
        {
            Some(
                if command.command_type == container_batch::COMMAND_TYPE_STASH_CONTAINER {
                    ReplyReceipt::StashContainer
                } else {
                    ReplyReceipt::ManagedContainerMove
                },
            )
        }
        player_report::COMMAND_TYPE_PLAYER_REPORT
        | player_report::COMMAND_TYPE_NAMED_RULE_VIOLATION => Some(ReplyReceipt::PlayerReport),
        team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT
        | team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE => {
            Some(ReplyReceipt::TeamFinderLeader)
        }
        team_finder_members::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION
        | team_finder_members::COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION => {
            Some(ReplyReceipt::TeamFinderMember)
        }
        world_event::COMMAND_TYPE_WORLD_EVENT_QUERY => Some(ReplyReceipt::WorldEvent),
        _ => None,
    }
}

impl SessionCommandStream {
    pub fn track_reply_receipt(
        &self,
        session: crate::foundation::GameSessionId,
        command: ClientCommandView<'_>,
    ) {
        let Some(receipt) = receipt_for(session, command) else {
            return;
        };
        if let Some(entry) = &self.state
            && let Ok(mut state) = entry.lock()
            && let Some(pending) = &mut state.pending_delivery
            && pending.command == command.command_id
        {
            pending.reply_receipt = Some(receipt);
        }
    }
}

impl PendingDelivery {
    fn matches_lost(self, lost: &AdmittedSession) -> bool {
        self.generation == lost.continuity.connection_generation
            && self.selected == lost.continuity.selected_capabilities
            && self.sequence.checked_sub(1) == Some(lost.continuity.server_sequence)
            && self.command.checked_add(1) == Some(lost.continuity.next_command_id)
    }
}

impl SessionCommands {
    pub fn remember_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
        notice: Option<TeamFinderNotice>,
    ) {
        let _ = self.replace_team_finder_notice(admitted, command, notice);
    }

    pub fn take_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
    ) -> Option<TeamFinderNotice> {
        self.replace_team_finder_notice(admitted, command, None)
    }

    fn replace_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
        notice: Option<TeamFinderNotice>,
    ) -> Option<TeamFinderNotice> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&admitted.game_session_id)?.lock().ok()?;
        if state.active
            && state.pending_delivery.is_some_and(|pending| {
                pending.command == command
                    && pending.generation == admitted.continuity.connection_generation
                    && pending.selected == admitted.continuity.selected_capabilities
                    && matches!(
                        pending.reply_receipt,
                        Some(ReplyReceipt::TeamFinderLeader | ReplyReceipt::TeamFinderMember)
                    )
            })
        {
            return std::mem::replace(&mut state.team_finder_notice, notice);
        }
        None
    }

    pub fn lost_reply_receipt(&self, lost: &AdmittedSession) -> Option<(CommandId, ReplyReceipt)> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&lost.game_session_id)?.lock().ok()?;
        let pending = state.pending_delivery?;
        if state.active || state.ingress.outstanding() != 1 || !pending.matches_lost(lost) {
            return None;
        }
        Some((
            CommandId::new(pending.command).ok()?,
            pending.reply_receipt?,
        ))
    }

    pub fn finish_lost_reply(
        &self,
        lost: &AdmittedSession,
        command: CommandId,
        receipt: ReplyReceipt,
        rejected: bool,
        payload: &[u8],
    ) -> Option<(bool, Option<TeamFinderNotice>)> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&lost.game_session_id)?.lock().ok()?;
        if state.active {
            return None;
        }
        let Some(pending) = state.pending_delivery else {
            // A parallel resume can have reconciled the same original already.
            return (state.ingress.outstanding() == 0).then_some((false, None));
        };
        if !pending.matches_lost(lost)
            || pending.command != command.get()
            || pending.reply_receipt != Some(receipt)
        {
            return None;
        }
        state.complete_reconciled(command, rejected, payload)?;
        Some((true, state.team_finder_notice.take()))
    }
}

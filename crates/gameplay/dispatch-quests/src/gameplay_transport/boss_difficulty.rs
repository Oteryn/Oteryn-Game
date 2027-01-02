//! W21 window actions under the admitted runtime and durable character/session owner.

use crate::durability::{
    DurabilityError,
    command_receipt::{LostCommandReply, ReplyReceipt},
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::boss_difficulty as wire;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn boss_difficulty_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        payload: &[u8],
    ) -> GuildReply {
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return GuildReply::Rejected;
        };
        if command_id == 0
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BOSS_DIFFICULTY_V1)
            || wire::decode_request(payload).is_err()
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || fence.runtime_scope.world_id() != admitted.world_id
        {
            return GuildReply::Rejected;
        }
        {
            let runtime = self.runtime.lock().await;
            // Compare the tagged scope against the actual owner. A Channel UUID cannot stand
            // in for an Instance UUID, and a valid foreign actor cannot borrow this runtime.
            if !runtime.owner_fence().is_ok_and(|owner| {
                owner.is_current_for_scope(fence.runtime_scope, fence.scope_ownership_generation)
            }) || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return GuildReply::Rejected;
            }
        }
        // Capability 492: progress windows of a pity boss carry the Moonsilver tracker.
        let pity = admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_BOSS_DIFFICULTY_PITY_V1);
        let result = self
            .root
            .boss_difficulty_command_with_pity(
                self.character,
                self.holder,
                fence,
                command_id,
                payload,
                pity,
            )
            .await;
        let starting = matches!(
            wire::decode_request(payload),
            Ok(wire::Request::Start { .. })
        );
        let result = match result {
            Err(
                DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded,
            ) if starting => {
                // The selection receipt proves only the draft. Keep Start in this
                // owner so encounter admission runs before returning a wire result.
                let Ok(id) = crate::foundation::CommandId::new(command_id) else {
                    return GuildReply::Unavailable;
                };
                match AdmissionRetryBudget::for_command(self.root)
                    .retry_command_guard(async || {
                        self.root
                            .read_current_command_reply(
                                fence,
                                id,
                                ReplyReceipt::BossDifficultyStart,
                            )
                            .await
                    })
                    .await
                {
                    Ok(LostCommandReply::Stored { payload, .. }) => Ok(Some(payload)),
                    Ok(LostCommandReply::Absent) => Ok(None),
                    _ => return GuildReply::Unavailable,
                }
            }
            result => result,
        };
        match result {
            Ok(Some(reply)) if starting => {
                self.finish_boss_difficulty_start(admitted, command_id, reply)
                    .await
            }
            Ok(Some(reply)) => GuildReply::Payload(reply),
            Ok(None) => GuildReply::Rejected,
            Err(_) => GuildReply::Unavailable,
        }
    }

    pub async fn finish_boss_difficulty_start(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        reply: Vec<u8>,
    ) -> GuildReply {
        let Ok((selection, _)) = wire::decode_reply_with_pity(&reply) else {
            return GuildReply::Unavailable;
        };
        let wire::Reply::Window {
            context,
            boss_key,
            selected_difficulty,
            ..
        } = selection
        else {
            return GuildReply::Payload(reply);
        };
        let selected_world = if boss_key
            == crate::durability::quest_world_callback::phosphorus_world::KEY
        {
            self.use_selected_phosphorus_lever(admitted, command_id, context, selected_difficulty)
                .await
        } else {
            None
        };
        let accepted = match selected_world {
            Some(false) if self.has_pending_quest_callback(admitted.game_session_id) => {
                return GuildReply::Unavailable;
            }
            Some(accepted) => accepted,
            None => {
                let Ok(key) = oteryn_protocol_oteryn::boss_encounter::encode_boss_key(&boss_key)
                else {
                    return GuildReply::Rejected;
                };
                let Some((status, _)) = self.boss_activity_start(admitted, command_id, &key).await
                else {
                    return GuildReply::Unavailable;
                };
                status == crate::foundation::CommandStatus::Accepted
            }
        };
        let outcome = if accepted {
            wire::Reply::Closed { context }
        } else {
            wire::Reply::Refused {
                context: Some(context),
                reason: wire::Refusal::AdmissionRefused,
            }
        };
        match wire::encode_reply(&outcome) {
            Ok(bytes) => GuildReply::Payload(bytes),
            Err(_) => GuildReply::Unavailable,
        }
    }
}

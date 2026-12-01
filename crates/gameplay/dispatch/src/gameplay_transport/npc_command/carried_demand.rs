use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
use crate::durability::consume_transform::{
    ConsumeTransformRequest,
    carried_demand::{DEMONS_LULLABY, DemandAction},
};
use crate::durability::reward_claim_mint::QuestRewardAdmission;
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_gameplay_quests::quest::carried_demand::LULLABY_NPC;

type Contact = (u64, u64, String);

#[derive(Clone)]
pub(super) struct Pending {
    contact: Contact,
    returning: bool,
    confirmation: Option<(u64, NpcTalkIntent)>,
}

pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<Contact> {
    let contact = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    (contact.2 == LULLABY_NPC
        && ["challenge", "baby", "yes", "no"]
            .iter()
            .any(|topic| intent.text.trim().eq_ignore_ascii_case(topic)))
    .then_some(contact)
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    contact: Contact,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let reply = |line: &str| NpcConversations::bank_reply(&intent, line.into());
    let session = command.game_session_id;
    let returning = {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        let state = sessions.entry(session).or_default();
        if intent.text.trim().eq_ignore_ascii_case("challenge")
            || intent.text.trim().eq_ignore_ascii_case("baby")
        {
            let returning = intent.text.trim().eq_ignore_ascii_case("baby");
            state.carried_demand = Some(Pending {
                contact,
                returning,
                confirmation: None,
            });
            return reply(if returning {
                "Are you ready to return my infant? Say yes to hand it back."
            } else {
                "Will you care for my infant? Say yes to take it with you."
            });
        }
        if intent.text.trim().eq_ignore_ascii_case("no") {
            state.carried_demand = None;
            return reply("Very well.");
        }
        let Some(pending) = state
            .carried_demand
            .as_ref()
            .filter(|pending| pending.contact == contact)
        else {
            return reply("Say challenge to take an infant, or baby to return it.");
        };
        pending.returning
    };
    let (Some(item_fence), Ok(id), Some(native)) = (
        command.item_fence,
        CommandId::new(command.command_id),
        admission
            .active_generation
            .and_then(|active| active.native_gameplay()),
    ) else {
        return rejected();
    };
    let Some(permit) = admission.spell_lane_permit().await else {
        return rejected();
    };
    let _slot = admission
        .revision_sequencer
        .acquire(item_fence.character_id)
        .await;
    let Ok(Some(fence)) = admission.current_quest_fence(session).await else {
        return rejected();
    };
    if fence.item_fence() != item_fence {
        return rejected();
    }
    {
        let runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !admission.states.player_trades.physical_service(session)
            || admission.states.npc_conversations.current_npc(
                &admission.states.chat,
                &runtime,
                actor,
                session,
                &intent,
            ) != Some(contact.clone())
        {
            return rejected();
        }
    }
    {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        let Some(pending) = sessions
            .get_mut(&session)
            .and_then(|state| state.carried_demand.as_mut())
        else {
            return rejected();
        };
        if pending.returning != returning
            || pending.contact != contact
            || pending
                .confirmation
                .as_ref()
                .is_some_and(|(ordinal, _)| *ordinal != command.command_id)
        {
            return rejected();
        }
        pending.confirmation = Some((command.command_id, intent.clone()));
    }
    let command = CommandRef::new(session, id);
    let profile = &DEMONS_LULLABY;
    let weights = super::super::item_ref_admission::NativeItemWeights(native)
        .with_wheel(admission.premium_coordinator);
    let committed = if returning {
        let Ok(bytes) = oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(&intent) else {
            return rejected();
        };
        admission
            .root
            .use_carried_demand(
                &permit,
                admission.character,
                admission.holder,
                item_fence,
                ConsumeTransformRequest {
                    command,
                    source: [0; 16],
                    target: None,
                    intent: bytes,
                },
                native,
                &weights,
                profile,
                DemandAction::Return,
            )
            .await
            .map(|result| {
                result.is_some_and(|receipt| receipt.disposition == UseDisposition::Committed)
            })
    } else {
        admission
            .root
            .issue_carried_demand(
                admission.character,
                admission.holder,
                fence,
                command,
                profile,
                QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: None,
                    creature_use: None,
                    peer_use: None,
                },
            )
            .await
    };
    if committed.is_ok()
        && let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.carried_demand = None;
    }
    match committed {
        Ok(true) => {
            admission.schedule_quest_refresh(session);
            let mut result = reply(if returning {
                "You kept my infant happy. Take this doll to remember your work."
            } else {
                "Here is your infant. Use it to find out what it wants."
            });
            result.inventory_changed = true;
            result
        }
        Ok(false) => reply(if returning {
            "Bring back your own pleased infant before the festival closes."
        } else {
            "I cannot give you an infant. Check that the festival is active and you have room."
        }),
        Err(_) => NpcTalkOutcome {
            unknown: true,
            ..rejected()
        },
    }
}

pub(super) async fn resume(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    let (contact, intent) = {
        let sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        let pending = sessions
            .get(&command.game_session_id)?
            .carried_demand
            .as_ref()?;
        let (ordinal, intent) = pending.confirmation.as_ref()?;
        if *ordinal != command.command_id {
            return None;
        }
        (pending.contact.clone(), intent.clone())
    };
    Some(apply(admission, actor, command, intent, contact).await)
}

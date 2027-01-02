//! A committed source greeting may create a hostile wave and decline focus.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::quest_dialogue::Pending;
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;

pub(super) fn publish<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    outcome: &mut NpcTalkOutcome,
    callback: &RewardCallback,
) -> bool {
    let session = command.game_session_id;
    let Some(npc) = service_context::live_npc(runtime, actor, session, intent.npc_actor) else {
        return false;
    };
    if npc.key != callback.npc
        || admission.host.chat().engaged(session) != Some(npc.actor)
        || !command.item_fence.is_some_and(|fence| {
            runtime
                .bound_attacker_lease(actor, session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        })
    {
        return false;
    }
    if !admission.host.chat().end_engagement(session, npc.actor) {
        return false;
    }
    if let Some(conversation) = &mut outcome.conversation {
        conversation.open = None;
    }
    summon(admission, runtime, &npc, callback);
    true
}

/// The wave of a greeting whose commit was only confirmed after the talk had ended.
pub(super) fn recover<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    runtime: &mut ChannelRuntimeV1,
    session: GameSessionId,
    pending: &Pending,
) {
    let Some(callback) = pending.greeting.as_deref() else {
        return;
    };
    let named = pending.intent.npc_actor;
    if let Some(npc) = service_context::live_npc(runtime, pending.actor, session, named)
        && npc.key == callback.npc
    {
        if admission.host.chat().engaged(session) == Some(npc.actor) {
            admission.host.chat().end_engagement(session, npc.actor);
        }
        summon(admission, runtime, &npc, callback);
    }
}

fn summon<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    runtime: &mut ChannelRuntimeV1,
    npc: &service_context::LiveNpc,
    callback: &RewardCallback,
) {
    let at = crate::foundation::MovementLocalPosition {
        x: npc.position.x,
        y: npc.position.y,
        floor: npc.position.floor,
    };
    let guards: Vec<_> = callback
        .greeting_encounter
        .iter()
        .map(String::as_str)
        .collect();
    let _ = admission.host.spawn_quest_creatures(runtime, at, &guards);
}

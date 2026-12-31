//! Handle a refused greeting without engaging the NPC or opening a shop.
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::npc_hazard::{
    self, GreetingPenalty,
};

pub(super) fn matches<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    command: host::UseCommand,
    intent: &NpcTalkIntent,
) -> Option<&'static GreetingPenalty> {
    let session = command.game_session_id;
    let npc = service_context::npc_in_talk_range(runtime, actor, session, intent.npc_actor)?;
    if admission.host.chat().engaged(session) == Some(npc.actor)
        || admission
            .host
            .chat()
            .npc_talk()?
            .get(&npc.key)?
            .matches_greeting(&intent.text)
    {
        return None;
    }
    npc_hazard::penalty(
        &npc.key,
        &oteryn_gameplay_npc::greeting::words(&intent.text),
    )
}

pub(super) async fn apply<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: host::UseCommand,
    intent: &NpcTalkIntent,
) -> NpcTalkOutcome {
    let session = command.game_session_id;
    let (runtime, mut states) =
        host::lock_runtime_and_spell_states(&admission.runtime, admission.host.spell_states())
            .await;
    let Some(rule) = matches(admission, &runtime, actor, command, intent) else {
        return refused_talk();
    };
    let Some(fence) = command.item_fence else {
        return refused_talk();
    };
    if fence.game_session_id != session
        || !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || !rule.apply(
            &runtime,
            &mut states,
            actor,
            session,
            command.command_id,
            admission.host.owner_now().get(),
        )
    {
        return refused_talk();
    }
    let name = admission
        .host
        .chat()
        .speaker_name(session)
        .unwrap_or_default();
    NpcTalkOutcome {
        conversation: Some(NpcConversation {
            open: None,
            lines: vec![oteryn_gameplay_npc::quest_greetings::render_player_name(
                &rule.reply,
                &name,
            )],
        }),
        ..NpcTalkOutcome::only(NpcIntentDisposition::Ok)
    }
}

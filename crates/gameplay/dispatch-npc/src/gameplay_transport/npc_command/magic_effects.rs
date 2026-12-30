//! Publish a committed NPC receipt through the ordinary scoped presentation journal.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use oteryn_gameplay_quests::quest::npc_magic::{Cue, Target};

pub(super) fn publish<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    context: &(u64, u64, String),
    cues: &[Cue],
) {
    if cues.is_empty()
        || admission
            .host
            .npc_conversations()
            .current_npc(
                admission.host.chat(),
                runtime,
                actor,
                command.game_session_id,
                intent,
            )
            .as_ref()
            != Some(context)
    {
        return;
    }
    let Some(fence) = command.item_fence else {
        return;
    };
    if !runtime
        .bound_attacker_lease(actor, command.game_session_id)
        .is_ok_and(|lease| {
            lease.character_id().as_bytes() == fence.character_id.as_bytes()
                && lease.generation() == fence.character_lease_generation
        })
    {
        return;
    }
    let Some(player) = service_context::speaker_position(runtime, actor, command.game_session_id)
    else {
        return;
    };
    let Some(npc) =
        service_context::live_npc(runtime, actor, command.game_session_id, intent.npc_actor)
    else {
        return;
    };
    // A visual is best effort after the durable receipt; it cannot refuse a committed payment.
    // Never hold the runtime guard across a second lock's await.
    let Ok(mut states) = admission.host.spell_states().try_lock() else {
        return;
    };
    if states.is_dead(actor) {
        return;
    }
    states.apply_quest_damage(
        runtime,
        actor,
        command.game_session_id,
        command.command_id,
        cues,
        admission.host.owner_now().get(),
    );
    for cue in cues {
        let Some(effect) = cue.effect_id() else {
            continue;
        };
        let at = match cue.target {
            Target::Player => player,
            Target::Npc => npc.position,
            // A conversation drives no creature out; the row validator refuses such a cue.
            Target::Creature => continue,
        };
        let position = crate::foundation::MovementLocalPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        if runtime
            .house_actor_state(actor, command.game_session_id)
            .is_ok()
        {
            states.publish_house_decoration_visuals(
                runtime,
                actor,
                command.game_session_id,
                position,
                &[effect],
            );
        } else {
            states
                .sounds
                .record_item_effect(runtime, actor, position, effect, false);
        }
    }
}

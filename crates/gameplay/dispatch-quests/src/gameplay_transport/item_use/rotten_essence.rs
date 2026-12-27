//! Crystal rottenEssences.lua:1-28, composed through the existing Quest cursor.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ItemUseGate;

pub fn gate<'a>(
    states: &'a mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> &'a mut ItemUseGate {
    states.item_uses.0.retain(|(actor, session, _)| {
        runtime.player_control_facts(*actor, *session).is_ok()
            || runtime.house_player_control_facts(*actor, *session).is_ok()
    });
    if let Some(index) = states
        .item_uses
        .0
        .iter()
        .position(|(a, s, _)| *a == actor && *s == session)
    {
        return &mut states.item_uses.0[index].2;
    }
    let index = states.item_uses.0.len();
    states
        .item_uses
        .0
        .push((actor, session, ItemUseGate::default()));
    &mut states.item_uses.0[index].2
}

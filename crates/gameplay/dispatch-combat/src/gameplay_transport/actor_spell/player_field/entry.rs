//! Initial field damage stages against a captured physical predecessor. The
//! Channel can run other owners while SQL qualifies and records the candidate.

use crate::durability::spell_items_abi::DurableFieldOrigin;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementLocalPosition,
    pub level: u32,
    pub eligible: bool,
}

pub fn source_for(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    origin: &DurableFieldOrigin,
) -> Option<Source> {
    let (actor, session, state) = states.actors.iter().find(|(actor, session, _)| {
        actor.placement_identity() == origin.actor_placement_digest
            && *session.as_bytes() == origin.game_session_id
            && !states.is_dead(*actor)
            && runtime
                .player_control_facts(*actor, *session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    })?;
    Some(Source {
        actor: *actor,
        session: *session,
        position: runtime.read_actor_position(*actor).ok()?.position(),
        level: state.character_facts().level,
        eligible: !runtime.is_tibiadrome(*actor)
            && !runtime
                .actor_staff_visibility(*actor)
                .is_ok_and(|facts| facts.0),
    })
}

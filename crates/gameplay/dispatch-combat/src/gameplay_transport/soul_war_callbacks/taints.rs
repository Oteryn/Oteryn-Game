//! Current Quest DATA for the source callbacks; no independent HP or taint state.

use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{QualifiedNativeEntryRoom, QualifiedPublishedWorldContext};
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::qualifies_source;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::{
    CurrentTaints, Geometry, binding,
};

// Physical DATA only: the caller still proves the source geometry and each
// canonical current Character in the independently owned SQL transaction.
#[allow(clippy::result_unit_err)]
pub fn source_player_census(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
) -> Result<Vec<(ExactActorRef, GameSessionId)>, ()> {
    Ok(runtime
        .positioned_melee_player_census()
        .map_err(|_| ())?
        .into_iter()
        .filter(|(actor, _, session)| {
            !states.is_dead(*actor) && runtime.player_control_facts(*actor, *session).is_ok()
        })
        .map(|(actor, _, session)| (actor, session))
        .collect())
}

pub fn current_context(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    published: Option<&QualifiedPublishedWorldContext>,
) -> CurrentTaints {
    let mut next = CurrentTaints::for_room(runtime, room);
    if next.context.is_none()
        && let Some(proof) = published.filter(|proof| proof.matches(room, runtime.content_pin()))
    {
        next.context = Some((binding(runtime), Geometry::World(proof.source_frame())));
    }
    next
}

#[allow(clippy::result_unit_err)]
pub fn players_inside(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    current: &CurrentTaints,
) -> Result<Vec<(ExactActorRef, GameSessionId)>, ()> {
    Ok(source_player_census(runtime, states)?
        .into_iter()
        .filter(|(actor, _)| {
            runtime.read_actor_position(*actor).is_ok_and(|position| {
                current
                    .context
                    .is_some_and(|(_, geometry)| geometry.contains(position.position()))
            })
        })
        .collect())
}

/// The players whose taints the next [`refresh`] of this room reads.
#[allow(clippy::result_unit_err)]
pub fn taint_readers(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    published: Option<&QualifiedPublishedWorldContext>,
) -> Result<Vec<(ExactActorRef, GameSessionId)>, ()> {
    let current = current_context(runtime, room, published);
    if current.context.is_none() || !qualifies_source(runtime, native) {
        return Ok(Vec::new());
    }
    players_inside(runtime, states, &current)
}

#[allow(
    clippy::too_many_arguments,
    reason = "one source turn borrows current authority, native map and published World proof"
)]
pub async fn refresh(
    root: &DurabilityRoot,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    now: u64,
    published: Option<&QualifiedPublishedWorldContext>,
) -> Result<(), ()> {
    let mut next = current_context(runtime, room, published);
    if next.context.is_none() {
        states.soul_war_callbacks.taints = next;
        return Ok(());
    }
    if !qualifies_source(runtime, native) {
        // No source rule was qualified: leave ordinary combat independent of
        // this optional context. A qualified encounter with lost authority
        // instead retains its geometry and refuses only its source hit below.
        next.context = None;
        states.soul_war_callbacks.taints = next;
        return Ok(());
    }
    let actors = players_inside(runtime, states, &next)?;
    let Some(players) = map.current_soul_war_taints(root, runtime, &actors).await else {
        states.soul_war_callbacks.taints = next;
        return Ok(());
    };
    next.observed_at = Some(now);
    next.players = players;
    if let Some((_, geometry)) = next.context {
        crate::gameplay_transport::soul_war_callbacks::player_source::publish_reflection_sources(
            runtime,
            states,
            geometry,
            &next.players,
            now,
        )?;
    }
    states.soul_war_callbacks.taints = next;
    Ok(())
}

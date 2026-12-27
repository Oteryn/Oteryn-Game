//! Current Quest DATA for the source callbacks; no independent HP or taint state.
use super::*;
use crate::content::QualifiedPublishedWorldContext;
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
use crate::durability::DurabilityRoot;
#[cfg(test)]
use crate::foundation::GameSessionId;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::third_policy;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Binding;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::CurrentTaints;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::{
    Geometry, binding, boss_room,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_callbacks::taints::{current_context, players_inside};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_callbacks::taints::{source_player_census, taint_readers};

#[allow(
    clippy::too_many_arguments,
    reason = "one source turn borrows current authority, native map and published World proof"
)]
pub(in crate::gameplay_transport) async fn refresh(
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
        super::player_source::publish_reflection_sources(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "taints_retained_tests.rs"]
mod retained_tests;

//! Grave Danger boss mechanics on the source boss lever (Crystal grave_danger scripts).
#[cfg(test)]
#[allow(unused_imports)]
use super::stage::Cue;
use super::*;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::world_callbacks::GraveDanger;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::{FREE, Feedback, boss_health, opposed_pairs};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::{Grave, Hit, mix};

/// Item use by a fight participant beside a relic of the active phase. `None` leaves the
/// use to the ordinary world callbacks.
pub(in crate::gameplay_transport) async fn use_relic(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    map: &BundleMap,
    pos: TilePos,
    placement_key: u64,
) -> Option<()> {
    let at = Position {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    let tile = super::opposed_forces::local(at);
    let appearance =
        crate::gameplay_transport::paced_movement::special_movement::tile_entries(map, tile)?
            .entries
            .into_iter()
            .find(|(key, _)| *key == placement_key)?
            .1
            .appearance_id;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let position = runtime.read_actor_position(actor).ok()?.position();
    if states.is_dead(actor)
        || position.floor != tile.floor
        || position.x.abs_diff(tile.x) > 1
        || position.y.abs_diff(tile.y) > 1
    {
        return None;
    }
    let (key, cues, feedback) = states.encounter_phases.grave_use(
        &runtime,
        (actor, session),
        at,
        appearance,
        owner.owner_now().get(),
    )?;
    super::stage::publish_map(map, &runtime, key, cues);
    for (session, message) in feedback {
        owner.states.chat.push_quest_feedback(session, message);
    }
    Some(())
}

/// Apply the player damage queued by the last tick, outside the registry lock.
pub(super) fn dispatch_hits(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    now: SemanticTimeMicros,
) {
    let Ok(mut registry) = states.encounter_phases.active.lock() else {
        return;
    };
    let hits: Vec<Hit> = registry
        .iter_mut()
        .filter_map(|phase| match &mut phase.fight {
            Fight::BossRoom(fight) => Some(std::mem::take(&mut fight.hits)),
            Fight::GraveDanger(fight) => Some(std::mem::take(&mut fight.hits)),
            _ => None,
        })
        .flatten()
        .collect();
    drop(registry);
    for hit in hits {
        if states.is_dead(hit.actor)
            || states.has_pending_spell_commit(hit.actor, hit.session)
            || runtime.assert_actor_spell_unreserved(hit.actor).is_err()
        {
            continue;
        }
        let _ = states.apply_typed_attack_damage_from(
            runtime,
            hit.actor,
            hit.session,
            hit.amount,
            hit.kind,
            &hit.occurrence,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
        );
    }
}

#[cfg(test)]
#[path = "grave_danger_tests.rs"]
mod tests;

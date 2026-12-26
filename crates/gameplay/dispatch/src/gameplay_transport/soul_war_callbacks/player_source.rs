//! One private current-caster DATA snapshot in an existing real command read.
use super::*;
use oteryn_gameplay_entities::carrier::soul_war_player_source::{
    SoulWarPlayerSourceFacts, SoulWarPlayerSourceOrigin,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::soul_war_callbacks::player_source::{
    PlayerSourceSnapshot, realm,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::soul_war_callbacks::player_source::{plan_command_source, publish_auto_source, publish_command_source, publish_condition_sources, publish_condition_sources_from_facts};

/// Reuse the same current Quest read that prepared this native monster pass.
/// The proof grants only caster DATA; reflection retains its independent stream
/// identity and never borrows a player command or changes the physical caster.
pub(super) fn publish_reflection_sources(
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    geometry: taints::Geometry,
    players: &[crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts],
    now: u64,
) -> Result<(), ()> {
    let mut by_actor = std::collections::BTreeMap::new();
    for fact in players {
        if by_actor
            .insert(fact.actor.placement_identity(), fact)
            .is_some()
        {
            return Err(());
        }
    }
    for (actor, session) in taints::source_player_census(runtime, states)? {
        let position = runtime
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position();
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(|_| ())?;
        let realm = realm(Some(geometry), position);
        let taints = if realm.is_some() {
            let Some(fact) = by_actor.get(&actor.placement_identity()).filter(|fact| {
                fact.actor == actor
                    && fact.session == session
                    && &fact.character == lease.character_id().as_bytes()
            }) else {
                continue;
            };
            fact.count_at_use()
        } else {
            0
        };
        let state = states.get(runtime, actor, session).ok_or(())?;
        let proof = PlayerSourceSnapshot {
            binding: taints::binding(runtime),
            client: runtime.content_pin().client_artifact_digest(),
            actor,
            session,
            character: *lease.character_id().as_bytes(),
            lease: lease.generation(),
            command: None,
            now,
            position,
            facts: SoulWarPlayerSourceFacts {
                vocation: state.facts.vocation,
                taints,
                realm,
                before_revision: state.revision(),
                origin: SoulWarPlayerSourceOrigin::Reflection,
            },
        };
        runtime
            .install_current_soul_war_player_source(actor, session, None, now, &proof)
            .map_err(|_| ())?;
    }
    Ok(())
}

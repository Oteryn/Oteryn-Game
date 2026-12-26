//! Personal native goals share the retained lethal queue and exact principal fence.
use super::*;
use oteryn_gameplay_quests::quest::native_kill_goals as goals;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::native_goals::Recipient;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::native_goals::session;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::native_goals::requests;

pub(super) fn active(tracks: &std::collections::BTreeMap<String, i64>) -> Vec<String> {
    goals::load()
        .map(|goals| {
            goals
                .iter()
                .filter(|g| g.active(tracks))
                .map(|g| g.key.clone())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn tracks_creature(creature: &str) -> bool {
    goals::load().is_ok_and(|goals| {
        goals
            .iter()
            .any(|g| g.origins.iter().any(|p| p.creature == creature))
    })
}

pub(super) fn freeze(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    present: bool,
    snapshots: &[TaskSnapshot],
) -> Option<Recipient> {
    if !present {
        return None;
    }
    let principal = entry.facts.principal;
    let snapshot = snapshots.iter().find(|s| {
        s.actor == principal.actor
            && s.session == principal.session
            && &s.character == principal.character.as_bytes()
            && s.lease_generation == principal.lease_generation
            && s.observed_revision > 0
            && !s.active_goals.is_empty()
    })?;
    let origin = runtime.creature_death_spawn_cell(entry.target)?;
    let actions: Vec<_> = goals::load()
        .ok()?
        .iter()
        .filter(|g| {
            snapshot.active_goals.contains(&g.key)
                && g.matches(&entry.creature, origin.x, origin.y, origin.floor)
        })
        .map(|g| g.key.clone())
        .collect();
    if actions.is_empty() {
        return None;
    }
    let character = crate::domain::CharacterId::from_bytes(snapshot.character).ok()?;
    let source =
        crate::durability::quest_state::kill_objectives::NativeObjectiveDeath::capture_goal(
            runtime,
            entry.target,
            character,
            snapshot.observed_revision,
        )?;
    Some(Recipient {
        actor: snapshot.actor,
        session: snapshot.session,
        character: snapshot.character,
        lease_generation: snapshot.lease_generation,
        goals: actions,
        source,
    })
}

//! Freeze personal objective eligibility on the lethal turn; drain on the existing kill queue.

use crate::durability::quest_state::kill_objectives::NativeObjectiveDeath;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    KillSettlementQueue, PendingKillSettlement,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kill_objectives::{
    CapturedObjective, Snapshot,
};
use oteryn_gameplay_quests::quest::{death_objectives, kill_objectives as rules};
use std::sync::Arc;

pub fn capture(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    states: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    >,
    entry: &mut PendingKillSettlement,
) {
    let Ok(mut cache) = queue.3.lock() else {
        return;
    };
    cache
        .deaths
        .retain(|(target, _, _)| runtime.retains_corpse_projection(*target));
    if let Some((_, _, original)) = cache
        .deaths
        .iter()
        .find(|(_, occurrence, _)| *occurrence == entry.facts.occurrence)
    {
        entry.objectives = Some(Arc::clone(original));
        return;
    }
    let principal = entry.facts.principal;
    let mut captured = Vec::new();
    if entry.facts.top_damage_character == principal.character {
        for snapshot in &cache.sessions {
            if snapshot.session != principal.session
                || snapshot.actor != principal.actor
                || snapshot.character != *principal.character.as_bytes()
                || snapshot.lease != principal.lease_generation
                || !runtime
                    .bound_attacker_lease(snapshot.actor, snapshot.session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == &snapshot.character
                            && lease.generation() == snapshot.lease
                    })
            {
                continue;
            }
            let at = entry.facts.corpse;
            for rule in rules::OBJECTIVES {
                if rule.creature != entry.creature
                    || snapshot.phases.get(rule.phase_track).copied() != Some(rule.phase_before)
                    || !rule.contains(at.x, at.y, at.floor)
                {
                    continue;
                }
                let Ok(character) = crate::domain::CharacterId::from_bytes(snapshot.character)
                else {
                    continue;
                };
                if let Some(source) = NativeObjectiveDeath::capture(
                    runtime,
                    entry.target,
                    character,
                    snapshot.revision,
                    rule.phase_before,
                ) {
                    captured.push(CapturedObjective {
                        snapshot: snapshot.clone(),
                        transition: rule.transition,
                        source,
                    });
                }
            }
        }
    }
    if let Some(rule) = oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature) {
        let Ok(census) = runtime.positioned_player_census() else {
            return;
        };
        // Eligibility is physical damage plus the bound lease, never a quest-cache read.
        for (actor, _, session) in census {
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                continue;
            };
            let snapshot = Snapshot {
                actor,
                session,
                character: *lease.character_id().as_bytes(),
                lease: lease.generation(),
                revision: 0,
                phases: Default::default(),
                grave_objectives: Vec::new(),
            };
            if let Some(source) =
                NativeObjectiveDeath::capture_overlord(runtime, entry.target, actor, session)
            {
                captured.push(CapturedObjective {
                    snapshot,
                    transition: &rule.transition,
                    source,
                });
            }
        }
    }
    let zelos_party = states.and_then(|states| {
        states
            .encounter_phases
            .zelos_participants(runtime, entry.target)
    });
    capture_grave_objectives(
        runtime,
        entry,
        &cache.sessions,
        zelos_party.as_deref(),
        &mut captured,
    );
    let captured = Arc::new(captured);
    cache
        .deaths
        .push((entry.target, entry.facts.occurrence, Arc::clone(&captured)));
    entry.objectives = Some(captured);
}

/// The donor dispatches Grave Danger from the living encounter's physical
/// damage map. Session, stage and boss-room eligibility are frozen at death.
pub fn capture_grave_objectives(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    sessions: &[Snapshot],
    party: Option<&[(ExactActorRef, GameSessionId)]>,
    captured: &mut Vec<CapturedObjective>,
) {
    let at = entry.facts.corpse;
    let Ok(objectives) = death_objectives::load() else {
        return;
    };
    let Some(rule) = objectives.iter().find(|rule| {
        death_objectives::is_grave_boss(&rule.key)
            && rule.matches(&entry.creature, at.x, at.y, at.floor)
    }) else {
        return;
    };
    for snapshot in sessions {
        // The Grave Danger knight hook owns contributor credit. Scarlett
        // keeps her separate Cobra objective's principal eligibility.
        if rule.creature == "oteryn:creature.scarlett_etzel"
            && snapshot.actor != entry.facts.principal.actor
        {
            continue;
        }
        if party.is_none_or(|party| party.contains(&(snapshot.actor, snapshot.session)))
            && snapshot.grave_objectives.contains(&rule.key.as_str())
            && let Some(source) = NativeObjectiveDeath::capture_grave_boss(
                runtime,
                entry.target,
                snapshot.actor,
                snapshot.session,
                snapshot.revision,
            )
        {
            captured.push(CapturedObjective {
                snapshot: snapshot.clone(),
                transition: &rule.key,
                source,
            });
        }
    }
}

/// Additional quest-only recipients do not become XP or loot members.
pub fn boss_objective_recipients(
    entry: &PendingKillSettlement,
) -> Vec<(crate::domain::CharacterId, GameSessionId, u64)> {
    entry
        .objectives
        .iter()
        .flat_map(|items| items.iter())
        .filter(|item| is_boss_objective(entry, item))
        .filter_map(|item| {
            crate::domain::CharacterId::from_bytes(item.snapshot.character)
                .ok()
                .map(|character| (character, item.snapshot.session, item.snapshot.lease))
        })
        .collect()
}

pub fn is_boss_objective(entry: &PendingKillSettlement, item: &CapturedObjective) -> bool {
    death_objectives::is_grave_boss(item.transition)
        || oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
}

pub fn has_grave_boss_credit(entry: &PendingKillSettlement) -> bool {
    entry.objectives.as_ref().is_some_and(|items| {
        items
            .iter()
            .any(|item| death_objectives::is_grave_boss(item.transition))
    })
}

/// Publish only after the enclosing XP/Quest transaction commits, while the
/// lethal owner still holds runtime/attack guards. A replay cannot regress it.
pub fn publish(
    queue: &KillSettlementQueue,
    committed: &[crate::durability::quest_state::CommittedQuestTransition],
) {
    let Ok(mut cache) = queue.3.lock() else {
        return;
    };
    for receipt in committed {
        for snapshot in &mut cache.sessions {
            let revision = receipt.committed_character_revision.get();
            if snapshot.character != *receipt.character_id.as_bytes()
                || revision < snapshot.revision
            {
                continue;
            }
            for change in &receipt.changes {
                if let Some(value) = snapshot.phases.get_mut(&change.track) {
                    *value = change.after;
                }
            }
            snapshot.revision = revision;
        }
    }
}

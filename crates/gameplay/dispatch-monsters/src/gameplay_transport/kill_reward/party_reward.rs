//! Snapshot only this room's admitted actors, preserving their actual contribution.
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    actor_spell::ChannelSpellStates,
    encounter_phases::Fight,
    kill_reward::boss_reward_contribution::{FrozenBossDeath, FrozenBossParticipant},
};
use oteryn_gameplay_encounter_rules::boss::{RewardParticipation, party_reward::for_boss};

pub(super) fn capture(
    runtime: &ChannelRuntimeV1,
    states: Option<&ChannelSpellStates>,
    target: ExactActorRef,
    creature: &str,
    death: &mut FrozenBossDeath,
) -> bool {
    let Some(policy) = for_boss(creature) else {
        return true;
    };
    let Some(states) = states else { return false };
    let Ok(active) = states.encounter_phases.active.lock() else {
        return false;
    };
    let Some(fight) = active.iter().find_map(|phase| match &phase.fight {
        Fight::BossRoom(room) if room.is_terminal(target) => Some(room),
        _ => None,
    }) else {
        return false;
    };
    if fight.players.is_empty() || fight.players.len() > policy.maximum_players {
        return false;
    }
    let mut roster = Vec::with_capacity(fight.players.len());
    for &(actor, session) in &fight.players {
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            continue;
        };
        let character = lease.character_id();
        let contribution = death
            .participants
            .iter()
            .find(|p| {
                p.character == character
                    && p.session == session
                    && p.lease_generation == lease.generation()
            })
            .map_or(
                RewardParticipation {
                    damage_dealt: 0,
                    damage_received: 0,
                    healing_others: 0,
                },
                |p| p.contribution,
            );
        roster.push(FrozenBossParticipant {
            character,
            session,
            lease_generation: lease.generation(),
            contribution,
        });
    }
    if roster.is_empty() {
        return false;
    }
    roster.sort_by_key(|p| p.character);
    death.participants = roster;
    true
}

use super::boss_reward_settlement::{PlanError, append_reward_stacks};
use crate::combat::LootTableEntry;
use crate::domain::item_definition::ItemDefinitionFacts;
use crate::durability::boss_encounter::reward_chest::BossRewardItem;
use crate::durability::item_mint::TypedDefinitionRef;
use oteryn_gameplay_encounter_rules::boss::{
    reward_chest::FrozenBossContribution, reward_eligibility_for_boss,
};

pub(super) struct Drop {
    item: TypedDefinitionRef,
    ordinary: Vec<bool>,
}

impl Drop {
    pub(super) fn prepare(
        key: &str,
        census: &[FrozenBossContribution],
        entries: &[LootTableEntry],
    ) -> Result<Option<Self>, PlanError> {
        let Some(policy) = for_boss(key) else {
            return Ok(None);
        };
        if census.is_empty() || census.len() > policy.maximum_players {
            return Err(PlanError::InvalidCensus);
        }
        let source = entries
            .iter()
            .find(|e| {
                e.item.production_key == policy.item
                    && e.min_count == 1
                    && e.max_count == 1
                    && e.probability_ppm == Some(1_000_000)
                    && e.details.children.is_empty()
            })
            .ok_or(PlanError::ContentUnavailable)?;
        Ok(Some(Self {
            item: TypedDefinitionRef {
                family: source.item.family.clone(),
                production_key: source.item.production_key.clone(),
                revision_ref: source.item.revision_ref.clone(),
            },
            ordinary: reward_eligibility_for_boss(
                key,
                &census.iter().map(|c| c.contribution).collect::<Vec<_>>(),
            ),
        }))
    }
    pub(super) fn apply(
        &self,
        index: usize,
        items: &mut Vec<BossRewardItem>,
        facts: &impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
    ) -> Result<(), PlanError> {
        if !self.ordinary[index] {
            items.clear();
        }
        if !items.iter().any(|item| item.definition == self.item) {
            append_reward_stacks(items, (self.item.clone(), 1), None, facts)?;
        }
        Ok(())
    }
}

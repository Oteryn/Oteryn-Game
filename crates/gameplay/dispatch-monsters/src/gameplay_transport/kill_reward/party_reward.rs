//! Snapshot only this room's admitted actors, preserving their actual contribution.
use crate::foundation::{ChannelRuntimeV1, CharacterId, ExactActorRef, GameSessionId};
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
    let mut roster = roster(
        fight.players.iter().map(|&(actor, session)| {
            let lease = runtime.bound_attacker_lease(actor, session).ok();
            (session, lease.map(|l| (l.character_id(), l.generation())))
        }),
        &death.participants,
    );
    if roster.is_empty() {
        return false;
    }
    roster.sort_by_key(|p| p.character);
    death.participants = roster;
    true
}

/// A fighter who left before the kill has no lease any more. The damage frozen with the
/// death still entitles that fighter; one who dealt nothing and left gets nothing.
fn roster(
    players: impl Iterator<Item = (GameSessionId, Option<(CharacterId, u64)>)>,
    frozen: &[FrozenBossParticipant],
) -> Vec<FrozenBossParticipant> {
    let mut roster = Vec::<FrozenBossParticipant>::new();
    for (session, present) in players {
        let earned = frozen.iter().find(|p| {
            p.session == session
                && present.is_none_or(|lease| lease == (p.character, p.lease_generation))
        });
        let entry = match (earned, present) {
            (Some(earned), _) => earned.clone(),
            (None, Some((character, lease_generation))) => FrozenBossParticipant {
                character,
                session,
                lease_generation,
                contribution: RewardParticipation {
                    damage_dealt: 0,
                    damage_received: 0,
                    healing_others: 0,
                },
            },
            (None, None) => continue,
        };
        if roster.iter().all(|p| p.character != entry.character) {
            roster.push(entry);
        }
    }
    roster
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fighter_who_left_before_the_kill_keeps_the_earned_place()
    -> Result<(), Box<dyn std::error::Error>> {
        let uuid = |last: u8| {
            let mut id = [0; 16];
            (id[0], id[6], id[8], id[15]) = (1, 0x70, 0x80, last);
            id
        };
        let session = |last| GameSessionId::from_bytes(uuid(last)).map_err(|e| format!("{e:?}"));
        let character = |last| CharacterId::from_bytes(uuid(last)).map_err(|e| format!("{e:?}"));
        let fighter = |c, s, damage_dealt| -> Result<_, String> {
            Ok(FrozenBossParticipant {
                character: character(c)?,
                session: session(s)?,
                lease_generation: 1,
                contribution: RewardParticipation {
                    damage_dealt,
                    damage_received: 0,
                    healing_others: 0,
                },
            })
        };
        // 1 fights on, 2 dealt damage and left, 3 only watches, 4 left without a hit.
        let frozen = [fighter(1, 11, 500)?, fighter(2, 12, 900)?];
        let players = [
            (session(11)?, Some((character(1)?, 1))),
            (session(12)?, None),
            (session(13)?, Some((character(3)?, 1))),
            (session(14)?, None),
        ];
        assert_eq!(
            roster(players.into_iter(), &frozen),
            [frozen[0].clone(), frozen[1].clone(), fighter(3, 13, 0)?]
        );
        Ok(())
    }
}

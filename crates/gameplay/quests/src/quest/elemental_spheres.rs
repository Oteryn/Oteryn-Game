//! Source-bound item arrivals at the Elemental Spheres Overlord altars.

use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::Position;
use serde::Deserialize;
use std::collections::BTreeSet;

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/elemental-spheres.json",
    pub QUEST: str = quest,
);

#[derive(Clone, Copy, Debug)]
pub struct SummonRule {
    pub key: &'static str,
    pub altar: &'static str,
    pub corpse: &'static str,
    pub charged: &'static str,
    pub creature: &'static str,
    pub spawn: Position,
    pub positions: [Position; 8],
}

/// The entry row of one altar, which `rules` and `elemental_arrival::recipes` both read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Altar {
    #[serde(deserialize_with = "leaked")]
    pub(super) key: Key,
    pub(super) altar: u16,
    pub(super) corpse: u16,
    pub(super) charged: u16,
    #[serde(deserialize_with = "leaked")]
    pub(super) creature: Key,
    pub(super) spawn: Position,
    pub(super) positions: [Position; 8],
}

/// A proposal from the current Channel map owner, never a custody permission.
/// The arrival transaction must fence the readset and lock the shared boss latch.
#[derive(Clone, Debug)]
pub struct ArrivalPlan {
    pub rule: &'static SummonRule,
    pub entries: Vec<(u64, u64)>,
}

// Crystal 201189f871d23597b82caf88fd611454a2ddefb8:
// data-global/scripts/quests/elemental_spheres/movements_summon_overlord.lua:1-122.
pub fn rules() -> &'static [SummonRule] {
    &mechanic_tables::get().altar_rules
}

/// Read every source charged cell only for the matching arrival. Additional
/// scenery is allowed, as in Tile:getItemById; no charged object is consumed.
pub fn plan_arrival(
    altar: &str,
    arrived: &str,
    boss_active: bool,
    mut read: impl FnMut(Position, &str) -> Option<(u64, u64)>,
) -> Option<ArrivalPlan> {
    if boss_active {
        return None;
    }
    let rule = rules()
        .iter()
        .find(|rule| rule.altar == altar && rule.corpse == arrived)?;
    let mut identities = BTreeSet::new();
    let mut entries = Vec::with_capacity(rule.positions.len());
    for position in rule.positions {
        let (key, revision) = read(position, rule.charged)?;
        if key == 0 || revision == u64::MAX || !identities.insert(key) {
            return None;
        }
        entries.push((key, revision));
    }
    Some(ArrivalPlan { rule, entries })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m49_elemental_arrival_requires_the_corpse_and_all_eight_charged_cells()
    -> Result<(), &'static str> {
        let rule = rules()
            .iter()
            .find(|r| r.altar == "oteryn:item.tibia.i7738")
            .ok_or("energy altar")?;
        let mut seen = Vec::new();
        let plan = plan_arrival(rule.altar, rule.corpse, false, |position, item| {
            seen.push((position, item.to_owned()));
            Some((u64::try_from(seen.len()).ok()?, 0))
        })
        .ok_or("complete source readset")?;
        assert_eq!(seen.len(), 8);
        assert_eq!(plan.entries.len(), 8);
        assert_eq!(plan.rule.creature, "oteryn:creature.energy_overlord");
        assert_eq!(
            plan.rule.spawn,
            Position {
                x: 33095,
                y: 32194,
                floor: -13
            }
        );
        assert!(
            plan_arrival(rule.altar, "oteryn:item.tibia.i8141", false, |_, _| Some((
                1, 0
            )))
            .is_none()
        );
        assert!(plan_arrival(rule.altar, rule.corpse, true, |_, _| Some((1, 0))).is_none());
        for missing in rule.positions {
            let mut ordinal = 0;
            assert!(
                plan_arrival(rule.altar, rule.corpse, false, |position, _| {
                    ordinal += 1;
                    (position != missing).then_some((ordinal, 0))
                })
                .is_none()
            );
        }
        assert!(plan_arrival(rule.altar, rule.corpse, false, |_, _| Some((1, 0))).is_none());
        Ok(())
    }
}

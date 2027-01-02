//! Prepare guaranteed gear after ordinary loot transforms; MINT consumes the arm atomically.
#[cfg(test)]
#[allow(unused_imports)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::loot_data::{LootDefinitionRef, LootTableDefinition};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_corruptor::guaranteed_entry;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_gameplay_items::loot_plan::{LootPlanDeathKey, plan_creature_loot};

    #[test]
    fn newhaven_corruptor_guarantee_survives_low_factor_and_keeps_independent_ordinary_drop()
    -> Result<(), String> {
        let item = LootDefinitionRef::new("Item", "oteryn:item.tibia.i3359", "definition-r1");
        let reference = LootDefinitionRef::new(
            "Loot",
            "oteryn:loot.creature.the_corruptor",
            "definition-r1",
        );
        let mut ordinary = guaranteed_entry(item.clone());
        ordinary.details.rated_probability_ppm = None;
        // One ppm below certainty: a full chance takes no factor and never misses.
        ordinary.probability_ppm = Some(999_999);
        let fixed = LootTableDefinition {
            algorithm: crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![ordinary.clone(), guaranteed_entry(item)],
        };
        let legacy = LootTableDefinition {
            algorithm: fixed.algorithm,
            entries: vec![ordinary.clone(), ordinary],
        };
        let mut low_factor_witness = None;
        let mut ordinary_witness = false;
        for generation in 1..=4096 {
            let death = LootPlanDeathKey::new([1; 16], [2; 16], 1, 2, generation);
            let old =
                plan_creature_loot(death, &reference, &legacy).map_err(|e| format!("{e:?}"))?;
            let new =
                plan_creature_loot(death, &reference, &fixed).map_err(|e| format!("{e:?}"))?;
            assert_eq!(
                new.entries.iter().filter(|e| e.draw_ordinal == 1).count(),
                1
            );
            if !old.entries.iter().any(|e| e.draw_ordinal == 1) {
                low_factor_witness = Some(generation);
            }
            if old.entries.iter().any(|e| e.draw_ordinal == 0) {
                ordinary_witness = true;
                assert_eq!(
                    new.entries.len(),
                    2,
                    "ordinary and special drops have distinct causes"
                );
            }
        }
        assert!(
            low_factor_witness.is_some(),
            "exercise a near-certain entry rejected by low factor/high draw"
        );
        assert!(ordinary_witness);
        Ok(())
    }
}

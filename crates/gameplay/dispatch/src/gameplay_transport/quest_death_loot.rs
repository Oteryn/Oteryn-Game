//! Authored conditional drops borrow the captured Quest objective and existing corpse MINT.
use super::kill_reward::PendingKillSettlement;
use crate::combat::{LootDefinitionRef, LootTableDefinition};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_death_loot::capture;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_death_loot::selected;

/// The tail appended by capture has explicit provenance. An unrelated callback that
/// selected the very same Item keeps its original chance and source ordinal.
pub(super) fn append(table: &mut LootTableDefinition, entry: &PendingKillSettlement) {
    append_with_guaranteed_tail(table, &entry.callback_loot, selected(entry).len());
}

fn append_with_guaranteed_tail(
    table: &mut LootTableDefinition,
    items: &[LootDefinitionRef],
    guaranteed: usize,
) {
    let first = table.entries.len();
    super::echo_warden::drops::append_callback_loot(table, items);
    if guaranteed > items.len() {
        return;
    }
    for entry in &mut table.entries[first + items.len() - guaranteed..] {
        // The ordinary planner applies a 95..105% factor below a full chance.
        // Reuse the tutorial guarantee's admitted 2M rated probability.
        entry.details.rated_probability_ppm = Some(2_000_000);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::combat::{LootSelectionAlgorithm, LootTableEntry};
    use oteryn_gameplay_items::loot_plan::{LootPlanDeathKey, plan_creature_loot};

    #[test]
    fn conditional_guarantee_keeps_ordinary_rolls_and_survives_low_chance_factor()
    -> Result<(), String> {
        let rag = LootDefinitionRef::new("Item", "oteryn:item.tibia.i24415", "definition-r1");
        let coin = LootDefinitionRef::new("Item", "oteryn:item.tibia.i3031", "definition-r1");
        let original = LootTableEntry {
            item: rag.clone(),
            min_count: 1,
            max_count: 1,
            // One ppm below certainty: a full chance takes no factor and never misses.
            probability_ppm: Some(999_999),
            details: Default::default(),
        };
        let mut table = LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![original.clone()],
        };
        append_with_guaranteed_tail(&mut table, &[coin, rag.clone(), rag], 1);
        assert_eq!(
            table.entries[0], original,
            "ordinary rag entry is unchanged"
        );
        assert_eq!(
            table.entries[1].details.rated_probability_ppm, None,
            "unrelated callback stays unchanged"
        );
        assert_eq!(
            table.entries[2].details.rated_probability_ppm, None,
            "same-Item unrelated callback stays unchanged"
        );
        let reference =
            LootDefinitionRef::new("Loot", "oteryn:loot.creature.wolf", "definition-r1");
        let mut low_factor_witness = false;
        for generation in 1..=4096 {
            let plan = plan_creature_loot(
                LootPlanDeathKey::new([1; 16], [2; 16], 1, 2, generation),
                &reference,
                &table,
            )
            .map_err(|e| format!("{e:?}"))?;
            assert!(
                plan.entries.iter().any(|entry| entry.draw_ordinal == 3),
                "conditional captured drop is always present"
            );
            low_factor_witness |= !plan.entries.iter().any(|entry| entry.draw_ordinal == 0);
        }
        assert!(
            low_factor_witness,
            "exercise a death whose ordinary near-certain roll fails"
        );
        Ok(())
    }
}

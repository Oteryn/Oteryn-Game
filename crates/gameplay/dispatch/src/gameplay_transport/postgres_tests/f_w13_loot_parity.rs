use super::TestResult;
use super::fixture::debug;
use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_creature_charmed};
use crate::combat::{
    LootDefinitionRef, LootSelectionAlgorithm, LootTableDefinition, LootTableEntry,
};
use oteryn_gameplay_items::loot_plan::{
    LootPlanDeathKey, apply_configured_loot_rate, partition_daily_boss_bonus_entries,
    plan_creature_loot,
};

#[test]
fn f_w13_matched_rats_settle_five_or_ten_xp_and_the_corresponding_loot() -> TestResult {
    const NAME: &str = "f_w13_matched_rats_settle_five_or_ten_xp_and_the_corresponding_loot";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(NAME, || {
        // https://tibia.fandom.com/wiki/Boosted_Creature documents double XP and loot.
        // Both legs kill the same authored rat. The fixture checks the exact durable XP
        // total and the ordered corpse contents against the captured reward plan.
        for target in ["other", "creature"] {
            scenario_with_creature_charmed(
                None,
                false,
                None,
                false,
                false,
                false,
                (None, None, Some(target)),
            )?;
        }
        Ok(())
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

#[test]
fn f_w13_creature_rolls_repeat_unique_drops_in_order_and_boss_rolls_only_repeat_equipment()
-> TestResult {
    // Crystal 201189f8 data/libs/functions/monstertype.lua:10,25,124 starts each
    // generateLootRoll with a fresh unique set. data/libs/functions/monster.lua:219-221
    // excludes gold and unique entries from equipment-only boss rolls.
    let gold = "oteryn:item.tibia.i3031";
    let amulet = "oteryn:item.tibia.i3081";
    let ring = "oteryn:item.tibia.i3051";
    let entry = |key: &str, unique| LootTableEntry {
        item: LootDefinitionRef::new("Item", key, "definition-r1"),
        min_count: 1,
        max_count: 1,
        probability_ppm: Some(1_000_000),
        details: crate::domain::loot_data::LootEntryDetails {
            unique,
            ..Default::default()
        },
    };
    let mut table = LootTableDefinition {
        algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
        entries: vec![
            entry(gold, false),
            entry(amulet, true),
            entry(amulet, true),
            entry(ring, false),
        ],
    };
    // The donor's 95–105% random factor also applies to nominal 100% drops.
    // Set the loot rate so this fixture isolates ordering and uniqueness.
    apply_configured_loot_rate(&mut table, 110);
    let reference = LootDefinitionRef::new("Loot", "oteryn:loot.rat", "definition-r1");
    let death = LootPlanDeathKey::new([1; 16], [2; 16], 1, 1, 1);
    let ordered = |table: &LootTableDefinition| -> TestResult<Vec<(String, u32, u32, u32)>> {
        Ok(plan_creature_loot(death, &reference, table)
            .map_err(debug)?
            .entries
            .into_iter()
            .map(|item| {
                (
                    item.item.production_key,
                    item.quantity,
                    item.draw_ordinal,
                    item.placement_ordinal,
                )
            })
            .collect())
    };
    let drop = |key: &str, draw, placement| (key.to_owned(), 1, draw, placement);
    assert_eq!(
        ordered(&table)?,
        [drop(gold, 0, 1), drop(amulet, 1, 2), drop(ring, 3, 3)]
    );
    table.algorithm = LootSelectionAlgorithm::DailyBoosted {
        extra_rolls: 1,
        boosted_entries: 4,
    };
    assert_eq!(
        ordered(&table)?,
        [
            drop(gold, 0, 1),
            drop(amulet, 1, 2),
            drop(ring, 3, 3),
            drop(gold, 16, 4),
            drop(amulet, 17, 5),
            drop(ring, 19, 6),
        ]
    );
    let boosted_entries =
        partition_daily_boss_bonus_entries(&mut table.entries, |key| key == ring || key == amulet);
    assert_eq!(boosted_entries, 1);
    table.algorithm = LootSelectionAlgorithm::DailyBoosted {
        extra_rolls: 2,
        boosted_entries,
    };
    assert_eq!(
        ordered(&table)?,
        [
            drop(ring, 0, 1),
            drop(gold, 1, 2),
            drop(amulet, 2, 3),
            drop(ring, 16, 4),
            drop(ring, 32, 5),
        ]
    );
    Ok(())
}

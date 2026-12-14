use oteryn_gameplay_domain::domain::loot_data::LootEntryDetails;
use oteryn_gameplay_items::loot_plan::{
    LootDefinitionRef, LootPlanDeathKey, LootPlanError, LootSelectionAlgorithm,
    LootTableDefinition, LootTableEntry, plan_creature_loot,
};

#[test]
fn f_w22a_fixed_death_draws_keep_strict_thresholds_and_nested_stack_bounds()
-> Result<(), LootPlanError> {
    // Crystal 201189f8 data/libs/functions/monstertype.lua:89–111 uses a per-entry
    // factor, rejects equality and reuses the chance draw for the stack quantity.
    // data/libs/functions/container.lua:41–51 installs child loot and the fluid subtype.
    // This occurrence gives the following (chance in ppm, factor percent) in tree order:
    // (445877, 96), (634800, 100), (632969, 100), (222409, 100), (8553, 105).
    let occurrence = LootPlanDeathKey::new([1; 16], [2; 16], 1, 397, 1);
    let reference = LootDefinitionRef::new("Loot", "oteryn:loot.w22a", "r1");
    let entry = |key, probability_ppm| LootTableEntry {
        item: LootDefinitionRef::new("Item", key, "r1"),
        min_count: 1,
        max_count: 1,
        probability_ppm: Some(probability_ppm),
        details: LootEntryDetails::default(),
    };
    let stack = |key| LootTableEntry {
        min_count: 2,
        max_count: 5,
        details: LootEntryDetails {
            stackable: true,
            ..LootEntryDetails::default()
        },
        ..entry(key, 1_000_000)
    };
    let bag = LootTableEntry {
        details: LootEntryDetails {
            children: vec![
                entry("oteryn:item.tibia.i3035", 634_800),
                stack("oteryn:item.tibia.i3031"),
                LootTableEntry {
                    details: LootEntryDetails {
                        subtype: Some(2),
                        ..LootEntryDetails::default()
                    },
                    ..entry("oteryn:item.tibia.i2874", 1_000_000)
                },
            ],
            container_capacity: Some(3),
            ..LootEntryDetails::default()
        },
        ..entry("oteryn:item.tibia.i2854", 470_000)
    };
    let table = LootTableDefinition {
        algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
        entries: vec![
            bag,
            LootTableEntry {
                probability_ppm: Some(8_200),
                ..stack("oteryn:item.tibia.i3043")
            },
        ],
    };

    let plan = plan_creature_loot(occurrence, &reference, &table)?;
    let tree: Vec<_> = plan
        .entries
        .iter()
        .map(|row| {
            (
                row.item.production_key.as_str(),
                row.quantity,
                row.draw_ordinal,
                row.parent,
                row.placement_ordinal,
                row.fluid_subtype(),
            )
        })
        .collect();
    assert_eq!(
        tree,
        [
            ("oteryn:item.tibia.i2854", 1, 0, None, 1, None),
            ("oteryn:item.tibia.i3031", 2, 2, Some(0), 1, None),
            ("oteryn:item.tibia.i2874", 1, 3, Some(0), 2, Some(2)),
            ("oteryn:item.tibia.i3043", 5, 4, None, 2, None),
        ]
    );
    Ok(())
}

use crate::bestiary_postgres_harness::{TestResult, WORLD, debug, id};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::WorldId;

#[test]
fn seasonal_raid_kills_load_ordinary_rewards_from_native_manifest() -> TestResult {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let (controller, _) = activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native gameplay")?;
    for (creature, corpse, drops) in [
        ("grynch_clan_goblin", "oteryn:item.tibia.i6002", &[6496][..]),
        (
            "undead_jester",
            "oteryn:item.tibia.i18241",
            &[8779, 8780, 8781, 8782, 8783, 8784, 8853][..],
        ),
    ] {
        let row = native
            .reward_table()
            .row(&format!("oteryn:creature.{creature}"))
            .map_err(debug)?;
        assert!(row.xp_amount.get() > 0, "{creature}");
        assert_eq!(
            row.corpse_item
                .as_ref()
                .map(|item| item.production_key.as_str()),
            Some(corpse),
            "{creature}"
        );
        for id in drops {
            let key = format!("oteryn:item.tibia.i{id}");
            assert!(
                row.loot_table
                    .entries
                    .iter()
                    .any(|entry| entry.item.production_key == key),
                "{creature} lacks {key}"
            );
        }
    }
    Ok(())
}

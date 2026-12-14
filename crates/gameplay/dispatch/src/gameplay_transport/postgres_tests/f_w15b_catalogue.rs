use super::TestResult;
use super::quest_catalogue_chests_fixtures::{CatalogueChest, execute_committed};

#[test]
fn ornamented_shield_bag_preserves_crystal_slot_order_key_and_single_charges() -> TestResult {
    // Crystal 201189f8 data-global/startup/tables/chest.lua:1042-1050 supplies
    // the selectors and slot order. The Ornamented Shield Quest spoiler lists
    // one charge each for the Stone Skin Amulet and Might Ring.
    catalogue(
        "ornamented_shield_bag_preserves_crystal_slot_order_key_and_single_charges",
        CatalogueChest {
            claim: "oteryn:reward-claim.quest.pre_u6_0.ornamented_shield.rewards.ornamented_shield"
                .into(),
            position: (32778, 32282, -11),
            unique: 6062,
            servable: true,
            appearance: 4024,
            root: item(2853),
            quantity: 1,
            contents: slots(&[
                (2971, 1, 3702),
                (3509, 1, 0),
                (3351, 1, 0),
                (3424, 1, 0),
                (2821, 1, 0),
                (3271, 1, 0),
                (3085, 1, 0),
                (3048, 1, 0),
            ]),
            key_number: None,
            charges: vec![(item(3048), 1), (item(3085), 1)],
            fluids: Vec::new(),
            texts: Vec::new(),
            achievement: false,
        },
    )
}

#[test]
fn alawar_key_bag_preserves_crystal_slot_order_and_current_gold_count() -> TestResult {
    // Crystal 201189f8 data-global/startup/tables/chest.lua:435-444 supplies
    // the selector, slot order and key action. Current Tibia uses 33 gold coins
    // (https://tibia.fandom.com/wiki/Alawar%27s_Vault_Quest/Spoiler).
    catalogue(
        "alawar_key_bag_preserves_crystal_slot_order_and_current_gold_count",
        CatalogueChest {
            claim: "oteryn:reward-claim.quest.key.id4502".into(),
            position: (32201, 31571, -10),
            unique: 5008,
            servable: true,
            appearance: 2472,
            root: item(2853),
            quantity: 1,
            contents: slots(&[
                (2970, 1, 4502),
                (3031, 33, 0),
                (3147, 1, 0),
                (3298, 4, 0),
                (3384, 1, 0),
            ]),
            key_number: None,
            charges: Vec::new(),
            fluids: Vec::new(),
            texts: Vec::new(),
            achievement: false,
        },
    )
}

fn item(id: u16) -> String {
    format!("oteryn:item.tibia.i{id}")
}

fn slots(source: &[(u16, i64, i32)]) -> Vec<(String, i64, i32)> {
    source
        .iter()
        .map(|&(id, quantity, key)| (item(id), quantity, key))
        .collect()
}

fn catalogue(name: &str, chest: CatalogueChest) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    execute_committed(vec![chest])?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

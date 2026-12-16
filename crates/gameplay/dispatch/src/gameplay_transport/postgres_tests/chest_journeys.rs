//! Crystal 201189f8 data-global/startup/tables/chest.lua. Use the shipped
//! placement from the reward approach, then verify refusal and durable replay.
use super::{
    TestResult,
    fixture::{debug, id},
    quest_catalogue_chests_fixtures::cases,
};
use crate::map::overlay::TilePos;

fn journey(claim: &'static str, position: (u16, u16, i8), item: u16, count: u32) -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(claim, 64 << 20, move || {
        let chest = cases()?
            .into_iter()
            .find(|c| c.claim == claim)
            .ok_or("missing chest")?;
        assert!(chest.servable);
        assert_eq!(chest.position, position);
        assert_eq!(chest.root, format!("oteryn:item.tibia.i{item}"));
        assert_eq!(chest.quantity, count);
        assert!(chest.contents.is_empty());
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
        let native = activation
            .0
            .active()
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let (x, y, floor) = position;
        let (sx, sy) = match item {
            5947 => (x, y + 2), // Outside Elane's quest door.
            4871 | 5921 => (x - 1, y),
            _ => (x, y + 1),
        };
        let world = super::questpc8_native_slice::world(
            native,
            &[(x - 2, y - 2, x + 2, y + 2, floor)],
            &[],
            TilePos {
                x: sx,
                y: sy,
                floor,
            },
        )?;
        super::quest_container_chests_fixtures::catalogue_scenario_on_retained_map(
            &chest,
            &activation,
            &world,
        )
    })
}
#[test]
fn elephant_tusk_journey() -> TestResult {
    journey(
        "oteryn:reward-claim.quest.u7_5.elephant_tusk",
        (32922, 32755, -7),
        3044,
        2,
    )
}
#[test]
fn explorer_brooch_journey() -> TestResult {
    journey(
        "oteryn:reward-claim.kv.explorerbrooch",
        (32636, 31873, -10),
        4871,
        1,
    )
}
#[test]
fn griffin_shield_journey() -> TestResult {
    journey(
        "oteryn:reward-claim.kv.griffinshield1",
        (32498, 31721, -15),
        3433,
        1,
    )
}
#[test]
fn heaven_blossom_journey() -> TestResult {
    journey(
        "oteryn:reward-claim.kv.heavenblossom",
        (33104, 32154, -8),
        5921,
        1,
    )
}
#[test]
fn hunter_outfits_journey() -> TestResult {
    journey(
        "oteryn:reward-claim.quest.u7_8.hunter_outfits.elane_crossbow",
        (32369, 32795, -10),
        5947,
        1,
    )
}

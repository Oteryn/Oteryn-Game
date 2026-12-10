use super::TestResult;
use super::quest_catalogue_chests_fixtures::cases_including;
use super::quest_container_chests_fixtures::catalogue_scenario_on_retained_map;
use crate::map::overlay::TilePos;

#[test]
fn r4_c02_ornamented_shield_quest_source_claims_refuse_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    super::kill_reward_e2e_fixtures::scenario_thread::run("ornamented_shield_quest", || {
        // Approach offsets select adjacent ground from the retained source regions.
        let sources = [
            ("oteryn:reward-claim.kv.ornamentedshield", 0, -1),
            (
                "oteryn:reward-claim.quest.pre_u6_0.ornamented_shield.rewards.ornamented_shield",
                0,
                1,
            ),
        ];
        let cases = cases_including(|claim| sources.iter().any(|(key, _, _)| *key == claim))?;
        let world_id = crate::foundation::WorldId::decode(&super::fixture::id(42))
            .map_err(super::fixture::debug)?;
        let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
        let generation = activation.0.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        for (claim, dx, dy) in sources {
            let mut matches = cases.iter().filter(|case| case.claim == claim);
            let case = matches.next().ok_or("canonical claim case")?;
            assert!(case.servable && matches.next().is_none(), "{claim}");

            let (x, y, floor) = case.position;
            let start = TilePos {
                x: x.checked_add_signed(dx).ok_or("source approach x")?,
                y: y.checked_add_signed(dy).ok_or("source approach y")?,
                floor,
            };
            let minimum = TilePos {
                x: x.min(start.x),
                y: y.min(start.y),
                floor,
            };
            let maximum = TilePos {
                x: x.max(start.x),
                y: y.max(start.y),
                floor,
            };
            let world = super::source_world_crop::world(minimum, maximum, start, native)?;
            catalogue_scenario_on_retained_map(case, &activation, &world)?;
        }
        println!(
            "POSTGRES_CASE_COMPLETED r4_c02_ornamented_shield_quest_source_claims_refuse_and_replay"
        );
        Ok(())
    })
}

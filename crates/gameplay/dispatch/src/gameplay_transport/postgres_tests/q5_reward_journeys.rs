//! Selected reward-only journeys. Walk the pinned room from outside USE range.
use super::{
    TestResult, quest_catalogue_chests_fixtures, quest_container_chests_fixtures,
    quest_data_journey_fixtures,
};
use serde_json::Value;

fn journey(quest: &'static str, claim: &'static str, uid: u16, item: u16) -> TestResult {
    if super::fixture::configured_admin()?.is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(quest, move || {
        let definitions: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/definitions/quests-00000-00099.json"
        )))?;
        let key = format!("oteryn:quest.{quest}");
        let definition = definitions["records"]
            .as_array()
            .ok_or("quest records")?
            .iter()
            .map(|row| &row["definition"])
            .find(|row| row["identity"]["key"] == key)
            .ok_or("reward quest")?;
        assert_eq!(definition["kind"], "reward_only");
        let claim = format!("oteryn:reward-claim.kv.{claim}");
        assert!(
            definition["claims"]
                .as_array()
                .ok_or("claims")?
                .iter()
                .any(|row| row["key"] == claim)
        );
        let requirements = &definition["requirements"];
        let premium = requirements["premium"].as_bool().ok_or("premium")?;
        let level = u32::try_from(requirements["min_level"].as_u64().ok_or("minimum level")?)?;
        let cases = quest_catalogue_chests_fixtures::cases()?;
        let chest = cases
            .iter()
            .find(|case| case.claim == claim && case.unique == uid && case.servable)
            .ok_or("missing source selector")?;
        assert_eq!(chest.root, format!("oteryn:item.tibia.i{item}"));
        assert_eq!(chest.quantity, 1);
        let catalogue = quest_container_chests_fixtures::embedded_catalogue()?;
        let completed = quest_data_journey_fixtures::run_chests(
            &catalogue,
            &[(key, vec![chest], premium, level)],
            usize::MAX,
            true,
        )?
        .0;
        assert_eq!(completed, 1, "{quest} must reach its selected claim");
        Ok(())
    })
}

#[test]
fn plate_armor_quest_reward_journey() -> TestResult {
    journey("plate_armor_quest", "platearmor", 6173, 3357)
}

#[test]
fn power_ring_quest_reward_journey() -> TestResult {
    journey("power_ring_quest", "powerring1", 6151, 3050)
}

#[test]
fn purple_tome_quest_reward_journey() -> TestResult {
    journey("purple_tome_quest", "purpletome1", 6128, 2822)
}

#[test]
fn ring_quest_reward_journey() -> TestResult {
    journey("ring_quest", "ringquest1", 6037, 3053)
}

#[test]
fn silver_amulet_quest_reward_journey() -> TestResult {
    journey("silver_amulet_quest", "silveramulet", 6154, 3054)
}

use super::TestResult;
use super::quest_world_callbacks_fixtures::{callback, scenario};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

const PORTAL: &str = "inquisition-portal-2168";

#[test]
fn inquisition_ward_step_requires_both_brothers() -> TestResult {
    run("one")?;
    run("both")
}

#[test]
fn inquisition_ward_step_returns_to_retreat_after_expiry() -> TestResult {
    run("expired")
}

fn run(variant: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("inquisition_wards", move || {
        let uid = callback(PORTAL)?.selector.unique.ok_or("ward source UID")?;
        let bindings: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/world-authoring/samples/quest-startup-bindings.json"
        )))?;
        let row = bindings["bindings"]
            .as_array()
            .ok_or("startup selectors")?
            .iter()
            .find(|row| row["attribute"] == "unique" && row["action"] == uid)
            .ok_or("ward startup selector")?;
        let xyz: [u16; 3] = serde_json::from_value(row["position"].clone())?;
        scenario(
            &format!("{PORTAL}#{variant}"),
            Position {
                x: xyz[0],
                y: xyz[1],
                floor: -i8::try_from(xyz[2])?,
            },
            false,
        )
    })
}

#[test]
fn henricus_addon_dialogue_unlocks_the_first_inquisition_reward_chest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("henricus_addon_chest", || {
        scenario(
            "inquisition-reward-1300",
            Position {
                x: 32330,
                y: 32245,
                floor: -9,
            },
            false,
        )
    })
}

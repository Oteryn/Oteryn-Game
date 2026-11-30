//! A real STEP enters, starts a durable cooldown and is ejected by the Channel timer.
use super::TestResult;

#[test]
fn grimvale_ancient_feud_step_spawns_ejects_and_enforces_personal_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("grimvale-ancient-feud", || {
        let entry = super::questpc7_grimvale_story_fixtures::ancient_feud_entry()?;
        super::quest_world_callbacks_fixtures::scenario(
            "qengine-rewards-grimvale-story#ancient-feud",
            entry.selector.position.ok_or("Grimvale StepIn selector")?,
            false,
        )
    })
}

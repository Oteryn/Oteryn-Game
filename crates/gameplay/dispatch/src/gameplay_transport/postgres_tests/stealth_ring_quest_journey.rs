//! The Dark Pyramid descent and the two Crystal tomb rewards.
use super::TestResult;
use super::stealth_ring_quest_journey_fixtures::{STEALTH, journey};

#[test]
fn stealth_ring_quest_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        journey(admin, &STEALTH).await?;
        println!("POSTGRES_CASE_COMPLETED stealth_ring_quest_full_journey");
        Ok(())
    })
}

//! The Kazordoon hideout access and its four Crystal rewards.
use super::TestResult;
use super::stealth_ring_quest_journey_fixtures::{STEEL, journey};

#[test]
fn steel_helmet_quest_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        journey(admin, &STEEL).await?;
        println!("POSTGRES_CASE_COMPLETED steel_helmet_quest_full_journey");
        Ok(())
    })
}

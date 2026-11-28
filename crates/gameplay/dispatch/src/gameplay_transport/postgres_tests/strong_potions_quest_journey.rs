//! Hero Cave chamber descent and the Crystal green bag reward.
use super::TestResult;

#[test]
fn strong_potions_quest_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        super::strong_potions_quest_journey_fixtures::journey(admin).await?;
        println!("POSTGRES_CASE_COMPLETED strong_potions_quest_full_journey");
        Ok(())
    })
}

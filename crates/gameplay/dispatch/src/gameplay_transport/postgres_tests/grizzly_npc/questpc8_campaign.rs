//! Native Grizzly progression for the three selected task/boss pairs.
//! The chosen campaign adds its own once-only 10,000 XP and 5,000 gold completion.

use super::super::{
    TestResult,
    grizzly_npc_fixtures::questpc8_campaign::{self, Part},
    kill_reward_e2e_fixtures::scenario_thread,
};

#[test]
fn questpc8_hunting_campaign_part_1_first_hunts_and_boss_reports() -> TestResult {
    run(Part::FirstRound)
}

#[test]
fn questpc8_hunting_campaign_part_2_second_hunts() -> TestResult {
    run(Part::SecondRound)
}

#[test]
fn questpc8_hunting_campaign_part_3_third_hunts_and_promotion() -> TestResult {
    run(Part::ThirdRound)
}

#[test]
fn questpc8_hunting_campaign_part_4a_hydra_progress() -> TestResult {
    run(Part::HydraProgress)
}

#[test]
fn questpc8_hunting_campaign_part_4b_hydras_many_and_rewards() -> TestResult {
    run(Part::HydraCompletion)
}

fn run(part: Part) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = scenario_thread::run("questpc8-hunting-campaign", move || {
        questpc8_campaign::run_part(part)
    });
    println!(
        "HUNTING_CAMPAIGN_PART {} duration={:?}",
        part as u8,
        started.elapsed()
    );
    result
}

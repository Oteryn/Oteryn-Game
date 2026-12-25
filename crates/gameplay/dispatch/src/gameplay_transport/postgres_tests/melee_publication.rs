use super::TestResult;
use super::kill_reward_e2e_fixtures::{melee_scenario, scenario_thread};

#[test]
fn engaged_melee_attack_publishes_damage() -> TestResult {
    scenario_thread::run("melee-damage", || melee_scenario(false))
}

#[test]
fn melee_kill_publishes_corpse_and_loot() -> TestResult {
    scenario_thread::run("melee-kill", || melee_scenario(true))
}

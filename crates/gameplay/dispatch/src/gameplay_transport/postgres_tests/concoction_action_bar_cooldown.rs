//! The action-bar query reads the concoction's durable clock, including after its durable owner
//! is reopened during the scenario, and reports zero at the exact expiry boundary.
use super::TestResult;

#[test]
fn concoction_action_bar_cooldown_survives_relogin_and_expires() -> TestResult {
    super::drome_cube::action_bar_cooldown_scenario()
}

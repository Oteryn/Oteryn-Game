use super::{Case, TestResult};
use super::super::w22a_loot_fixtures::run_client_loot;

#[test]
fn client_e2e_w22b_wealth_duplex_corpse_bonus_and_expired_modifier() -> TestResult {
    run_client_loot(Case::DuplexOn, 10)?;
    run_client_loot(Case::DuplexOnlineSpent, 5)
}

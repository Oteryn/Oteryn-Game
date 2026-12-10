use super::super::w22a_loot_fixtures::run_client_loot;
use super::{Case, TestResult};

#[test]
fn client_e2e_w22b_wealth_duplex_corpse_bonus_and_expired_modifier() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_client_loot(Case::DuplexOn, 10)?;
    run_client_loot(Case::DuplexOnlineSpent, 5)
}

use super::super::w22a_loot_fixtures::run_client_loot;
use super::{Case, TestResult};

#[test]
fn client_e2e_w22a_base_loot_in_corpse_and_invalid_handle_refusal() -> TestResult {
    run_client_loot(Case::Large, 20)
}

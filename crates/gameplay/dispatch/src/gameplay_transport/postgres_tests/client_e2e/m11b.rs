use super::TestResult;
use super::support;

#[test]
fn client_e2e_m11b_magic_rope() -> TestResult {
    support::vertical_scenario(3, None, "Spells unavailable", (10, 11, 7), 20)
}

use super::TestResult;
use super::support;

#[test]
fn client_e2e_m11a_levitate() -> TestResult {
    support::vertical_scenario(0, Some("up"), "Sorry, not possible.", (10, 9, 5), 50)
}

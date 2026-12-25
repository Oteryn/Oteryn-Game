use super::TestResult;
use super::f_w15d_fixture::{Case, run};

#[test]
fn f_w15d_competing_lever_pull_keeps_one_claim_until_reset() -> TestResult {
    run(
        "f_w15d_competing_lever_pull_keeps_one_claim_until_reset",
        Case::CompetingPull,
    )
}

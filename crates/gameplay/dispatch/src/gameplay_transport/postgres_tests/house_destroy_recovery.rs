use super::TestResult;
use super::b1t_house_destroy_fixtures::{Case, run_case};

#[test]
fn house_destroy_commit_timeout_sequences_refusal_and_preserves_furniture() -> TestResult {
    run_case(Case::ResidentCommitRollback)
}

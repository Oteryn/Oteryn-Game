use super::TestResult;
use super::hireling_lifecycle_fixtures::{Case, run_case};

#[test]
fn hireling_lamp_transaction_timeout_settles_without_consuming_lamp() -> TestResult {
    run_case(Case::LampCommitRollback)
}

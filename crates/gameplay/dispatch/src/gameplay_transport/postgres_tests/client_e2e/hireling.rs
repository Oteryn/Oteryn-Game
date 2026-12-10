use super::super::hireling_lifecycle_fixtures::{Case, run_case};
use super::TestResult;

#[test]
fn client_e2e_hireling() -> TestResult {
    run_case(Case::LegacyClient)
}

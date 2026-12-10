use super::super::hireling_lifecycle_fixtures::{Case, run_case};
use super::TestResult;

#[test]
fn client_e2e_hireling() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::LegacyClient)
}

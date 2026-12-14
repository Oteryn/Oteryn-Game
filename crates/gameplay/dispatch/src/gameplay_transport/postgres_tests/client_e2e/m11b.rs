use super::TestResult;
use super::support;

#[test]
fn client_e2e_m11b_magic_rope() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::vertical_scenario(3, None, "Spells unavailable", (10, 11, 7), 20)
}

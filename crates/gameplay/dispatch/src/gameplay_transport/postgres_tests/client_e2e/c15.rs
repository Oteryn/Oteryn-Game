use super::{Case, TestResult, party_xp};

#[test]
fn client_e2e_c15_stamina_tab_projects_the_committed_hunting_debit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    party_xp::run(Case::ClientStamina)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED client_e2e_c15_stamina_tab_projects_the_committed_hunting_debit"
    );
    Ok(())
}

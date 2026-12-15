use super::TestResult;
use super::questpc7_eligibility_fixtures::{PassageCase, passage_scenario};

#[test]
fn make_believe_journal_guides_confirmed_players_to_pocaro() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    passage_scenario(PassageCase::JournalHandoff)?;
    eprintln!("POSTGRES_CASE_COMPLETED make_believe_journal_guides_confirmed_players_to_pocaro");
    Ok(())
}

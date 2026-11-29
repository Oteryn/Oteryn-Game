use super::{TestResult, parameter_spell_fixtures::scenario};

#[test]
fn find_fiend_spoken_cast_delivers_private_feedback() -> TestResult {
    scenario(109)
}

#[test]
fn find_fiend_action_bar_cast_delivers_private_feedback() -> TestResult {
    scenario(110)
}

#[test]
fn find_fiend_explicit_cast_projects_signed_floors() -> TestResult {
    scenario(111)
}

#[test]
fn find_fiend_database_wait_allows_an_unrelated_position_read() -> TestResult {
    scenario(112)
}

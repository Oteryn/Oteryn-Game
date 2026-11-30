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

#[test]
fn find_fiend_core_cast_without_chat_does_not_spend_mana() -> TestResult {
    scenario(113)
}

#[test]
fn find_fiend_arena_relocation_during_sql_keeps_connection() -> TestResult {
    scenario(114)
}

#[test]
fn find_fiend_action_bar_target_aim_delivers_private_feedback() -> TestResult {
    scenario(115)
}

#[test]
fn find_fiend_without_chat_rejects_actor_condition_mute() -> TestResult {
    scenario(116)
}

#[test]
fn find_fiend_party_wait_allows_an_unrelated_position_read() -> TestResult {
    scenario(117)
}

#[test]
fn find_fiend_without_chat_rejects_durable_staff_mute() -> TestResult {
    scenario(118)
}

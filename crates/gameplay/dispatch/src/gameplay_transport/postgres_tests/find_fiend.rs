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

#[test]
fn find_fiend_expiry_during_sql_returns_no_fiend_poff() -> TestResult {
    scenario(119)
}

#[test]
fn find_fiend_expiry_during_sql_selects_survivor_for_v2() -> TestResult {
    scenario(120)
}

#[test]
fn find_fiend_expiry_during_sql_selects_survivor_for_speech() -> TestResult {
    scenario(121)
}

#[test]
fn find_fiend_expiry_during_sql_selects_survivor_for_action_bar() -> TestResult {
    scenario(122)
}

#[test]
fn find_fiend_retries_when_the_first_sql_pass_times_out() -> TestResult {
    scenario(123)
}

#[test]
fn find_fiend_rechecks_runtime_mute_after_sql() -> TestResult {
    scenario(124)
}

#[test]
fn find_fiend_rechecks_original_position_after_sql_timeout() -> TestResult {
    scenario(125)
}

#[test]
fn find_fiend_v2_rechecks_durable_staff_mute_after_sql_timeout() -> TestResult {
    scenario(126)
}

#[test]
fn find_fiend_speech_rechecks_durable_staff_mute_after_sql_timeout() -> TestResult {
    scenario(127)
}

#[test]
fn find_fiend_action_bar_rechecks_durable_staff_mute_after_sql_timeout() -> TestResult {
    scenario(128)
}

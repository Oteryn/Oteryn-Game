use super::{
    TestResult,
    parameter_spell_fixtures::{
        COOLDOWN_CASE, COOLDOWN_WITHOUT_PRESENTATION_CASE, LATE_COOLDOWN_PUBLICATION_CASE,
        PROTECTION_ZONE_CASE, scenario, scenario_with_admin,
    },
};

#[test]
fn spell_cooldowns_start_with_remaining_ms_without_ack_correction() -> TestResult {
    scenario(101)
}

#[test]
fn spell_cooldowns_publish_once_with_the_committed_cast() -> TestResult {
    scenario(102)
}

#[test]
fn spell_cooldowns_pair_gift_of_life_with_rescued_health() -> TestResult {
    scenario(103)
}

#[test]
fn spell_cooldowns_rejoin_preserves_exact_deadlines() -> TestResult {
    scenario(104)
}

#[test]
fn spell_cooldowns_snapshot_saturates_permanent_deadlines() -> TestResult {
    scenario(105)
}

#[test]
fn spell_cooldowns_snapshot_requires_the_bound_lease() -> TestResult {
    scenario(106)
}

#[test]
fn spell_cooldowns_legacy_client_keeps_magic_shield_after_light() -> TestResult {
    scenario(107)
}

#[test]
fn spell_cooldowns_negotiated_sparse_client_receives_only_changed_keys() -> TestResult {
    scenario(108)
}

#[test]
fn consecutive_support_casts_publish_both_cooldowns_even_at_group_expiry() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_with_admin(admin, LATE_COOLDOWN_PUBLICATION_CASE)
}

#[test]
fn spell_cooldowns_follow_committed_indexed_and_spoken_casts() -> TestResult {
    scenario(COOLDOWN_CASE)
}

#[test]
fn spell_cast_omits_cooldowns_without_negotiated_presentation() -> TestResult {
    scenario(COOLDOWN_WITHOUT_PRESENTATION_CASE)
}

#[test]
fn aggressive_cast_in_protection_zone_refuses_with_text_without_spending() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_with_admin(admin, PROTECTION_ZONE_CASE)
}

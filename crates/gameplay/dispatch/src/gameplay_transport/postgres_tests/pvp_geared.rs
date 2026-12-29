use super::{TestResult, item_look_fixtures::large_stack, pvp_live_fixtures};

#[test]
fn geared_open_pvp_applies_damage_and_persists_ordinary_locks_and_death() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    large_stack(|| pvp_live_fixtures::scenario(pvp_live_fixtures::GEARED_OPEN))
}

#[test]
fn geared_optional_pvp_refuses_unrelated_attack_without_harm_or_locks() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    large_stack(|| pvp_live_fixtures::scenario(pvp_live_fixtures::GEARED_OPTIONAL))
}


#[test]
fn fully_armoured_first_swing_settles_zero_damage_aggression() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| pvp_live_fixtures::scenario(pvp_live_fixtures::BLOCKED_OPEN))
}

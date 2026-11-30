use super::{TestResult, qengine_rewards_fixtures::scenario};

#[test]
fn ancient_aucar_ahau_consumes_equipped_set_and_grants_addon_once() -> TestResult {
    scenario("qengine-rewards-q115-ahau")
}

#[test]
fn ancient_aucar_ahau_refuses_missing_equipment() -> TestResult {
    scenario("qengine-rewards-q115-unequipped")
}

#[test]
fn ancient_aucar_ahau_refuses_stale_equipment_epoch() -> TestResult {
    scenario("qengine-rewards-q115-stale")
}

#[test]
fn ancient_aucar_mitmah_grants_second_addon_without_equipment() -> TestResult {
    scenario("qengine-rewards-q115-mitmah")
}

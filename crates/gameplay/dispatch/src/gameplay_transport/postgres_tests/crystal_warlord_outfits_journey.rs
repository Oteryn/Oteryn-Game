//! The Gnomally exchanges, source supply package and three outfit grants across admission.

use super::TestResult;

#[test]
fn crystal_warlord_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario_on_large_stack(
        super::crystal_warlord_outfits_journey_fixtures::NAME,
    )
}

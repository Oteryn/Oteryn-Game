//! The same claimant crosses the source level door, descends and opens the cache.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn crusader_helmet_from_expertise_gate_to_native_cache() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    classic_quest_native_fixtures::run("crusader-helmet-journey")
}

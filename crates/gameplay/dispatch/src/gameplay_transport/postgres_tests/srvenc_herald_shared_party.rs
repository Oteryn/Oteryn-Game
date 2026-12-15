//! Herald of Fire shared-party death through the native lethal capture; kept apart from
//! `srvenc_source_deaths` so that module's pinned case inventory stays unchanged.
use super::{TestResult, srvenc_source_deaths_fixtures::scenario};

#[test]
fn herald_shared_party_at_death() -> TestResult {
    scenario("herald_shared_party_at_death", "herald_of_fire")
}

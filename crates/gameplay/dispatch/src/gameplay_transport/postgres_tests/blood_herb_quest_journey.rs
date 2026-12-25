//! The reward-only Blood Herb quest ends at the dead tree beyond the western ramp.
use super::TestResult;
use super::blood_herb_quest_journey_fixtures::{RewardJourney, cell, run};
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;

#[test]
fn blood_herb_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(
        stringify!(blood_herb_quest_full_journey),
        RewardJourney {
            quest: "oteryn:quest.blood_herb_quest",
            track: "oteryn:quest-progress/kv/bloodherb/claimed",
            claim: "oteryn:reward-claim.kv.bloodherb",
            start: cell(32765, 31972, -8),
            step: West,
            landing: cell(32763, 31972, -7),
        },
    )
}

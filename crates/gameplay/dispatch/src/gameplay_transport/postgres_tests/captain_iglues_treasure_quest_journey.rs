//! The reward-only Captain Iglues quest ends at the right-hand chest in the crypt.
use super::TestResult;
use super::blood_herb_quest_journey_fixtures::{RewardJourney, cell, run};
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;

#[test]
fn captain_iglues_treasure_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(
        stringify!(captain_iglues_treasure_quest_full_journey),
        RewardJourney {
            quest: "oteryn:quest.captain_iglues_treasure_quest",
            track: "oteryn:quest-progress/kv/captain_iglues/claimed",
            claim: "oteryn:reward-claim.kv.captain_iglues",
            start: cell(32035, 32120, -12),
            step: West,
            landing: cell(32034, 32121, -13),
        },
    )
}

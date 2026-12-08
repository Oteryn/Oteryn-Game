use super::{TestResult, quest_world_callbacks_fixtures, shards_research_fixtures};

#[test]
fn marapur_research_and_rakeshs_defeat_lead_to_four_distinct_moonsilver_seals() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::NAME,
                shards_research_fixtures::START,
                false,
            )
        },
    )
}

#[test]
fn tarun_opens_the_asuri_investigation_and_receives_the_aster_letter() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::WITHIN_TIDES,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::TARUN_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn only_the_fourth_distinct_citadel_rune_empties_the_blessed_flask() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::SEALING,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::SEALING,
                shards_research_fixtures::SEAL_APPROACH,
                false,
            )
        },
    )
}

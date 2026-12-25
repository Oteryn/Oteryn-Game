use super::{
    TestResult,
    questpc7_eligibility_fixtures::{PassageCase, passage_scenario},
};

#[test]
fn train5_confirmed_quest_briefing_opens_source_access() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    passage_scenario(PassageCase::Opens)
}

#[test]
fn train5_confirmed_quest_briefing_refuses_forged_or_stale_access() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    passage_scenario(PassageCase::Refuses)
}

#[test]
fn train5_staging_make_believe_acceptance_can_confirm_briefing() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    passage_scenario(PassageCase::StagingAccepted)
}

#[test]
fn train5_staging_make_believe_confirmation_opens_passage() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    passage_scenario(PassageCase::StagingConfirmed)
}

#[test]
fn wayland_sends_a_disguised_player_on_the_timed_supply_voyage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    passage_scenario(PassageCase::CrateDisguise)
}

#[test]
fn warehouse_grate_and_web_eject_and_wayland_charges_each_retry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    passage_scenario(PassageCase::WarehouseHazards)
}

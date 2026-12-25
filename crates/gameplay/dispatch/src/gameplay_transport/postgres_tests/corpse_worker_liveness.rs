use super::{TestResult, corpse_decay_fixtures, qengine_rewards_fixtures};

#[test]
fn corpse_decay_worker_liveness_parks_refused_retirement_and_retires_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    qengine_rewards_fixtures::scenario(corpse_decay_fixtures::LIVENESS_SCENARIO)
}

#[test]
fn one_round_of_the_clock_retires_every_corpse_that_is_due() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    qengine_rewards_fixtures::scenario(corpse_decay_fixtures::ROUND_SCENARIO)
}

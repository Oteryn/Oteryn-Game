//! Verify bounded pre-issue checkout and receipt recovery on framed chest USE.

use super::TestResult;
use super::quest_container_chests_fixtures::{Case, scenario};
use super::reward_chest_holder_fixtures::Scenario;

#[test]
fn reward_chest_use_waits_for_brief_holder_contention_and_mints_once() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    drop(admin);
    run(Scenario::Brief)
}

#[test]
fn reward_chest_use_replays_busy_refusal_and_next_use_mints_once() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    drop(admin);
    run(Scenario::Exhausted)
}

#[test]
fn reward_chest_use_recovers_lost_commit_reply_from_original_receipt() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    drop(admin);
    run(Scenario::LostCommitReply)
}

fn run(test: Scenario) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(Case::MintContention(test)).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "reward chest holder scenario panicked")??;
    Ok(())
}

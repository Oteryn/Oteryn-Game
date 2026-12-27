//! Earn the chosen hunting campaign on one character through live first-round
//! hunts, live final kills from repeat-hunt checkpoints and the live second half
//! of the Hydra hunt. Reopen the character after payout and verify that the
//! reward stays settled.
use super::{
    TestResult,
    grizzly_npc_fixtures::questpc8_campaign::{self, Part},
    kill_reward_e2e_fixtures::scenario_thread,
};

#[test]
fn killing_in_the_name_of_earns_the_campaign_reward_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("killing-in-the-name-of-journey", || {
        questpc8_campaign::run_part(Part::Journey)
    })
}

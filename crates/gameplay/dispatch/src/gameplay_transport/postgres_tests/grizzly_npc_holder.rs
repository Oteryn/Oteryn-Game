//! Grizzly join confirmations keep their admitted connection under holder contention.

use super::{TestResult, grizzly_npc_fixtures::scenario};

#[test]
fn grizzly_npc_holder_contention_replies_without_disconnect_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread::run;
    run("grizzly-npc-short-holder-wait", || scenario(10))?;
    run("grizzly-npc-exhausted-holder-wait", || scenario(11))
}

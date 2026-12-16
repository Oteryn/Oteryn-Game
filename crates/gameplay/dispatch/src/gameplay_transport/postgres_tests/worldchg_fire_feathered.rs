//! The Guardian's personal journal survives the separate Quara reset.
use crate::bestiary_postgres_harness as fixture;

#[test]
fn fire_feathered_guardian_journal_survives_quara_reset() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("fire-feathered-journal", move || {
        fixture::runtime()?.block_on(async {
            let h = fixture::Harness::create(admin, "fire_feathered_journal", true).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

include!("support/fire_feathered/guardian_case.rs");

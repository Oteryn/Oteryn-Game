//! What the cases of unsaved play have in common.
use super::TestResult;
use crate::gameplay_transport::ComposedFreshAdmission;
use std::sync::Arc;

/// Each live item is in exactly one place, and each place belongs to somebody.
pub(super) async fn assert_custody(pool: &sqlx::PgPool) -> TestResult {
    let findings: Vec<(String, String)> =
        sqlx::query_as("SELECT item_instance_id::text, finding FROM game_item_custody_findings()")
            .fetch_all(pool)
            .await?;
    assert!(findings.is_empty(), "{findings:?}");
    Ok(())
}

/// The process ends without a save, and the Channel starts again with an empty list. What the
/// stored rows do not have is gone, as are the values that memory took from them.
pub(super) async fn restart(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let states = Arc::get_mut(&mut owner.states).ok_or("nobody else has the states")?;
    drop(states.journal.take().ok_or("the list was on")?);
    states.kill_copies.forget_all();
    owner.revision_sequencer = Default::default();
    owner.open_list(true).await.ok_or("a new list")?;
    Ok(())
}

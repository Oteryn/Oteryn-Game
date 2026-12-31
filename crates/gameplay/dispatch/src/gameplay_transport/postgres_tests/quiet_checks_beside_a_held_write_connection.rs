//! The repeated checks of every connection and the terrain clock find nothing to do while another
//! owner has the write connection.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::run_two_players_with_reads;
use crate::durability::observe_passes;
use crate::durability::platform_streams::enforcement::{JailPlacementResult, JailReconciliation};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use std::time::Duration;

/// A check that waited for the write connection would take longer, or refuse.
const AT_ONCE: Duration = Duration::from_secs(1);

#[test]
fn a_free_player_and_unchanged_terrain_need_no_writer_postgres() -> TestResult {
    run_two_players_with_reads("quiet_checks", 1, exercise)
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let fence = player.item_fence.ok_or("item fence")?;
    let account: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) FROM game_character_roots \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&harness.pool)
    .await?;
    let account: [u8; 16] = account.as_slice().try_into()?;
    // The first read of the terrain may store what a restart left due.
    owner.items().refresh_terrain_tools_inner().await;

    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let (checks, passes) = observe_passes(tokio::time::timeout(AT_ONCE, async {
        let jail = owner
            .root
            .reconcile_platform_jail(owner.character, owner.holder, fence, false, |_| {
                JailPlacementResult::Deferred
            })
            .await;
        let closing = owner
            .root
            .account_closure_requested(owner.character, account)
            .await;
        owner.items().refresh_terrain_tools_inner().await;
        (jail, closing)
    }))
    .await;
    let (jail, closing) = checks?;
    assert_eq!(jail.map_err(debug)?, JailReconciliation::NoWork);
    assert!(!closing.map_err(debug)?);
    assert_eq!(passes, 0);
    drop(held);
    Ok(())
}

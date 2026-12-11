use super::TestResult;
use super::player_trade_fixtures::CapacityCase;
use crate::bestiary_postgres_harness::{Harness, id};
use crate::durability::imbuement::ImbuementCheckpoint;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use std::time::Duration;
use tokio::time::timeout;

pub(super) async fn interleave(
    h: &Harness,
    observer: &ComposedFreshAdmission<'_, '_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    sessions: &[AdmittedSession],
    case: CapacityCase,
) -> TestResult {
    let a = sessions[0];
    let b = sessions[1];
    let actor = b.runtime_actor.ok_or("pickup actor")?;
    h.root.await_ready().await?;
    {
        let spells = observer.states.spell_states.lock().await;
        let mut read = std::pin::pin!(observer.observe_inventory_capacity(a));
        assert!(std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(read.as_mut(), cx).is_pending())
        }).await);
        assert!(observer.runtime.try_lock().is_ok(), "capacity waited for spell state while excluding unrelated runtime work");
        let mut second = std::pin::pin!(observer.observe_inventory_capacity(a));
        assert!(std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(second.as_mut(), cx).is_pending())
        }).await);
        drop(spells);
        let (first, second) = timeout(Duration::from_secs(3), async {
            tokio::join!(read, second)
        })
        .await?;
        // A concurrent PostgreSQL read can return unavailable. At least one
        // refresh should succeed and neither may keep passing the spell lock.
        assert!(first.is_some() || second.is_some());
    }
    h.root.await_ready().await?;

    let command = |command_id| UseCommand {
        game_session_id: b.game_session_id,
        command_id,
        item_fence: b.item_fence,
    };
    // Capacity is a read-only MVCC snapshot. Add a test-only predicate so a
    // holder of A's row can gate its observation, while B's pickup reads B's row.
    let character = a.item_fence.ok_or("capacity fence")?.character_id;
    let character: String = sqlx::query_scalar("SELECT encode($1,'hex')::uuid::text")
        .bind(character.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
    let function = format!(
        "CREATE OR REPLACE FUNCTION test_capacity_wait(candidate uuid) RETURNS boolean
         LANGUAGE plpgsql VOLATILE AS $$
         BEGIN
             IF candidate = '{character}'::uuid AND current_setting('transaction_read_only') = 'on' THEN
                 PERFORM pg_advisory_xact_lock(46003);
             END IF;
             RETURN true;
         END $$;
         ALTER TABLE game_character_progression_state RENAME TO test_capacity_progression;
         CREATE VIEW game_character_progression_state AS
             SELECT * FROM test_capacity_progression WHERE test_capacity_wait(character_id);"
    );
    // The interpolated value is PostgreSQL’s canonical UUID representation.
    sqlx::raw_sql(sqlx::AssertSqlSafe(function))
        .execute(&h.pool)
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "SELECT level FROM game_character_progression_state WHERE character_id=$1::uuid FOR UPDATE",
    )
    .bind(&character)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(46003)")
        .execute(&mut *tx)
        .await?;

    if matches!(case, CapacityCase::ConcurrentClockChange) {
        owner.seed_pending_imbuement_for_test(
            a.game_session_id,
            ImbuementCheckpoint {
                transaction_id: id(247),
                changes: vec![],
            },
        );
    }
    let refresh = observer.observe_inventory_capacity(a);
    let drive = async {
        timeout(Duration::from_secs(2), async {
            loop {
                let waiting = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks
                     WHERE locktype='advisory' AND objid=46003 AND NOT granted AND
                     database=(SELECT oid FROM pg_database WHERE datname=current_database()))",
                )
                .fetch_one(&h.pool)
                .await?;
                if waiting {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "capacity read never waited on the row's gate")??;
        let interleaved = timeout(Duration::from_millis(600), async {
            match case {
                CapacityCase::ConcurrentPickup => {
                    let map = owner.bundle_map().ok_or("map pickup fixture")?;
                    let placement_key = crate::map::view::placement_key(
                        crate::map::overlay::TilePos {
                            x: 7,
                            y: 0,
                            floor: -7,
                        },
                        1,
                    )
                    .ok_or("map item placement key")?;
                    let request = LoopMove {
                        item: ItemKey::MapBase {
                            bundle_digest: map.overlay.base().digest(),
                            placement_key,
                            reset_epoch: owner.reset_epoch,
                        },
                        count: None,
                        target: LoopTarget::MainBackpack,
                        slot: None,
                    };
                    assert_eq!(
                        owner.move_loop_item(actor, command(1), request).await,
                        LoopMoveResult::Committed
                    );
                }
                CapacityCase::ConcurrentClockChange => {
                    owner.seed_pending_imbuement_for_test(
                        a.game_session_id,
                        ImbuementCheckpoint {
                            transaction_id: id(248),
                            changes: vec![],
                        },
                    );
                }
                CapacityCase::Suspended => return Err("unexpected capacity fixture case"),
            }
            Ok(())
        })
        .await;
        tx.rollback().await?;
        interleaved
            .map_err(|_| "capacity refresh held the Channel's imbuement clocks while blocked")??;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (capacity, interleaved) = tokio::join!(refresh, drive);
    interleaved?;
    if matches!(case, CapacityCase::ConcurrentClockChange) {
        assert_eq!(
            capacity, None,
            "skip the staged capacity after a clock revision change"
        );
    } else {
        assert!(capacity.is_some(), "the original refresh still completes");
    }
    Ok(())
}

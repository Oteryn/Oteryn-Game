use crate::bestiary_postgres_harness::TestResult;
use crate::durability::DurabilityError;
use crate::durability::highscore_snapshot::SnapshotError;
use crate::highscores_postgres_cases::{complete_catalogues, dataset, generated, run, world};
use sqlx::types::Uuid;
use std::cell::Cell;

#[path = "../../../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/worker_liveness.rs"]
mod worker_liveness;

use worker_liveness::{Disposition, Item, Observation, Violations};

#[test]
fn highscore_snapshot_worker_liveness_parks_refused_row_and_publishes_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(|| run("highscore_liveness", async |h| {
            let attempts = Cell::new(0);
            let refused = generated(1);
            let valid = generated(2);
            let result = worker_liveness::exercise(
                4,
                async |item| {
                    let rank = match item { Item::Poison => 1, Item::Valid => 2 };
                    dataset(h, rank, 1, "knight", 1000, world()).await?;
                    if matches!(item, Item::Poison) {
                        let mut tx = h.pool.begin().await?;
                        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                        let deleted = sqlx::query("DELETE FROM game_character_progression_state WHERE character_id=$1")
                            .bind(Uuid::from_bytes(refused)).execute(&mut *tx).await?;
                        assert_eq!(deleted.rows_affected(), 1);
                        tx.commit().await?;
                    }
                    Ok(())
                },
                async || {
                    match h.root.refresh_highscore_schedule(world(), complete_catalogues()?, true).await {
                        Ok(_) => Ok(()),
                        Err(SnapshotError::Unavailable(DurabilityError::Database(crate::durability::SqlxFailureClass::Data))) => {
                            attempts.set(attempts.get() + 1);
                            Ok(())
                        }
                        Err(error) => Err(format!("highscore worker failed: {error:?}").into()),
                    }
                },
                async || {
                    let (poison_published, valid_published): (bool, bool) = sqlx::query_as(
                        "SELECT EXISTS(SELECT 1 FROM game_world_highscore_rows WHERE character_id=$1),
                                EXISTS(SELECT 1 FROM game_world_highscore_rows WHERE character_id=$2)",
                    ).bind(Uuid::from_bytes(refused)).bind(Uuid::from_bytes(valid)).fetch_one(&h.pool).await?;
                    Ok(Observation {
                        poison: if poison_published { Disposition::Completed }
                                else if valid_published { Disposition::Parked }
                                else { Disposition::Pending },
                        valid: if valid_published { Disposition::Completed } else { Disposition::Pending },
                        poison_attempts: attempts.get(),
                    })
                },
            ).await?;
            worker_liveness::assert_allowlisted("highscore-source-cut", result, Violations::BLOCKED);
            Ok(())
        }).map_err(|error| error.to_string()))?
        .join().map_err(|_| "highscore liveness fixture panicked")?
        .map_err(Into::into)
}

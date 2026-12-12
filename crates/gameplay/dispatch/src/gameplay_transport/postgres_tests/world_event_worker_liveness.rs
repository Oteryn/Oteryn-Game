use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::worker_liveness::{self, Disposition, Item, Observation, Violations};
use super::world_event_fixtures::T94Bootstrap;
use super::{TestResult, maintain_ready};
use crate::durability::DurabilityError;
use crate::foundation::WorldId;
use sqlx::types::Uuid;
use std::cell::Cell;

#[test]
fn world_event_worker_liveness_parks_refused_binding_and_publishes_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "event_liveness", true, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = "oteryn:game:primary";
    h.root
        .t94_initialize(&authority, source, &mut T94Bootstrap)
        .await?;
    let poison = Uuid::from_bytes(id(90));
    let attempts = Cell::new(0);
    let result = worker_liveness::exercise(
        4,
        async |item| {
            maintain_ready(&h.root).await?;
            match item {
                Item::Poison => {
                    sqlx::query("INSERT INTO game_t94_bindings
                        (family,world_id,subject_id,approved,binding,checked_at)
                        VALUES('guild_season',$1,$2,true,convert_to('{}','UTF8'),-1)")
                        .bind(Uuid::from_bytes(*world.as_bytes())).bind(poison).execute(&h.pool).await?;
                }
                Item::Valid => {
                    h.root.t94_start_world(&authority, world, &Default::default(), source).await?;
                }
            }
            Ok(())
        },
        async || {
            maintain_ready(&h.root).await?;
            match h.root.t94_produce(&authority).await {
                Ok(_) => Ok(()),
                Err(DurabilityError::InvalidStoredState) => {
                    attempts.set(attempts.get() + 1);
                    Ok(())
                }
                Err(error) => Err(error.into()),
            }
        },
        async || {
            let (poison_pending, valid_completed): (bool, bool) = sqlx::query_as(
                "SELECT EXISTS(SELECT 1 FROM game_t94_bindings WHERE subject_id=$1 AND approved),
                        EXISTS(SELECT 1 FROM game_t94_publications p
                            JOIN game_t94_default_seasons s ON p.subject_id=s.season_id WHERE p.family='guild_season')",
            )
            .bind(poison)
            .fetch_one(&h.pool).await?;
            Ok(Observation {
                poison: if poison_pending { Disposition::Pending } else { Disposition::Parked },
                valid: if valid_completed { Disposition::Completed } else { Disposition::Pending },
                poison_attempts: attempts.get(),
            })
        },
    ).await?;
    assert!(attempts.get() > 0 || !result.poison_not_parked);
    worker_liveness::assert_allowlisted("world-event-binding", result, Violations::BLOCKED);
    Ok(())
}

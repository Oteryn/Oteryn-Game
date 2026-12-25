use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::worker_liveness::{self, Disposition, Item, Observation, Violations};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::last_position::AdmissionPosition;

#[test]
fn last_position_worker_liveness_discards_gone_actor_and_flushes_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "position_liveness", true, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let valid = deps.admitted.game_session_id;
    let poison = GameSessionId::decode(&id(49)).map_err(debug)?;
    let fence = current_fence(&owner, valid).await?;
    deps.bind_lease(fence.item_fence()).await?;
    deps.initialize(&owner).await;
    // A capture reads the live cell; an unplaced actor is `Gone` and never written.
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let result = worker_liveness::exercise(
        4,
        async |item| {
            let (session, actor) = match item {
                Item::Poison => {
                    let mut runtime = owner.runtime.lock().await;
                    let reserved = runtime.reserve_fresh_session(poison).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
                    runtime.remove_test_actor(actor).map_err(debug)?;
                    (poison, actor)
                }
                Item::Valid => (valid, deps.actor),
            };
            assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
            Ok(())
        },
        async || {
            maintain_ready(owner.root).await?;
            assert_eq!(owner.write_due_last_positions(true).await, 0);
            Ok(())
        },
        async || {
            let gone = owner
                .states
                .last_positions
                .tracked_actors()
                .iter()
                .all(|(session, _)| *session != poison);
            let written: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_last_positions
                     WHERE character_id=encode($1,'hex')::uuid)",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            Ok(Observation {
                poison: if gone {
                    Disposition::Parked
                } else {
                    Disposition::Pending
                },
                valid: if written {
                    Disposition::Completed
                } else {
                    Disposition::Pending
                },
                poison_attempts: 0,
            })
        },
    )
    .await?;
    assert_eq!(result, Violations::NONE);
    Ok(())
}

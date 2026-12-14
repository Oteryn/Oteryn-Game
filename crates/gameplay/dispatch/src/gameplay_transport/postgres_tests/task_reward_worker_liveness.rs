use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::qengine_kill_stories_fixtures::queue_death;
use super::worker_liveness::{self, Disposition, Observation, Violations};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::durability::CheckoutOutcome;
use crate::foundation::WorldId;
use crate::gameplay_transport::kill_reward::{AppendOutcome, TakeOutcome};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn task_reward_worker_discards_stale_lease_and_settles_current_death() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        // Uninitialized progression: admission binds it under the production policy.
        let h =
            Harness::create_with_admission_seed(admin, "task_reward_liveness", false, false).await?;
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
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("native generation")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        active
            .native_gameplay()
            .ok_or("native companion policies")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let session = deps.admitted.game_session_id;
    let fence = current_fence(&owner, session).await?;
    deps.bind_lease(fence.item_fence()).await?;
    // Without the admitted progression binding a reward settles as `no_progression_binding`.
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    assert!(owner.progression_binding(session).is_some());
    let generation = fence.character_lease_generation;
    let queue = owner.states.attack.lock().await.kills().clone();

    queue_death(&owner, &deps.admitted, "oteryn:creature.rat", 12).await?;
    let TakeOutcome::Taken(taken) = queue.take(session, generation) else {
        return Err("first captured reward".into());
    };
    let mut stale = taken.entry().cloned().ok_or("first queued reward")?;
    taken.finish();
    stale.facts.principal.lease_generation = generation
        .checked_sub(1)
        .ok_or("positive live lease generation")?;
    let refused = stale.facts.occurrence;
    let stale_target = stale.target;
    assert_eq!(queue.append(stale), AppendOutcome::Queued);
    // Reclaim the first death's encounter slot before the second, as `drain_deaths` does.
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(stale_target)
        .map_err(debug)?;

    let target = queue_death(&owner, &deps.admitted, "oteryn:creature.rat", 13).await?;
    let TakeOutcome::Taken(taken) = queue.take(session, generation) else {
        return Err("second captured reward".into());
    };
    let current = taken.entry().ok_or("second queued reward")?;
    assert_eq!(current.target, target);
    let valid = current.facts.occurrence;
    taken.requeue();
    assert_eq!(
        queue
            .core_head()
            .map_err(|()| "the reward queue is busy before the first tick")?
            .map(|(target, _, _)| target),
        Some(stale_target),
    );

    let result = worker_liveness::observe_bounded(
        4,
        async || {
            maintain_ready(owner.root).await?;
            let outcome = Box::pin(owner.task_board_lane_after_kills()).await;
            if let CheckoutOutcome::Failed(error) = outcome {
                return Err(error.into());
            }
            Ok(())
        },
        async || {
            let (stale_receipts, current_receipts): (i64, i64) = sqlx::query_as(
                "SELECT count(*) FILTER (WHERE bestiary_occurrence_id=$1),
                        count(*) FILTER (WHERE bestiary_occurrence_id=$2)
                 FROM game_character_bestiary_kill_receipts
                 WHERE bestiary_occurrence_id IN ($1,$2)",
            )
            .bind(sqlx::types::Uuid::from_bytes(refused))
            .bind(sqlx::types::Uuid::from_bytes(valid))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stale_receipts, 0, "the old lease never receives a reward");
            assert!(current_receipts <= 1, "the current reward settles once");
            Ok(Observation {
                poison: if queue.has_session(session) {
                    Disposition::Pending
                } else {
                    Disposition::Parked
                },
                valid: if current_receipts == 1 {
                    Disposition::Completed
                } else {
                    Disposition::Pending
                },
                poison_attempts: u64::try_from(stale_receipts)?,
            })
        },
    )
    .await?;
    assert_eq!(result, Violations::NONE);
    maintain_ready(owner.root).await?;
    assert!(matches!(
        Box::pin(owner.task_board_lane_after_kills()).await,
        CheckoutOutcome::Acquired(Some(_))
    ));
    Ok(())
}

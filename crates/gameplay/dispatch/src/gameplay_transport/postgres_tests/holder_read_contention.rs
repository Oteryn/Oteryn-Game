use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::soulpit_shared_entry_fixtures::{admit, prepare_source};
use super::{Dependencies, TestResult, id};
use crate::domain::CharacterId;
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::{DurabilityRoot, character_authority::CharacterAuthorityError};
use crate::gameplay_transport::{AdmissionRetryBudget, COMMAND_HOLDER_WINDOW};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use tokio::time::{Instant, timeout};

async fn foreground_read_during<T>(h: &Harness, owner: impl Future<Output = T>) -> TestResult<T> {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let character = CharacterId::from_bytes(id(41)).map_err(debug)?;
    let mut owner = pin!(DurabilityRoot::with_background_holder(owner));
    poll_fn(|cx| {
        assert!(owner.as_mut().poll(cx).is_pending());
        assert!(!h.root.is_ready(), "background read must own the holder");
        Poll::Ready(())
    })
    .await;

    let start = Instant::now();
    let budget = AdmissionRetryBudget::for_command(&h.root);
    let foreground = budget.retry_durability("holder_read_test", || async {
        h.root
            .read_current_character(&authority, character)
            .await
            .map_err(|error| match error {
                CharacterAuthorityError::Unavailable(error) => error,
                _ => crate::durability::DurabilityError::CommitRejected,
            })
    });
    let (foreground, result) = timeout(COMMAND_HOLDER_WINDOW, async {
        tokio::join!(biased; foreground, owner)
    })
    .await
    .map_err(|_| "background read held the holder past the command budget")?;
    assert_eq!(foreground?.character_id.as_bytes(), character.as_bytes());
    assert!(start.elapsed() < COMMAND_HOLDER_WINDOW);
    Ok(result)
}

#[test]
fn idle_equipment_and_promotion_reads_yield_to_foreground_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "holder_premium_reads", true, false)
            .await?;
        {
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let deps = Dependencies::new()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let fence = h
                .root
                .observe_current_gameplay_fence(&authority, deps.admitted.game_session_id, false)
                .await
                .map_err(debug)?
                .ok_or("active gameplay fence")?;

            // EXCLUSIVE admission locks conflict with this writer mode; the
            // foreground Character read does not need the admission relations.
            let mut gate = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ROW EXCLUSIVE MODE")
                .execute(&mut *gate).await?;
            let equipment = h
                .root
                .read_lifecycle_durable_facts(&authority, &h.node, &fence, [1; 32]);
            assert!(foreground_read_during(&h, equipment).await?.is_err());
            let promotion = h
                .root
                .read_promotion_for_session(&authority, &h.node, fence.item_fence());
            assert!(foreground_read_during(&h, promotion).await?.is_err());
            gate.rollback().await?;
        }
        h.cleanup().await
    })
}

#[test]
fn soulpit_discovery_yields_on_populated_and_empty_pages_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "holder_soulpit_read", true, false)
            .await?;
        {
            let evidence = prepare_source(&h).await?;
            let deps = Dependencies::new()?;
            let room = admit(&h, &deps, &evidence).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;

            // Model a costly repeat of the full history scan inside the same
            // transaction. Keep all actual history checks and locks in place.
            sqlx::raw_sql(
                "ALTER FUNCTION game_runtime_scope_assignment_history_valid()
                    RENAME TO holder_test_actual_history_valid;
                 CREATE FUNCTION game_runtime_scope_assignment_history_valid() RETURNS boolean
                 LANGUAGE plpgsql VOLATILE AS $$
                 BEGIN
                     IF current_setting('holder_test.slow_first_read', true) = 'yes'
                        OR current_setting('holder_test.history_read', true) = 'yes' THEN
                         PERFORM pg_sleep(1.5);
                     END IF;
                     PERFORM set_config('holder_test.history_read', 'yes', true);
                     RETURN holder_test_actual_history_valid();
                 END; $$;",
            )
            .execute(&h.pool)
            .await?;

            let owner = ActivityHandoffOwner::new(h.root.clone());
            let discovery = owner.active_soulpits(&authority, &h.node, deps.admitted.world_id, None);
            let result =
                foreground_read_during(&h, h.root.with_periodic_lock_budget(discovery)).await??;
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].handoff_id, room.handoff_id);

            // The next page is empty. Even a single global scan would
            // outlast the foreground budget on this pass.
            crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?
                .run(|holder, _| {
                    Box::pin(async move {
                        sqlx::query("SET holder_test.slow_first_read = 'yes'")
                            .execute(&mut **holder)
                            .await?;
                        Ok(())
                    })
                })
                .await?;
            let tail = owner.active_soulpits(
                &authority,
                &h.node,
                deps.admitted.world_id,
                Some(room.handoff_id),
            );
            assert!(
                foreground_read_during(&h, h.root.with_periodic_lock_budget(tail))
                    .await??
                    .is_empty()
            );
        }
        h.cleanup().await
    })
}

#[test]
fn logout_training_fence_retries_a_busy_holder_with_paused_time_postgres() -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use oteryn_gameplay_progression::loop_training::TrainingRates;
    use std::sync::Arc;

    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "holder_training_fence", true, false)
            .await?;
        {
            super::prepare_current_session(&h).await?;
            let deps = Dependencies::new()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = controller.active();
            let mut rates = TrainingRates::from_json(include_bytes!(
                "../../../../../../rulesets/training/crystal-201189f-v1.json"
            ))
            .map_err(debug)?;
            rates.enabled = true;
            Arc::get_mut(&mut owner.states)
                .ok_or("isolated training state")?
                .training
                .config = Some(Arc::new(rates));

            let store = FreshAdmissionStore::from_root(h.root.clone());
            let mut admitted = deps.admitted;
            let current = store.current_session(admitted.game_session_id).await?;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            assert!(
                owner
                    .training_release_store(store.clone(), &admitted, true)
                    .await
                    .is_some()
            );

            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            let mut logout_read = pin!(owner.training_release_store(store, &admitted, true));
            tokio::time::pause();
            let started = Instant::now();
            let waiting = poll_fn(|cx| Poll::Ready(logout_read.as_mut().poll(cx).is_pending())).await;
            assert_eq!(started.elapsed(), std::time::Duration::ZERO);
            assert!(waiting, "a busy holder must leave the logout fence read pending");
            tokio::time::advance(crate::gameplay_transport::RECONCILE_BACKOFF).await;
            let waiting = poll_fn(|cx| Poll::Ready(logout_read.as_mut().poll(cx).is_pending())).await;
            tokio::time::resume();
            assert!(waiting, "a still-busy holder must stay within the retry window");
            let (released, logout) = timeout(COMMAND_HOLDER_WINDOW, async {
                tokio::join!(held.run(|_, _| Box::pin(async { Ok(()) })), logout_read)
            })
            .await?;
            released?;
            assert!(logout.is_some());
        }
        h.cleanup().await
    })
}

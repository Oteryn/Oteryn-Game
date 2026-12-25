//! Holder contention must not turn the read-only appearance projection into a disconnect.
use super::*;
use crate::content::native_gameplay::test_support::cosmetics_fixture::{
    activated_with_optional_cosmetics, cosmetics_test_packet,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::appearance;
use std::future::Future;
use std::task::Poll;

#[test]
fn appearance_holder_busy_postgres_waits_without_runtime_locks_and_keeps_stale_refusal()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Scenario::Join))
}

#[test]
fn appearance_required_command_retries_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Scenario::Required))
}

#[test]
fn appearance_periodic_reports_storage_error_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Scenario::StorageDeadline))
}

#[test]
fn paced_step_waits_for_door_without_holding_other_owners_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Scenario::MovementDoor))
}

enum Scenario {
    Join,
    Required,
    StorageDeadline,
    MovementDoor,
}

fn scenario(scenario: Scenario) -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_appearance(admin, "appearance_holder_retry").await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let (controller, pin) =
            activated_with_optional_cosmetics(world, None, Some(&serde_json::to_vec(&packet)?));
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = controller.active();
        let actor = dependencies.actor;
        let session = dependencies.admitted.game_session_id;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        dependencies.initialize(&owner).await;
        let entity = appearance::EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        };
        let initial = owner
            .appearance_observation(actor, session, vec![entity])
            .await
            .ok_or("initial appearance projection")?;

        use crate::gameplay_transport::appearance_change::observation::ObservationError;
        match scenario {
            Scenario::Join => {}
            Scenario::Required => {
                {
                let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
                let mut projection = std::pin::pin!(owner.appearance_observation_projected_result(
                    actor, session, false, vec![entity], false,
                ));
                std::future::poll_fn(|context| {
                    assert!(projection.as_mut().poll(context).is_pending());
                    Poll::Ready(())
                }).await;
                assert!(owner.runtime.try_lock().is_ok());
                assert!(owner.states.spell_states.try_lock().is_ok());
                drop(holder);
                assert_projection(projection.await.map_err(debug)?, &initial);
                }
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            Scenario::MovementDoor => {
                use crate::gameplay_transport::paced_movement::FIELD_STEP_DOOR_WAIT;
                use crate::gameplay_transport::world_spatial::StepDirection;
                {
                    let door = owner.door.lock().await;
                    let waiting = std::sync::Arc::new(tokio::sync::Notify::new());
                    let step = FIELD_STEP_DOOR_WAIT.scope(
                        std::sync::Arc::clone(&waiting),
                        owner.ordinary_paced_step(actor, session, StepDirection::East, None, None),
                    );
                    tokio::pin!(step);
                    tokio::select! {
                        _ = waiting.notified() => {},
                        result = &mut step => return Err(format!("step ended before door wait: {result:?}").into()),
                    }
                    assert!(owner.runtime.try_lock().is_ok());
                    assert!(owner.states.spell_states.try_lock().is_ok());
                    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    let lane = owner.optional_spell_lane_permit();
                    tokio::pin!(lane);
                    std::future::poll_fn(|cx| {
                        assert!(matches!(lane.as_mut().poll(cx), Poll::Ready(Some(_))));
                        Poll::Ready(())
                    }).await;
                    drop(door);
                    let _ = step.await;
                }
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            Scenario::StorageDeadline => {
                let mut blocker = harness.pool.begin().await?;
                sqlx::query("LOCK TABLE game_character_recovery_admissions IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *blocker).await?;
                let result = owner.appearance_observation_projected_result(
                    actor, session, false, vec![entity], true,
                ).await;
                // A periodic refresh defers on a storage deadline; `Unavailable` would
                // disconnect the established observer.
                assert_eq!(result.err(), Some(ObservationError::HolderBusy));
                blocker.rollback().await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
        }

        // Reproduce the real monster-owner order: runtime, spell state, then holder.
        // The join's absolute deadline covers this existing owner turn and
        // the subsequent SQL. Its foreground demand starts before either wait.
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_background_semantic_pass())
            .map_err(debug)?;
        let started = tokio::time::Instant::now();
        let (projected, released) = fixture::join_two(
            crate::durability::with_holder_deadline(
                started + Duration::from_secs(3),
                owner.appearance_observation(actor, session, vec![entity]),
            ),
            async {
                tokio::time::sleep(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW + Duration::from_millis(200),
                )
                .await;
                drop(holder);
                assert!(matches!(
                    crate::gameplay_transport::fixture_checkout(owner.root.checkout_background_semantic_pass()),
                    Err(crate::durability::DurabilityError::RootNotReady)
                ));
                drop(states);
                drop(runtime);
                Ok::<(), Box<dyn std::error::Error>>(())
            },
        )
        .await;
        released?;
        assert!(started.elapsed() >= crate::gameplay_transport::COMMAND_HOLDER_WINDOW);
        assert_projection(
            projected.ok_or("appearance after existing monster owner")?,
            &initial,
        );

        // A busy holder without runtime guards reaches the typed retry path. That
        // wait must release both guards, and the returning holder cannot be stolen
        // by another background pass before the projection resumes.
        let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
        {
            let projected = owner.appearance_observation(actor, session, vec![entity]);
            let mut projected = std::pin::pin!(projected);
            std::future::poll_fn(|context| {
                assert!(projected.as_mut().poll(context).is_pending());
                Poll::Ready(())
            })
            .await;
            assert!(owner.runtime.try_lock().is_ok());
            assert!(owner.states.spell_states.try_lock().is_ok());
            tokio::time::sleep(Duration::from_millis(150)).await;
            drop(holder);
            assert!(matches!(
                crate::gameplay_transport::fixture_checkout(owner.root.checkout_background_semantic_pass()),
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
            assert_projection(
                projected
                    .await
                    .ok_or("appearance after busy holder return")?,
                &initial,
            );
        }
        drop(
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_background_semantic_pass())
                .map_err(debug)?,
        );

        // A runtime fence refusal remains final; holder availability is not
        // authority to publish a projection for a retired owner.
        owner.runtime.lock().await.retire_owner_cycle();
        assert!(
            owner
                .appearance_observation(actor, session, vec![entity])
                .await
                .is_none()
        );

        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn assert_projection(
    actual: crate::gameplay_transport::appearance_change::observation::Observation,
    expected: &crate::gameplay_transport::appearance_change::observation::Observation,
) {
    assert_eq!(actual.catalogue, expected.catalogue);
    assert_eq!(actual.bindings.len(), 1);
    assert_eq!(actual.bindings[0].entity, expected.bindings[0].entity);
    assert_eq!(actual.bindings[0].look, expected.bindings[0].look);
    assert_eq!(
        actual.bindings[0].root_revision,
        expected.bindings[0].root_revision
    );
    assert_eq!(
        actual.bindings[0].selection_revision,
        expected.bindings[0].selection_revision
    );
}


#[test]
fn forced_training_recognizes_receipt_installed_by_another_owner_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(training_adoption_scenario)
}

fn training_adoption_scenario() -> TestResult {
    use crate::gameplay_transport::actor_spell::{TRAINING_READBACK_BARRIER, TrainingSave};
    use oteryn_gameplay_progression::hit_training::SkillFamily;
    use std::sync::Arc;
    use tokio::sync::Notify;

    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "training_adopted_receipt", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let dependencies = Dependencies::new()?;
        let (generation, _) =
            death_ml_loss_composed_fixtures::production_generation_with_pin(
                dependencies.admitted.world_id,
                "content-1",
            )?;
        let active = generation.active().ok_or("activated generation")?;
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = Some(active);
        let actor = dependencies.actor;
        let session = dependencies.admitted.game_session_id;
        let character = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "current character fence")?
            .ok_or("current character fence")?
            .character_id;
        let build = owner
            .root
            .read_character_build_state(&authority, character)
            .await
            .map_err(debug)?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::from_key(build.vocation())
                                .ok_or("build vocation")?,
                            magic_level: u32::from(build.magic().0),
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .is_some()
            );
            assert!(states.load_owned_build(&runtime, actor, session, &build));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("actor")?
                .enable_owned_training(&build, formula)
                .map_err(debug)?;
        }


        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.get_mut(&runtime, actor, session).ok_or("actor")?
                .train_skill(SkillFamily::Sword, owner.owner_now().get(), formula, |_| 1)
                .map_err(debug)?;
        }
        {
            let barrier = Arc::new((Notify::new(), Notify::new()));
            let mut storage = harness.pool.begin().await?;
            sqlx::query("LOCK TABLE game_character_build_receipts IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *storage).await?;
            let saving = TRAINING_READBACK_BARRIER.scope(
                Arc::clone(&barrier),
                owner.save_spell_training(actor, session, true),
            );
            tokio::pin!(saving);
            let blocked = async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE relation = 'game_character_build_receipts'::regclass AND NOT granted)"
                    ).fetch_one(&harness.pool).await?;
                    if waiting {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            };
            tokio::select! {
                result = &mut saving => return Err(format!("save ended before its SQL lock wait: {result:?}").into()),
                result = blocked => result?,
            }
            assert!(owner.runtime.try_lock().is_ok());
            assert!(owner.states.spell_states.try_lock().is_ok());
            assert!(owner.revision_sequencer.try_acquire(character).is_some());
            storage.rollback().await?;
            tokio::select! {
                result = &mut saving => return Err(format!("save ended before readback: {result:?}").into()),
                () = barrier.0.notified() => {}
            }
            assert!(owner.adopt_committed_training_checkpoint(actor, session).await);
            let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_build_receipts")
                .fetch_one(&harness.pool).await?;
            barrier.1.notify_one();
            assert_eq!(saving.await, TrainingSave::Saved);
            let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_build_receipts")
                .fetch_one(&harness.pool).await?;
            assert_eq!(after, before);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

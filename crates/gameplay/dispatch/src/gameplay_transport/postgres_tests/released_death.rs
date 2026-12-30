//! NBREL-1: offline death must not trap an expired session behind its release fence.
use super::*;
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::durability::DurabilityRoot;
use crate::foundation::{CharacterId, CharacterLease, GameSessionState};
use crate::gameplay_transport::actor_spell::{FamiliarActorEnd, FamiliarLogoutSave};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, LogoutReply};
use crate::gameplay_transport::{FenceHold, FenceStep, TransitionFence};
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn grace_expiry_after_released_death_reaches_terminal_release() -> TestResult {
    scenario(Case::Release)
}

#[test]
fn settle_released_death_true_for_already_durable_death() -> TestResult {
    scenario(Case::AlreadyDurable)
}

#[test]
fn familiar_logout_save_returns_fenced_out_on_respawn_pending() -> TestResult {
    scenario(Case::Familiar)
}

#[test]
fn logout_of_a_dead_player_reaches_terminal_release() -> TestResult {
    scenario(Case::Logout)
}

/// About ten single checkouts in a row end in one settlement while other owners wait for the
/// write connection without a gap, also when the caller is background work.
#[test]
fn a_background_release_settles_a_death_behind_eight_waiting_owners_postgres() -> TestResult {
    scenario(Case::Crowded)
}

#[derive(Clone, Copy)]
enum Case {
    Crowded,
    Release,
    Logout,
    AlreadyDurable,
    Familiar,
}

fn scenario(case: Case) -> TestResult {
    kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let started = std::time::Instant::now();
        let (generation, pin) = death_ml_loss_composed_fixtures::production_generation_with_pin(
            fence(1)?.runtime_scope.world_id(),
            "content-1",
        )?;
        let h = Harness::create_with_admission_seed(admin, "released_death", false, false).await?;
        eprintln!(
            "NBREL_1_POSTGRES_STARTED server_version={}",
            sqlx::query_scalar::<_, String>("SHOW server_version")
                .fetch_one(&h.pool)
                .await?
        );
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let active = generation.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        track(&owner, &deps)?;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        admitted.item_fence = Some(
            death_ml_loss_composed_fixtures::current_fence(&owner, session)
                .await?
                .item_fence(),
        );
        let progression = owner
            .progression_binding(session)
            .ok_or("production progression binding")?;
        // Retain a familiar lifecycle owned by this session, as a prior summon would.
        {
            use crate::durability::character_familiar::{
                DurableFamiliarState, FamiliarLifecycleV2, FamiliarLifecycleWriter,
                FamiliarStateOccurrence, FamiliarStateRequest,
            };
            let fence = death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
            let before = DurableFamiliarState::default();
            let after = DurableFamiliarState {
                lifecycle: Some(FamiliarLifecycleV2 {
                    version: 2,
                    familiar_remaining_ms: 60_000,
                    open: true,
                    writer: FamiliarLifecycleWriter::from_fence(&fence).map_err(debug)?,
                    clean_end_game_session_id: None,
                }),
                lifecycle_epoch: 1,
                familiar_definition: Some("familiar".into()),
                familiar_revision: Some("1".into()),
                ..before.clone()
            };
            h.root
                .commit_character_familiar_state(
                    &authority,
                    &h.node,
                    fence,
                    FamiliarStateRequest {
                        occurrence: FamiliarStateOccurrence::from_bytes(id(119)).map_err(debug)?,
                        before,
                        after,
                        content_revision: progression.context.content.clone(),
                        policy_revision: progression.policy_revision.clone(),
                        policy_digest: native.source_digest(),
                    },
                )
                .await
                .map_err(debug)?;
        }
        // Fixture seeding above used the root directly, outside the owner sequencer.
        owner.revision_sequencer =
            crate::durability::character_revision_sequencer::CharacterRevisionSequencer::new()
                .into();
        if matches!(case, Case::Logout) {
            // The logout below writes offline training only when this admission can settle it.
            admitted.first_entry = FirstEntryOutcome::Positioned;
            owner.admit_loop_training(&mut admitted).await;
            assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
            assert_eq!(training_markers(&h).await?, ["offline_settlement"]);
        } else {
            // Record the same expired loss in the durable and runtime owners, then kill offline.
            deps.loss(&h, -1).await?;
        }
        let death = {
            let mut runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let hit = states
                .apply_creature_damage(
                    &mut runtime,
                    actor,
                    session,
                    100_000,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("lethal hit")?;
            assert_eq!(hit.damage.health_after, 0);
            states
                .player_death(&runtime, actor, session)
                .ok_or("offline death")?
        };
        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert_eq!(
            store.current_session(session).await?.session_state(),
            if matches!(case, Case::Logout) {
                GameSessionState::Active
            } else {
                GameSessionState::Reconnectable
            }
        );
        match case {
            Case::Logout => {
                let reply =
                    tokio::time::timeout(Duration::from_secs(10), owner.logout(admitted)).await;
                assert_eq!(
                    reply,
                    Ok(LogoutReply::Result(LogoutResult::Accepted)),
                    "the pending respawn must not keep a dead player's session"
                );
                assert_eq!(
                    store.current_session(session).await?.session_state(),
                    GameSessionState::Terminal
                );
                assert_eq!(pending(&h).await?, 1);
                assert_eq!(
                    training_markers(&h).await?,
                    ["offline_settlement"],
                    "a build that waits for its respawn gets no logout marker"
                );
                admit_and_consume(&h, &deps, &owner, &store).await?;
                assert_eq!(pending(&h).await?, 0);
            }
            Case::Crowded => {
                let served = AtomicU32::new(0);
                let busy = || DurabilityRoot::with_holder_owner(keep_busy(&h.root, &served));
                let settle = async {
                    while served.load(Ordering::Relaxed) < 8 {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    let others = served.load(Ordering::Relaxed);
                    let done = DurabilityRoot::with_background_holder(
                        owner.settle_released_death(actor, session, &mut None),
                    )
                    .await;
                    (done, served.load(Ordering::Relaxed) > others)
                };
                let crowd = async {
                    tokio::try_join!(
                        busy(),
                        busy(),
                        busy(),
                        busy(),
                        busy(),
                        busy(),
                        busy(),
                        busy()
                    )
                };
                let (done, contended) = tokio::select! {
                    settled = settle => settled,
                    ended = crowd => {
                        ended?;
                        return Err("the waiting owners ended".into());
                    }
                };
                assert!(done, "one call settles the death");
                assert!(contended, "the connection was not contended");
                assert_eq!(pending(&h).await?, 1);
            }
            Case::Release => {
                let released = tokio::time::timeout(
                    Duration::from_secs(10),
                    owner.release_after_grace(admitted),
                )
                .await;
                assert_eq!(
                    released,
                    Ok(GraceExpiryResult::Released),
                    "offline death must reach terminal release"
                );
                assert_eq!(
                    store.current_session(session).await?.session_state(),
                    GameSessionState::Terminal
                );
                assert_eq!(pending(&h).await?, 1);
                // A genuine successor admission owns placement and consumption under its new lease.
                admit_and_consume(&h, &deps, &owner, &store).await?;
                assert_eq!(pending(&h).await?, 0);
            }
            Case::AlreadyDurable | Case::Familiar => {
                assert!(owner.settle_released_death(actor, session, &mut None).await);
                assert!(
                    h.root
                        .reconcile_character_death(&authority, death.occurrence)
                        .await
                        .map_err(debug)?
                        .is_some()
                );
                assert_eq!(pending(&h).await?, 1);
                let mut hold = FenceHold::new(session, TransitionFence::GraceExpiry(1));
                assert!(matches!(
                    owner.fence_transition(actor, &mut hold, false, true).await,
                    FenceStep::Fenced
                ));
                match case {
                    Case::AlreadyDurable => {
                        // Retained pre-death checkpoint work must not run again under
                        // the release fence once this death already has a durable receipt.
                        {
                            use oteryn_gameplay_domain::domain::hireling::food::{
                                GourmetBuff, GourmetConditions,
                            };
                            crate::gameplay_transport::item_use::gourmet::remember(
                                &mut *owner.states.spell_states.lock().await,
                                actor,
                                session,
                                GourmetConditions {
                                    attributes: Some(GourmetBuff {
                                        item_id: 29408,
                                        remaining_ms: 1000,
                                    }),
                                    haste: None,
                                },
                                0,
                            );
                        }
                        // Another actor may own the lane while a new release call
                        // arrives. A durable death must not wait on death-flush work.
                        let _lane = owner
                            .spell_lane
                            .acquire()
                            .await
                            .map_err(|_| "spell lane unresolved")?;
                        let mut settled = None;
                        assert_eq!(
                            tokio::time::timeout(
                                Duration::from_secs(5),
                                owner.settle_released_death(actor, session, &mut settled)
                            )
                            .await,
                            Ok(true),
                            "durable death must bypass fenced prechecks",
                        );
                        assert_eq!(settled, Some(death));
                    }
                    Case::Familiar => {
                        use crate::durability::character_familiar::{
                            FamiliarStateOccurrence, FamiliarStateRequest,
                        };
                        use crate::durability::character_progression::CharacterProgressionError;
                        let fence = death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
                        let before = h
                            .root
                            .read_character_familiar_state(&authority, fence.character_id)
                            .await
                            .map_err(debug)?
                            .state()
                            .clone();
                        let mut after = before.clone();
                        after.lifecycle.as_mut().ok_or("familiar lifecycle")?.open = false;
                        assert!(
                            matches!(
                                h.root
                                    .commit_character_familiar_state(
                                        &authority,
                                        &h.node,
                                        fence,
                                        FamiliarStateRequest {
                                            occurrence: FamiliarStateOccurrence::from_bytes(id(
                                                121
                                            ))
                                            .map_err(debug)?,
                                            before,
                                            after,
                                            content_revision: progression.context.content.clone(),
                                            policy_revision: progression.policy_revision.clone(),
                                            policy_digest: native.source_digest(),
                                        },
                                    )
                                    .await,
                                Err(CharacterProgressionError::RespawnPending)
                            ),
                            "the real writer must refuse specifically because respawn is pending"
                        );
                        for _ in 0..2 {
                            let (save, writes) = owner
                                .test_familiar_clean_end_probe(
                                    owner.save_familiar_logout(
                                        actor,
                                        session,
                                        FamiliarActorEnd::GraceExpiry(1),
                                    ),
                                    None,
                                )
                                .await;
                            assert_eq!(writes, 1, "real PostgreSQL familiar clean-end attempt");
                            assert_eq!(save, FamiliarLogoutSave::FencedOut);
                            assert!(
                                owner
                                    .states
                                    .spell_states
                                    .lock()
                                    .await
                                    .pending_familiar_logouts
                                    .is_empty()
                            );
                        }
                    }
                    Case::Release | Case::Logout | Case::Crowded => {
                        return Err("unexpected release case".into());
                    }
                }
                owner.states.fence_holders.release(&mut hold);
            }
        }
        eprintln!(
            "NBREL_1_POSTGRES_EXECUTED elapsed_ms={}",
            started.elapsed().as_millis()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

/// One owner that always waits for the write connection with a place in its queue.
async fn keep_busy(root: &DurabilityRoot, served: &AtomicU32) -> TestResult {
    loop {
        let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
        let place = root.holder_waiter_by(deadline).ok_or("a queue place")?;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err("a waiting owner was never served".into());
            }
            root.wait_holder_turn(now, deadline).await;
            if let Ok(pass) =
                crate::gameplay_transport::fixture_checkout(root.checkout_semantic_pass())
            {
                pass.run(|_, _| {
                    Box::pin(async {
                        tokio::time::sleep(Duration::from_millis(2)).await;
                        Ok(())
                    })
                })
                .await?;
                served.fetch_add(1, Ordering::Relaxed);
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        drop(place);
    }
}

async fn pending(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn training_markers(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT cause FROM game_character_training_markers ORDER BY cause LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn admit_and_consume(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    store: &FreshAdmissionStore,
) -> TestResult {
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
    use crate::gameplay_transport::{AdmissionRetryBudget, canonical_uuid};
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut source = fresh_fixture::fresh::Source::appearance_observer(
        now,
        canonical_uuid(&id(40)),
        CharacterId::decode(&id(41)).map_err(debug)?,
    )?;
    source.current.character_lease_generation = 2;
    let keys: Vec<_> = source.rows.iter().map(|row| row.key.clone()).collect();
    source.rows = AdmissionGuardStore::from_root(h.root.clone())
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("released authority")?;
    let session = GameSessionId::decode(&id(120)).map_err(debug)?;
    let request = source.request_with_nonce(
        session,
        AuthenticatedTransportRefV1::decode(&[120; 16]).map_err(debug)?,
        Some((&canonical_uuid(&id(40)), &canonical_uuid(&id(41)))),
        now,
        Some([120; 32]),
    )?;
    assert!(matches!(
        store.commit(&request).await?,
        FreshAdmissionDurableOutcomeV1::Committed(_)
    ));
    let lease = store
        .current_session(session)
        .await?
        .current_character_lease();
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, lease)
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, actor, session).await;
    let budget = AdmissionRetryBudget::for_root(&session, &h.root);
    assert!(
        owner
            .consume_admitted_respawn(&budget, session, actor, None)
            .await
    );
    Ok(())
}

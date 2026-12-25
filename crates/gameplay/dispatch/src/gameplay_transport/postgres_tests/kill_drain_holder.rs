use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::{detect_parked_command, fixture_checkout};

#[test]
fn kill_drain_preserves_busy_from_boss_reconciliation() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("kill-drain-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "kill_drain_holder", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            let result = detect_parked_command(owner.drain_kill_rewards_typed(deps.admitted.game_session_id)).await;
            assert!(matches!(result, Ok(Err(_))), "busy boss reconciliation lost its holder error: {result:?}");
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

/// A refresh waits one turn for a held holder, and a kill settles although other owners queue
/// for every returned holder: a single attempt has no place in that order. One rival keeps its
/// ticket over all its passes and one holds the runtime lock during its pass, which outlasts
/// the short time a returned holder is kept for the settlement's next step.
#[test]
fn a_refresh_settles_a_kill_while_other_owners_queue_for_the_holder() -> TestResult {
    use super::kill_reward_e2e_fixtures::scenario_thread;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "kill_refresh_turn", false, false).await?;
        scenario_thread::with_fixture(h, contended_refresh).await
    })
}

async fn contended_refresh(h: &Harness) -> TestResult {
    use crate::durability::DurabilityRoot;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&super::id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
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
            .ok_or("native policies")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let session = deps.admitted.game_session_id;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    deps.bind_lease(fence.item_fence()).await?;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let queue = owner.states.attack.lock().await.kills().clone();
    let first = super::qengine_kill_stories_fixtures::queue_death(
        &owner,
        &deps.admitted,
        "oteryn:creature.rat",
        12,
    )
    .await?;
    super::maintain_ready(owner.root).await?;

    // Longer than one kill turn, and well inside the two seconds one pass may run.
    let held = super::house_transfer_fixtures::hold_holder(&h.root, Duration::from_millis(1_500))?;
    Box::pin(owner.refresh_kill_rewards(session)).await;
    assert!(
        !held.is_finished(),
        "one refresh must not wait for the whole hold"
    );
    assert!(queue.has_session(session), "a refused kill stays queued");
    held.await?.map_err(debug)?;

    let settled = AtomicBool::new(false);
    let rival = || {
        DurabilityRoot::with_holder_owner(async {
            while !settled.load(Ordering::Relaxed) {
                if let Ok(pass) = h.root.issue_ready_semantic_pass().await {
                    let _ = pass
                        .run(|_, _| {
                            Box::pin(async {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                                Ok(())
                            })
                        })
                        .await;
                }
                tokio::task::yield_now().await;
            }
        })
    };
    let keeper = DurabilityRoot::with_holder_owner(async {
        while !settled.load(Ordering::Relaxed) {
            let _ticket = h
                .root
                .holder_waiter_by(tokio::time::Instant::now() + Duration::from_secs(1));
            for _ in 0..4 {
                if let Ok(pass) = h.root.issue_ready_semantic_pass().await {
                    let _ = pass
                        .run(|_, _| {
                            Box::pin(async {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                                Ok(())
                            })
                        })
                        .await;
                }
                tokio::task::yield_now().await;
            }
        }
    });
    let locker = DurabilityRoot::with_holder_owner(async {
        while !settled.load(Ordering::Relaxed) {
            {
                let _runtime = owner.runtime.lock().await;
                tokio::time::sleep(Duration::from_millis(30)).await;
                if let Ok(pass) = fixture_checkout(h.root.checkout_semantic_pass()) {
                    let _ = pass
                        .run(|_, _| {
                            Box::pin(async {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                                Ok(())
                            })
                        })
                        .await;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let refreshes = DurabilityRoot::with_holder_owner(async {
        for _ in 0..8 {
            Box::pin(owner.refresh_kill_rewards(session)).await;
            if !queue.has_session(session) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        settled.store(true, Ordering::Relaxed);
    });
    tokio::join!(rival(), rival(), keeper, locker, refreshes);
    assert!(
        !queue.has_session(session),
        "the kill must settle while other owners queue for the holder"
    );
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_bestiary_kill_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, 1, "the kill is rewarded once");

    // The fixture's runtime has room for one creature.
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(first)
        .map_err(debug)?;
    // One round of the queue is now longer than one refresh: a place that ended with each
    // refresh would never reach its turn.
    super::qengine_kill_stories_fixtures::queue_death(
        &owner,
        &deps.admitted,
        "oteryn:creature.rat",
        13,
    )
    .await?;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let crowd: Vec<_> = (0..100)
        .map(|_| {
            let (root, stop) = (h.root.clone(), std::sync::Arc::clone(&stop));
            tokio::spawn(async move {
                while !stop.load(Ordering::Relaxed) {
                    if let Ok(pass) = root.issue_ready_semantic_pass().await {
                        let _ = pass
                            .run(|_, _| {
                                Box::pin(async {
                                    tokio::time::sleep(Duration::from_millis(20)).await;
                                    Ok(())
                                })
                            })
                            .await;
                    }
                    tokio::task::yield_now().await;
                }
            })
        })
        .collect();
    let started = tokio::time::Instant::now();
    DurabilityRoot::with_holder_owner(async {
        // The whole crowd waits before the kill asks for the first time.
        tokio::time::sleep(Duration::from_millis(500)).await;
        while queue.has_session(session) && started.elapsed() < Duration::from_secs(20) {
            Box::pin(owner.refresh_kill_rewards(session)).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    stop.store(true, Ordering::Relaxed);
    for rival in crowd {
        rival.await?;
    }
    assert!(
        !queue.has_session(session),
        "the kill queue keeps its place until it was served"
    );
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_bestiary_kill_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, 2, "the second kill is rewarded once");
    assert!(
        owner.states.kill_reward_turn.lock().await.is_none(),
        "a served kill queue gives its place back"
    );
    Ok(())
}

#[test]
fn ordinary_kill_parks_on_busy_holder_during_spell_lane_resolution() -> TestResult {
    use crate::gameplay_transport::kill_reward::BEFORE_ORDINARY_KILL_LANE;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use std::sync::Arc;
    use tokio::sync::Notify;

    super::kill_reward_e2e_fixtures::scenario_thread::run("ordinary-kill-lane-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "ordinary_kill_lane_holder", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&super::id(42)).map_err(debug)?;
            let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("native generation")?;
            let room = pin.qualified_room().clone();
            let deps = Dependencies::with_content(pin.into_channel_pin(), room, crate::spell::cast::v1_spell_book().map_err(debug)?)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
            deps.initialize(&owner).await;
            active.native_gameplay().ok_or("native policies")?.install_companion_policies(&mut *owner.runtime.lock().await).map_err(debug)?;
            let session = deps.admitted.game_session_id;
            let fence = owner.current_quest_fence_durable(session).await?.ok_or("current fence")?;
            let character = crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
            let lease = crate::foundation::CharacterLease::new(character, fence.character_lease_generation).map_err(debug)?;
            owner.runtime.lock().await.bind_attacker_lease(deps.actor, session, lease).map_err(debug)?;
            super::qengine_kill_stories_fixtures::queue_death(&owner, &deps.admitted, "oteryn:creature.rat", 12).await?;
            assert!(owner.states.attack.lock().await.kills().has_session(session));
            let mut trade = fence.item_fence();
            trade.character_id = crate::domain::CharacterId::from_bytes(super::id(73)).map_err(debug)?;
            trade.game_session_id = crate::foundation::GameSessionId::decode(&super::id(84)).map_err(debug)?;
            let binding = owner.runtime.lock().await.binding();
            owner.states.player_trades.retain_test_request(binding, trade)?;
            let barrier = Arc::new((Notify::new(), Notify::new()));
            let result = {
                let drain = BEFORE_ORDINARY_KILL_LANE.scope(Arc::clone(&barrier),
                    detect_parked_command(owner.drain_kill_rewards_typed(session)));
                tokio::pin!(drain);
                tokio::select! {
                    result = &mut drain => return Err(format!("settled before ordinary lane: {result:?}").into()),
                    () = barrier.0.notified() => {}
                }
                let held = fixture_checkout(h.root.checkout_semantic_pass())?;
                barrier.1.notify_one();
                let result = drain.await;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                result
            };
            assert!(matches!(result, Ok(Err(_)) | Err(_)), "ordinary kill lost holder contention during lane resolution: {result:?}");
            assert!(owner.states.attack.lock().await.kills().has_session(session));
            owner.states.player_trades.remove_test_request(trade.game_session_id)?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

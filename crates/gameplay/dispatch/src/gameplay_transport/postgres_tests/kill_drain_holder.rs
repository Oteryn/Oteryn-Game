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

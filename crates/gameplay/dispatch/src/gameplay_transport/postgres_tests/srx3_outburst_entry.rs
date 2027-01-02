//! Actual pinned Outburst BossLever enters through shared native command178.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::boss_encounter as wire;
#[test]
fn srx3_outburst_actual_source_bosslever_enters_private_native_party_room_postgres() -> TestResult {
    run_outburst_entry(Scenario::Contention)
}

#[test]
fn srx3_outburst_reproves_pad_roster_after_qualification_wait_postgres() -> TestResult {
    run_outburst_entry(Scenario::RosterChanged)
}

#[test]
fn srx3_outburst_historical_boost_clears_cooldown_at_later_reset_postgres() -> TestResult {
    run_outburst_entry(Scenario::HistoricalBoost)
}

#[test]
fn srx3_outburst_busy_lever_uses_legacy_refusal_postgres() -> TestResult {
    run_outburst_entry(Scenario::Busy)
}

#[derive(Clone, Copy)]
enum Scenario {
    Contention,
    RosterChanged,
    HistoricalBoost,
    Busy,
}

fn run_outburst_entry(scenario: Scenario) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run("srx3-outburst-entry", move || {
        run(async move |admin| {
            super::reset();
            // actions_outburst_lever.lua:7 is the actual first waiting tile, not
            // an invented chamber admission or an administrative actor movement.
            let source = PinnedActivitySourceRoom::CallbackOutburst;
            let scene = SourceScene::new(
                source,
                MovementLocalPosition {
                    x: 32207,
                    y: 31284,
                    floor: 14,
                },
            )?;
            let active = scene
                .controller
                .active()
                .ok_or("actual Outburst active generation")?;
            let native = active
                .native_gameplay()
                .ok_or("actual Outburst native closure")?;
            native
                .reward_table()
                .row("oteryn:creature.outburst")
                .map_err(|error| format!("actual Outburst reward row: {error:?}"))?;
            let revision = native
                .training_formula()
                .ok_or("actual Outburst formula")?
                .content_revision();
            active
                .qualify_outburst_activity_template(&scene.room, revision)
                .map_err(|error| format!("actual Outburst source template: {error:?}"))?;
            let deps = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(admin, "srx3_outburst_entry", false, false)
                .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, source)?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
            if matches!(scenario, Scenario::HistoricalBoost) {
                let world = owner.world_id;
                sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                  SELECT world_id,epoch.value,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,clock_timestamp(),reset_month
                  FROM game_world_reset_epochs CROSS JOIN generate_series(1,2) AS epoch(value)
                  WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
                    .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
                sqlx::query("INSERT INTO game_world_daily_boosts(world_id,reset_epoch,creature_key,boss_key)
                  VALUES(encode($1,'hex')::uuid,1,'fixture:creature','oteryn:creature.outburst'),
                        (encode($1,'hex')::uuid,2,'fixture:creature','oteryn:creature.arbaziloth')")
                    .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
                sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid")
                    .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
                owner.reset_epoch = 2;
            }
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    4,
                    6,
                    7,
                    10,
                    11,
                    15,
                    18,
                    23,
                    92,
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                ],
            )
            .ok_or("native Outburst capabilities")?;
            prepare_player(&h, &owner, &mut admitted, 2).await?;
            let destination = super::activity_runtime_fixtures::allocate_ready_instance(&h, 231).await?;
            let fence = admitted.item_fence.ok_or("Outburst source fence")?;
            let character = fence.character_id;
            let actor = admitted.runtime_actor.ok_or("Outburst source actor")?;
            if matches!(scenario, Scenario::Busy) {
                use crate::gameplay_transport::boss_activity::PRE_BOSS_PAD_QUALIFICATION;
                use crate::gameplay_transport::listener::{
                    RECONNECT_PAUSES, ReconnectCheckpoint, ReconnectPause,
                };
                use crate::gameplay_transport::logout::RetryBarrier;
                use std::rc::Rc;
                let result = {
                    let barrier = RetryBarrier::default();
                    let teardown = Rc::new(ReconnectPause::default());
                    let exchange = RECONNECT_PAUSES.scope(
                        vec![(ReconnectCheckpoint::ServeEnded, Rc::clone(&teardown))],
                        PRE_BOSS_PAD_QUALIFICATION.scope(
                            barrier.clone(),
                            super::boss_activity_fixtures::exchange(
                                &owner, &mut admitted, "oteryn:boss.outburst", false,
                            ),
                        ),
                    );
                    tokio::pin!(exchange);
                    tokio::select! {
                        result = &mut exchange => return Err(format!("lever completed before qualification: {result:?}").into()),
                        () = barrier.0.notified() => {}
                    }
                    super::boss_encounter_fixtures::maintain_ready(&owner).await?;
                    let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                    barrier.1.notify_one();
                    tokio::select! {
                        result = &mut exchange => return Err(format!("lever ended before teardown: {result:?}").into()),
                        () = teardown.reached.notified() => {}
                    }
                    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    teardown.proceed.notify_one();
                    exchange.await
                };
                let (_, reply, scope_switch) = result?;
                assert_eq!(reply, wire::BossActivityReply::Refused(wire::BossActivityRefusal::ContentUnavailable));
                assert!(scope_switch.is_none());
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            if matches!(scenario, Scenario::RosterChanged) {
                use crate::gameplay_transport::boss_activity::PRE_BOSS_PAD_QUALIFICATION;
                use crate::gameplay_transport::logout::RetryBarrier;
                let (reply, barrier) = {
                let hold = RetryBarrier::default();
                let mut frames = Vec::new();
                let enter = PRE_BOSS_PAD_QUALIFICATION.scope(
                    hold.clone(),
                    super::boss_activity_fixtures::exchange_capture(
                        &owner, &mut admitted, "oteryn:boss.outburst", false, &mut frames,
                    ),
                );
                tokio::pin!(enter);
                tokio::select! {
                    result = &mut enter => return Err(format!(
                        "Outburst ended before pad qualification: {result:?}",
                    ).into()),
                    () = hold.0.notified() => {}
                }
                {
                    let mut runtime = owner.runtime.lock().await;
                    let peer = crate::foundation::GameSessionId::decode(&super::fixture::id(110))
                        .map_err(debug)?;
                    let reserved = runtime.reserve_fresh_session(peer).map_err(debug)?;
                    let peer = runtime.commit_fresh_session(reserved).map_err(debug)?;
                    runtime.initialize_pinned_test_position(peer, MovementLocalPosition {
                        x: 32207, y: 31285, floor: 14,
                    }).map_err(debug)?;
                }
                hold.1.notify_one();
                let (_, reply, barrier) = enter.await?;
                (reply, barrier)
                };
                assert_eq!(reply, wire::BossActivityReply::Refused(wire::BossActivityRefusal::Position));
                assert!(barrier.is_none());
                let groups: i64 = sqlx::query_scalar("SELECT count(*) FROM game_activity_handoff_groups")
                    .fetch_one(&h.pool).await?;
                assert_eq!(groups, 0);
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            super::boss_activity_fixtures::seed_contention_move(&h).await?;
            sqlx::query("INSERT INTO game_character_boss_cooldowns
                         VALUES(encode($1,'hex')::uuid,'oteryn:boss.outburst',$3,encode($2,'hex')::uuid,0)")
                .bind(character.as_bytes().as_slice())
                .bind(super::fixture::id(91).as_slice())
                .bind(if matches!(scenario, Scenario::HistoricalBoost) { i64::MAX } else { 1_i64 })
                .execute(&h.pool).await?;
            let mut blocker = h.pool.begin().await?;
            sqlx::query(
                "SELECT 1 FROM game_character_boss_cooldowns
                 WHERE character_id=encode($1,'hex')::uuid AND boss_key='oteryn:boss.outburst' FOR UPDATE",
            ).bind(character.as_bytes().as_slice()).fetch_one(&mut *blocker).await?;
            let mut frames = Vec::new();
            let contention = super::boss_activity_fixtures::SqlContention::new("boss_pad_qualification");
            let (_, reply, barrier) = {
                let enter = contention.observe(super::boss_activity_fixtures::exchange_capture(
                    &owner, &mut admitted, "oteryn:boss.outburst", true, &mut frames,
                ));
                tokio::pin!(enter);
                let (source_free, destination_free) = tokio::select! {
                    result = &mut enter => return Err(format!("Outburst finished before its cooldown read: {result:?}").into()),
                    () = contention.retry() => {
                        // The NOWAIT read has observed the lock and returned its holder.
                        let instance = owner.activity_runtimes.get(destination, 1).ok_or("Outburst Instance")?;
                        let destination_free = instance.runtime.try_lock().is_ok();
                        (owner.runtime.try_lock().is_ok(), destination_free)
                    }
                };
                let move_item = super::boss_activity_fixtures::move_contention_item(&owner, actor, fence);
                tokio::select! {
                    result = &mut enter => return Err(format!("Outburst finished while the cooldown was locked: {result:?}").into()),
                    result = move_item => result?,
                }
                blocker.rollback().await?;
                contention.resume();
                assert!(source_free && destination_free, "Outburst cooldown reads must leave both runtime guards available");
                enter.await?
            };
            assert!(
                matches!(reply, wire::BossActivityReply::Accepted { .. }),
                "actual Outburst source lever must reach the production Instance handoff: {reply:?}"
            );
            assert!(barrier.is_some(), "actual native99 scope barrier");
            let fence = admitted
                .item_fence
                .ok_or("transferred source Outburst fence")?;
            assert_eq!(fence.runtime_scope, destination);
            assert!(matches!(destination, RuntimeScopeRefV1::Instance { .. }));
            let registered = owner
                .activity_runtimes
                .get(destination, fence.scope_ownership_generation.get())
                .ok_or("actual Outburst destination owner")?;
            let view = owner.runtime_view(&registered);
            let runtime = view.runtime.lock().await;
            let player = admitted.runtime_actor.ok_or("actual transferred Player")?;
            assert_eq!(
                runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: 32234,
                    y: 31292,
                    floor: 14
                }
            );
            let actors = runtime.positioned_actor_census().map_err(debug)?;
            assert_eq!(
                actors
                    .iter()
                    .filter(|entry| runtime
                        .matches_live_creature_identity(entry.0, b"oteryn:creature.outburst"))
                    .count(),
                1
            );
            assert_eq!(
                actors
                    .iter()
                    .filter(|entry| runtime.matches_live_creature_identity(
                        entry.0,
                        b"oteryn:creature.spark_of_destruction"
                    ))
                    .count(),
                4,
                "literal initial roster belongs to the committed source entry"
            );
            // The planned stop saves the elapsed Gift of Life cooldown of a player in an Instance.
            {
                let mut states = view.states.spell_states.lock().await;
                let state = states
                    .get_mut(&runtime, player, admitted.game_session_id)
                    .ok_or("spell state of the transferred player")?;
                let mut cooling =
                    crate::spell::cast::PlayerSpellState::new(state.character_facts(), 0, 0)
                        .ok_or("cooling player state")?;
                assert!(cooling.restore_wheel_gift(3_600_000_000, view.owner_now().get()));
                *state = cooling;
            }
            drop(runtime);
            let flush = crate::gameplay_transport::last_position::LastPositionFlush::default();
            flush.request();
            Box::pin(flush.serve(&owner)).await;
            assert!(
                h.root
                    .read_character_wheel_gift(&authority, fence.character_id)
                    .await?
                    > 0,
                "the shutdown write includes the Gift of an Instance player"
            );
            drop(view);
            drop(registered);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    });
    eprintln!(
        "SRX3_OUTBURST_ACTUAL_ENTRY_POSTGRES_CASE_EXECUTED duration={:?} passed={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

//! S15a, Crystal 201189f8: config.lua.dist:61 grants 10 seconds,
//! player.cpp:6434-6436 includes the deadline, and monster.cpp:1014 gates acquisition.
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::loop_monster_fixtures::fixture::{cell, dependencies, run_case};
use super::{Dependencies, FreshAdmissionStore, TestResult, prepare_current_session};
use crate::foundation::{ControlLossMark, GameSessionId, GameSessionState, WorldId};
use crate::gameplay_transport::connection::admit_frame;
use crate::gameplay_transport::monster_ai_cycle::melee_targets;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn s15a_ai_acquires_at_the_first_microsecond_after_login_protection() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        acquisition(harness, 10_000_000, Candidate::Protected).await?;
        acquisition(harness, 10_000_001, Candidate::Eligible).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED s15a_ai_acquires_at_the_first_microsecond_after_login_protection"
        );
        Ok(())
    })
}

#[test]
fn s15a_ai_excludes_unpositioned_disconnected_and_mismatched_candidates() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        acquisition(harness, 10_000_001, Candidate::Unpositioned).await?;
        acquisition(harness, 10_000_001, Candidate::Disconnected).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED s15a_ai_excludes_unpositioned_disconnected_and_mismatched_candidates"
        );
        Ok(())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Candidate {
    Protected,
    Eligible,
    Unpositioned,
    Disconnected,
}

async fn acquisition(harness: &Harness, time: u64, candidate: Candidate) -> TestResult {
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
    let active = controller.active().ok_or("active native generation")?;
    let (deps, rat) = dependencies(active, &pin)?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    let session = GameSessionId::decode(&id(60)).map_err(debug)?;
    let player = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let player = runtime
            .commit_fresh_session_at(reservation, 0)
            .map_err(debug)?;
        if candidate != Candidate::Unpositioned {
            runtime
                .initialize_source_pinned_lab_player_position(player, session, cell(3))
                .map_err(debug)?;
        }
        player
    };
    deps.initialize_player(&owner, player, session).await;
    if candidate == Candidate::Disconnected {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let attack = owner.states.attack.lock().await;
        let position = runtime.read_actor_position(player).map_err(debug)?;
        // A stale census can carry either half of a previously valid pair.
        for pair in [
            (player, deps.admitted.game_session_id),
            (deps.actor, session),
        ] {
            assert!(
                melee_targets(
                    &deps.room,
                    &runtime,
                    &states,
                    &attack,
                    &[(pair.0, position, Some(pair.1))],
                    time,
                )
                .is_empty(),
                "mismatched candidate {pair:?}"
            );
        }
        runtime
            .record_control_loss(
                player,
                session,
                ControlLossMark {
                    epoch: 1,
                    grace_deadline: 30,
                },
            )
            .map_err(debug)?;
    }

    if candidate == Candidate::Protected {
        assert!(owner.owner_now().get() < time);
        let target = EntityRef {
            identity: rat.placement_identity(),
            generation: rat.actor_local_generation(),
        };
        assert_eq!(
            owner
                .select_attack_target(player, session, 1, Some(target))
                .await,
            AttackIntentDisposition::Ok,
            "the login window permits the player's own attack"
        );
    }

    owner
        .drain_monster_melee_at(SemanticTimeMicros::from_micros(time))
        .await;
    let states = owner.states.spell_states.lock().await;
    let think = states
        .monster_melee
        .creature_ai
        .state(rat)
        .ok_or("live rat think state")?;
    assert_eq!(
        think.target(),
        (candidate == Candidate::Eligible).then_some(player),
        "acquisition of {candidate:?} at {time}"
    );
    Ok(())
}

#[test]
fn s15a_wire_login_keeps_client_health_until_the_rat_can_attack() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("s15a_wire_login", || {
        super::nx4_npc_presence_fixtures::with_harness("s15a_wire_login", true, async |harness| {
            wire_login(harness).await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED s15a_wire_login_keeps_client_health_until_the_rat_can_attack"
            );
            Ok(())
        })
    })
}

async fn wire_login(harness: &Harness) -> TestResult {
    use crate::gameplay_transport::actor_spell::observe_vitals;
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_session::{Admission, Session};
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    let evidence = RecoverySource::start(harness).await?;
    publish_runtime(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
    let active = controller.active().ok_or("active native generation")?;
    let (deps, rat) = dependencies(active, &pin)?;
    let channel_pin = deps.runtime.lock().await.content_pin().clone();
    super::e2e_mkt_rows::record_activation(harness, &channel_pin).await?;
    deps.runtime
        .lock()
        .await
        .remove_terminal_session(deps.admitted.game_session_id, deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    owner.evidence = &evidence.evidence;
    // This monster fixture hosts no offline training progression policy.
    std::sync::Arc::get_mut(&mut owner.states)
        .ok_or("unique channel states before serving")?
        .training
        .config = None;

    let clock = &owner.states.test_owner_time;
    clock.store(1_000_001, Relaxed);
    let grant = RecoverySource::fresh_token(91)?;
    let (server, client) = tokio::io::duplex(1 << 20);
    let (accepted, login) = tokio::sync::oneshot::channel();
    let serving = async {
        let mut server = server;
        let bootstrap = read_frame(&mut server).await?;
        let before = owner.owner_now().get();
        let admitted = admit_frame(&mut server, &bootstrap, &owner, &WireIdentifiers(91))
            .await
            .map_err(debug)?;
        let actor = admitted
            .runtime_actor
            .ok_or("wire admission omitted the player")?;
        harness.root.await_ready().await?;
        let current = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session(admitted.game_session_id)
            .await?;
        assert_eq!(current.session_state(), GameSessionState::Active);
        assert_eq!(
            current.current_transport(),
            admitted.controller.map(|binding| binding.transport)
        );
        let runtime = owner.runtime.lock().await;
        let player_position = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let monster_position = runtime.read_actor_position(rat).map_err(debug)?.position();
        assert_eq!(player_position.floor, monster_position.floor);
        assert_eq!(
            player_position
                .x
                .abs_diff(monster_position.x)
                .max(player_position.y.abs_diff(monster_position.y)),
            1
        );
        drop(runtime);

        accepted
            .send((actor, before, admitted.game_session_id))
            .map_err(|_| "client left during admission")?;
        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let driving = async {
        let mut client = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: grant.as_bytes(),
                client_build_id: "s15a-wire-pg",
                supported_capabilities: &[],
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let (actor, before, session) = login.await?;
        let full_health = client.actor_vitals().ok_or("join vitals")?.max_health;
        let deadline = before + 10_000_000;
        assert!(
            owner.owner_now().get() + 1_000_000 < deadline,
            "join must leave time for a protected AI pass"
        );
        for now in ((before + 1_000_000)..=deadline).step_by(1_000_000) {
            clock.store(now + 1, Relaxed);
            owner.drain_monster_melee().await;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let think = states
                .monster_melee
                .creature_ai
                .state(rat)
                .ok_or("protected rat think")?;
            assert_eq!(think.target(), None);
            assert_eq!(
                observe_vitals(&runtime, &states, actor, session).map(|(_, vitals)| vitals.health),
                Some(full_health)
            );
            assert_eq!(
                client.actor_vitals().map(|vitals| vitals.health),
                Some(full_health)
            );
            assert!(
                client
                    .take_events()
                    .iter()
                    .filter_map(oteryn_session::SessionEvent::actor_vitals)
                    .all(|delta| delta.value.health == full_health)
            );
        }
        for now in ((deadline + 1_000_000)..=(deadline + 25_000_000)).step_by(1_000_000) {
            clock.store(now + 1, Relaxed);
            owner.drain_monster_melee().await;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let (_, vitals) =
                observe_vitals(&runtime, &states, actor, session).ok_or("live actor vitals")?;
            let health = vitals.health;
            if health == full_health {
                continue;
            }
            assert_eq!(
                states
                    .monster_melee
                    .creature_ai
                    .state(rat)
                    .and_then(|think| think.target()),
                Some(actor)
            );
            drop(states);
            drop(runtime);
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let events = client.wait_for_events(Duration::from_secs(10)).await?;
                    for hit in events
                        .iter()
                        .filter_map(oteryn_session::SessionEvent::actor_vitals)
                    {
                        if hit.value.health < full_health {
                            assert!((1..=8).contains(&(full_health - hit.value.health)));
                            assert_eq!(hit.value.health, health);
                            assert_eq!(
                                client.actor_vitals().map(|vitals| vitals.health),
                                Some(health)
                            );
                            return Ok::<_, Box<dyn std::error::Error>>(());
                        }
                        assert_eq!(hit.value.health, full_health);
                    }
                }
            })
            .await??;
            return Ok(());
        }
        Err("client never applied a rat damage delta after the login window".into())
    };
    let (result, end) = tokio::time::timeout(Duration::from_secs(45), async {
        tokio::join!(Box::pin(driving), Box::pin(serving))
    })
    .await?;
    end?;
    result
}

async fn publish_runtime(harness: &Harness) -> TestResult {
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };

    let now = crate::gameplay_transport::unix_seconds().ok_or("admission clock")?;
    let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
    harness
        .root
        .publish_runtime_readiness(&harness.node, &publication)
        .await
        .map_err(debug)?;
    Ok(())
}

struct WireIdentifiers(u8);

impl crate::gameplay_transport::connection::ConnectionIdentifiers for WireIdentifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }
    fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
        crate::foundation::AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

#[test]
fn s15a_resume_and_stale_admission_retry_preserve_the_original_login_deadline() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("s15a_resume", || {
        super::nx4_npc_presence_fixtures::with_harness("s15a_resume", true, async |harness| {
            resume_after_lost_acceptance(harness).await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED s15a_resume_and_stale_admission_retry_preserve_the_original_login_deadline"
            );
            Ok(())
        })
    })
}

async fn resume_after_lost_acceptance(harness: &Harness) -> TestResult {
    use super::house_transfer_fixtures::resume_same_session;
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, FreshAdmissionAuthority,
    };
    use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap};
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    let evidence = RecoverySource::start(harness).await?;
    publish_runtime(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    deps.runtime
        .lock()
        .await
        .remove_terminal_session(deps.admitted.game_session_id, deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(harness, &authority);
    owner.evidence = &evidence.evidence;
    let grant = RecoverySource::fresh_token(91)?;
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: grant.as_bytes(),
        client_build_id: "s15a-resume-pg",
        supported_capabilities: &[],
    })
    .map_err(debug)?;

    let (mut server, unread) = tokio::io::duplex(1024 * 1024);
    let clock = &owner.states.test_owner_time;
    clock.store(1_000_001, Relaxed);
    let before = owner.owner_now().get();
    let first = admit_frame(&mut server, &bootstrap, &owner, &WireIdentifiers(91))
        .await
        .map_err(debug)?;
    let after = owner.owner_now().get();
    drop(unread);
    let player = first.runtime_actor.ok_or("fresh actor")?;
    let session = first.game_session_id;
    assert_eq!(
        owner.lose_control(first, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );

    {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime.current_player_monster_target_protection(player, session, before + 10_000_000),
            Ok(true),
            "control loss must retain the original login deadline"
        );
    }
    clock.store(before + 2_000_001, Relaxed);
    let token = RecoverySource::token(92)?;
    let resumed = resume_same_session(&owner, session, &token, 92, &[]).await?;
    let resumed_at = owner.owner_now().get();
    assert_eq!(resumed.runtime_actor, Some(player));
    assert_eq!(resumed.game_session_id, session);
    assert_eq!(
        resumed.continuity.connection_generation,
        first.continuity.connection_generation + 1
    );
    assert!(
        resumed_at + 4_000_000 < before + 10_000_000,
        "the reconnect window must end before the original login deadline"
    );
    assert!(!owner.command_controller_current(first).await);
    assert!(owner.command_controller_current(resumed).await);

    clock.store(before + 3_000_001, Relaxed);
    let (mut stale, _unread) = tokio::io::duplex(1024 * 1024);
    assert!(owner.owner_now().get() < before + 10_000_000);
    assert!(
        matches!(
            admit_frame(&mut stale, &bootstrap, &owner, &WireIdentifiers(93)).await,
            Err(ConnectionEnd::AdmissionRefused(_))
        ),
        "a replay from the old controller must be refused"
    );
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session(session)
        .await?;
    assert_eq!(current.session_state(), GameSessionState::Active);
    assert_eq!(
        current.current_transport(),
        resumed.controller.map(|binding| binding.transport)
    );
    assert_eq!(
        current.current_connection_generation().get(),
        resumed.continuity.connection_generation
    );
    let rows: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_durability_fresh_admission_receipts), \
                (SELECT count(*) FROM game_durability_reconnect_sessions)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        rows,
        (1, 1),
        "lost acceptance and retry commit one fresh admission"
    );
    let runtime = owner.runtime.lock().await;
    let attack = owner.states.attack.lock().await;
    let at = SemanticTimeMicros::from_micros;
    assert_eq!(
        attack.creature_target_protection(&runtime, player, session, at(before + 10_000_000)),
        Some(true),
        "the original login window survives after the separate reentry window is over"
    );
    assert_eq!(
        attack.creature_target_protection(&runtime, player, session, at(after + 10_000_001),),
        Some(false),
        "resume and stale admission replay must not renew login protection"
    );
    Ok(())
}

use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::source_boss_handoff_fixtures::with_step_peer;
use super::*;
use crate::foundation::{AuthenticatedTransportRefV1, FoundationProtocolError, GameSessionState};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ConnectionIdentifiers, ControlLossResult, FreshAdmissionAuthority,
    IDLE_LIVENESS, admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::attack::{
    AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
};
use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, encode_client_command};
use oteryn_session::{Recovery, Session};
use std::sync::atomic::Ordering;

const RESUMED_AT: u64 = 40_000_000;
const CAPABILITIES: &[u32] = &[6, 17];

struct ResumeTransport(AuthenticatedTransportRefV1);

impl ConnectionIdentifiers for ResumeTransport {
    fn game_session_id(&self) -> Option<GameSessionId> {
        None
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.0)
    }
}

#[test]
fn f_s15b_resumed_client_clears_target_and_can_retry_attack_at_four_seconds() -> TestResult {
    resume_case(
        Case::Client,
        "f_s15b_resumed_client_clears_target_and_can_retry_attack_at_four_seconds",
    )
}

#[test]
fn f_s15b_lost_resume_ack_replay_preserves_one_window_and_fences_old_generation() -> TestResult {
    resume_case(
        Case::LostAck,
        "f_s15b_lost_resume_ack_replay_preserves_one_window_and_fences_old_generation",
    )
}

#[test]
fn f_s15b_resumed_player_is_hidden_from_monster_melee_until_expiry() -> TestResult {
    resume_case(
        Case::MonsterMelee,
        "f_s15b_resumed_player_is_hidden_from_monster_melee_until_expiry",
    )
}

#[derive(Clone, Copy)]
enum Case {
    Client,
    LostAck,
    MonsterMelee,
}

fn resume_case(case: Case, name: &'static str) -> TestResult {
    run_case(async move |h| {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let (content, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = content.active().ok_or("active content")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let mut owner = deps.owner(h, &authority);
        owner.evidence = &recovery.evidence;
        if matches!(case, Case::MonsterMelee) {
            owner.active_generation = Some(active);
            owner.movement_cells = deps.room.movement_cells().into();
        }
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let mut original = AdmittedSession {
            first_entry: FirstEntryOutcome::Positioned,
            item_fence: crate::gameplay_transport::item_fence_of(
                store.current_session(session).await?,
            ),
            ..deps.admitted
        };
        original.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                CAPABILITIES,
            )
            .ok_or("attack capabilities")?;
        owner.states.command_ingress.admit(session);
        let target = EntityRef {
            identity: rat.placement_identity(),
            generation: deps
                .runtime
                .lock()
                .await
                .visible_entities()
                .creatures
                .iter()
                .find(|entry| entry.actor == rat)
                .ok_or("visible rat")?
                .generation,
        };
        owner
            .states
            .test_owner_time
            .store(1_000_001, Ordering::Relaxed);
        let (previous, next_command, last_sequence) =
            with_step_peer(&owner, original, async |mut peer| {
                let reply = peer.attack_target(Some(&target)).await?;
                assert_eq!(reply.disposition, AttackIntentDisposition::Ok);
                wait_for_target(&mut peer, Some(target)).await?;
                let next_command = peer.next_command_id();
                let last_sequence = peer.last_server_sequence();
                Ok((peer.disconnect(), next_command, last_sequence))
            })
            .await?;
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .combat_state(deps.actor, session, owner.owner_now())
                .target,
            Some(target)
        );
        original.continuity.next_command_id = next_command;
        original.continuity.server_sequence = last_sequence;
        if matches!(case, Case::MonsterMelee) {
            require_monster_damage(&owner, deps.actor, session, 10).await?;
        }
        assert_eq!(
            owner.lose_control(original, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Reconnectable
        );

        let token = RecoverySource::token(2)?;
        let transport = AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?;
        let identifiers = ResumeTransport(transport);
        owner
            .states
            .test_owner_time
            .store(RESUMED_AT + 1, Ordering::Relaxed);
        {
            let mut runtime = deps.runtime.lock().await;
            assert!(
                runtime
                    .restore_control_after_committed_reentry(deps.actor, session, 2, RESUMED_AT)
                    .is_err(),
                "the loss is for epoch 1"
            );
            assert!(
                runtime
                    .current_player_reentry_protection(deps.actor, session, RESUMED_AT)
                    .is_err(),
                "the failed restore leaves the actor without control"
            );
        }
        if matches!(case, Case::MonsterMelee) {
            let resumed = owner
                .resume(crate::gameplay_transport::connection::ResumeAttempt {
                    game_session_id: session,
                    recovery_material: token.as_bytes(),
                    transport,
                    last_applied_server_sequence: last_sequence,
                    supported_capabilities: CAPABILITIES,
                })
                .await
                .map_err(debug)?;
            assert_eq!(resumed.continuity.connection_generation, 2);
            let before = player_health(&owner, deps.actor, session).await?;
            for elapsed in [0, 1_000_000, 2_000_000, 3_000_000, 3_999_999] {
                tick_monster(&owner, RESUMED_AT + elapsed).await;
                assert_eq!(player_health(&owner, deps.actor, session).await?, before);
                let states = owner.states.spell_states.lock().await;
                assert!(
                    states
                        .monster_melee
                        .creature_ai
                        .native_melee_selection(rat, 0)
                        .is_none_or(|selection| selection.target != Some(deps.actor)),
                    "monster selected the resumed player at {elapsed} microseconds"
                );
            }
            require_monster_damage(&owner, deps.actor, session, 44).await?;
        } else if matches!(case, Case::LostAck) {
            let claim = encode_client_resume(&ClientResumeValue {
                game_session_id: session,
                reconnect_material: token.as_bytes(),
                last_applied_server_sequence: original.continuity.server_sequence,
                schema_revision: 1,
                client_build_id: "s15b-test",
                supported_capabilities: CAPABILITIES,
            })
            .map_err(debug)?;
            let (mut server, peer) = tokio::io::duplex(1 << 20);
            drop(peer);
            let resumed = match admit_frame(&mut server, &claim, &owner, &identifiers).await {
                Err(ConnectionEnd::AdmittedThenDisconnected(admitted)) => admitted,
                result => {
                    return Err(
                        format!("expected resume commit with lost ack, got {result:?}").into(),
                    );
                }
            };
            assert_eq!(resumed.runtime_actor, Some(deps.actor));
            assert_eq!(resumed.continuity.connection_generation, 2);

            owner
                .states
                .test_owner_time
                .store(RESUMED_AT + 1_000_001, Ordering::Relaxed);
            let (mut replay, _peer) = tokio::io::duplex(1 << 20);
            assert!(matches!(
                admit_frame(&mut replay, &claim, &owner, &identifiers).await,
                Err(ConnectionEnd::ResumeUnavailable)
            ));
            let durable = store.current_session(session).await?;
            assert_eq!(durable.current_connection_generation().get(), 2);
            assert_eq!(durable.current_transport(), Some(transport));

            let expiry = RESUMED_AT + 4_000_000;
            let runtime = deps.runtime.lock().await;
            assert_eq!(
                runtime.current_player_reentry_protection(deps.actor, session, expiry - 1),
                Ok(true)
            );
            assert_eq!(
                runtime.current_player_reentry_protection(deps.actor, session, expiry),
                Ok(false)
            );
            drop(runtime);
            owner
                .states
                .test_owner_time
                .store(expiry + 1, Ordering::Relaxed);

            let payload = encode_attack_target_intent(Some(&target)).map_err(debug)?;
            let stale = encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: resumed.continuity.next_command_id,
                    command_type: COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            let (mut server, mut peer) = tokio::io::duplex(1 << 20);
            write_frame(&mut peer, &stale).await?;
            let end = tokio::time::timeout(
                Duration::from_secs(10),
                serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS),
            )
            .await?;
            assert!(
                matches!(
                    end,
                    ConnectionEnd::AdmittedThenClosed(
                        _,
                        FoundationProtocolError::StaleConnectionGeneration
                    )
                ),
                "{end:?}"
            );
            assert_eq!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .combat_state(deps.actor, session, owner.owner_now())
                    .target,
                None
            );
        } else {
            let (mut server, client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let claim = read_frame(&mut server).await?;
                let resumed = admit_frame(&mut server, &claim, &owner, &identifiers)
                    .await
                    .map_err(debug)?;
                assert_eq!(resumed.runtime_actor, Some(deps.actor));
                assert_eq!(resumed.continuity.connection_generation, 2);
                Ok::<_, Box<dyn std::error::Error>>(
                    serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await,
                )
            };
            let driving = async {
                let mut peer = Session::resume(
                    client,
                    previous,
                    Recovery {
                        reconnect_material: token.as_bytes(),
                        schema_revision: 1,
                        client_build_id: "s15b-test",
                        deadline: Duration::from_secs(5),
                        appearance_items: None,
                    },
                )
                .await?;
                let first = peer.next_command_id();
                assert_eq!(
                    peer.combat_state().ok_or("resumed combat state")?.target,
                    None
                );
                // Crystal 201189f8 protocolgame.cpp:772 and config.lua.dist:61 use
                // a 10-second login delay. Oteryn grants 4 seconds on committed reconnect.
                owner
                    .states
                    .test_owner_time
                    .store(RESUMED_AT + 4_000_000, Ordering::Relaxed);
                let refused = peer.attack_target(Some(&target)).await?;
                assert_eq!(
                    (refused.command_id, refused.status, refused.disposition),
                    (
                        first,
                        CommandStatus::Accepted,
                        AttackIntentDisposition::ReentryProtected
                    )
                );
                assert_eq!(
                    peer.combat_state().ok_or("protected combat state")?.target,
                    None
                );
                assert_eq!(peer.next_command_id(), first + 1);

                owner
                    .states
                    .test_owner_time
                    .store(RESUMED_AT + 4_000_001, Ordering::Relaxed);
                let accepted = peer.attack_target(Some(&target)).await?;
                assert_eq!(
                    (accepted.command_id, accepted.status, accepted.disposition),
                    (
                        first + 1,
                        CommandStatus::Accepted,
                        AttackIntentDisposition::Ok
                    )
                );
                wait_for_target(&mut peer, Some(target)).await
            };
            let (served, driven) = tokio::time::timeout(
                Duration::from_secs(15),
                super::fixture::join_two(serving, driving),
            )
            .await?;
            driven?;
            assert!(matches!(
                served?,
                ConnectionEnd::AdmittedThenDisconnected(_)
            ));
        }
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn wait_for_target(
    peer: &mut Session<tokio::io::DuplexStream>,
    expected: Option<EntityRef>,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        while peer
            .combat_state()
            .is_none_or(|state| state.target != expected)
        {
            peer.wait_for_events(Duration::from_secs(5)).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    Ok(())
}

async fn tick_monster(owner: &ComposedFreshAdmission<'_, '_, '_>, now: u64) {
    owner
        .states
        .test_owner_time
        .store(now + 1, Ordering::Relaxed);
    owner
        .drain_monster_melee_at(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now))
        .await;
}

async fn player_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("live player spell state")?
        .vitals()
        .health)
}

async fn require_monster_damage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    start_second: u64,
) -> TestResult {
    let before = player_health(owner, actor, session).await?;
    // The source Rat can roll zero on a legal hit.
    for tick in start_second..start_second + 16 {
        tick_monster(owner, tick * 1_000_000).await;
        if player_health(owner, actor, session).await? < before {
            return Ok(());
        }
    }
    Err(format!("adjacent rat dealt no damage from owner second {start_second}").into())
}

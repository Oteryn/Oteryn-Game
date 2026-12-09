use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::*;
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionState};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::attack::{
    AttackIntentDisposition, decode_attack_intent_result, encode_attack_target_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command,
};
use std::sync::atomic::Ordering;

#[test]
fn f_s15b_resumed_peer_can_retry_attack_at_original_expiry_after_lost_ack() -> TestResult {
    run_case(async |h| {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let (content, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let (deps, rat) = dependencies(content.active().ok_or("active content")?, &pin)?;
        let mut owner = deps.owner(h, &authority);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let original = AdmittedSession {
            first_entry: FirstEntryOutcome::Positioned,
            item_fence: crate::gameplay_transport::item_fence_of(store.current_session(session).await?),
            ..deps.admitted
        };
        owner.states.command_ingress.admit(session);
        let target = EntityRef {
            identity: rat.placement_identity(),
            generation: deps.runtime.lock().await.visible_entities().creatures.iter()
                .find(|entry| entry.actor == rat).ok_or("visible rat")?.generation,
        };
        owner.states.test_owner_time.store(1_000_001, Ordering::Relaxed);
        assert_eq!(
            owner.attack_target(deps.actor, session, 1, Some(target)).await,
            AttackIntentDisposition::Ok
        );
        assert_eq!(
            owner.lose_control(original, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        assert_eq!(store.current_session(session).await?.session_state(), GameSessionState::Reconnectable);

        let token = RecoverySource::token(2)?;
        let transport = AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?;
        let claim = || ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport,
            last_applied_server_sequence: original.continuity.server_sequence,
            supported_capabilities: &[6, 17],
        };
        const RESUMED_AT: u64 = 2_000_000;
        owner.states.test_owner_time.store(RESUMED_AT + 1, Ordering::Relaxed);
        let resumed = owner.resume(claim()).await.map_err(debug)?;
        assert_eq!(resumed.runtime_actor, Some(deps.actor));
        assert_eq!(resumed.continuity.connection_generation, 2);

        // Drop the first acknowledgement and submit the exact same claim at a later owner time.
        owner.states.test_owner_time.store(RESUMED_AT + 1_000_001, Ordering::Relaxed);
        assert!(matches!(owner.resume(claim()).await, Err(AdmissionRefusal::Rejected)));
        let durable = store.current_session(session).await?;
        assert_eq!(durable.current_connection_generation().get(), 2);
        assert_eq!(durable.current_transport(), Some(transport));

        // Crystal 201189f8 protocolgame.cpp:772 and config.lua.dist:61 use the
        // 10-second login delay. Oteryn's committed reconnect instead uses 4 seconds.
        let (mut server, mut peer) = tokio::io::duplex(1 << 20);
        let exchange = async {
            let payload = encode_attack_target_intent(Some(&target)).map_err(debug)?;
            for (offset, elapsed, expected) in [
                (0, 3_999_999, AttackIntentDisposition::ReentryProtected),
                (1, 4_000_000, AttackIntentDisposition::Ok),
            ] {
                owner.states.test_owner_time.store(RESUMED_AT + elapsed + 1, Ordering::Relaxed);
                let command_id = resumed.continuity.next_command_id + offset;
                let command = encode_client_command(2, &ClientCommandValue {
                    command_id,
                    command_type: 11,
                    payload: &payload,
                }).map_err(debug)?;
                write_frame(&mut peer, &command).await?;
                loop {
                    let frame = read_frame(&mut peer).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(reply.command_id, command_id);
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        assert_eq!(decode_attack_intent_result(reply.payload).map_err(debug)?, expected);
                        break;
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let serving = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS);
        tokio::pin!(serving);
        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                result = exchange => result,
                end = &mut serving => Err(format!("connection ended before attack replies: {end:?}").into()),
            }
        }).await??;
        eprintln!("POSTGRES_CASE_COMPLETED f_s15b_resumed_peer_can_retry_attack_at_original_expiry_after_lost_ack");
        Ok(())
    })
}

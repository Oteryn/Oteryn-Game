use super::fixture::{Harness, debug, fence, id, join_two, pvp_source_death_fixture, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, reset};
use crate::domain::CharacterId;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::foundation::{CharacterLease, MessageType, decode_wire_envelope};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::{ComposedFreshAdmission, capabilities::SelectedCapabilities};
use oteryn_protocol_oteryn::attack::{self, AttackIntentDisposition};
use oteryn_protocol_oteryn::pvp_expert::{self as wire, ExpertFightModes, ExpertMode};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_begin,
    decode_snapshot_body, decode_snapshot_chunk_framing, encode_client_command,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const SUPPORTED: &[u32] = &[6, 17, 21, 87];
const DEADLINE: Duration = Duration::from_secs(8);

#[test]
fn f_s08_reconnect_recovers_lost_mode_and_death_results_and_fences_predecessor() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "s08_reconnect", true, false).await?;
                let result = reconnect(&h).await;
                h.cleanup().await?;
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED f_s08_reconnect_recovers_lost_mode_and_death_results_and_fences_predecessor");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "S08 reconnect thread panicked")?
        .map_err(Into::into)
}

async fn reconnect(h: &Harness) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery.evidence;
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let (current, _) = store.current_session_at(session).await?;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), SUPPORTED)
            .ok_or("expert capability selection")?;

    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies
         (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
         VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,
                '99902524e052f37574194466c2949c576e4ab269',session_user,'s08-reconnect')",
    ).bind(id(42).as_slice()).execute(&h.pool).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let requested = ExpertFightModes {
        expert: ExpertMode::YellowHand,
        ..ExpertFightModes::default()
    };
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let (ended, joined) = tokio::time::timeout(
        DEADLINE,
        join_two(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            async {
                let (_, last_applied) = joined_mode(&mut peer).await?;
                send_mode(&mut peer, admitted, 1, requested).await?;
                // The relay sees the accepted reply, but drops it before the logical client applies it.
                expect_mode_reply(&mut peer, CommandStatus::Accepted).await?;
                peer.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(last_applied)
            },
        ),
    )
    .await?;
    let last_applied = joined?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = ended else {
        return Err(format!("original controller ended with {ended:?}").into());
    };
    let resumed = resume(&owner, lost, last_applied, 2).await?;
    assert_eq!(resumed.runtime_actor, Some(actor));
    assert!(!owner.command_controller_current(lost).await);
    let (mut stale_server, mut stale_peer) = tokio::io::duplex(1 << 20);
    send_mode(
        &mut stale_peer,
        lost,
        lost.continuity.next_command_id,
        ExpertFightModes {
            expert: ExpertMode::RedFist,
            ..requested
        },
    )
    .await?;
    stale_peer.shutdown().await?;
    let end = tokio::time::timeout(
        DEADLINE,
        serve_admitted(&mut stale_server, lost, &owner, IDLE_LIVENESS),
    )
    .await?;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenControlLost(_) | ConnectionEnd::AdmittedThenDisconnected(_)
        ),
        "{end:?}"
    );
    assert!(owner.command_controller_current(resumed).await);
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let (ended, replayed) = tokio::time::timeout(
        DEADLINE,
        join_two(
            serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS),
            async {
                let (effective, _) = joined_mode(&mut peer).await?;
                assert_eq!(effective, requested);
                send_mode(&mut peer, resumed, 1, requested).await?;
                expect_mode_reply(&mut peer, CommandStatus::DuplicateReplay).await?;
                peer.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            },
        ),
    )
    .await?;
    replayed?;
    let ConnectionEnd::AdmittedThenDisconnected(lost_again) = ended else {
        return Err(format!("replacement controller ended with {ended:?}").into());
    };

    pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
    sqlx::query("INSERT INTO game_character_pvp_state (character_id, world_id) VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    pvp_source_death_fixture::seed_ledger(&h.pool, 41, 60, true, Some(1), "0 seconds").await?;
    let mut death = death_request(90)?;
    death.pvp_contributors = vec![PvpDeathContributor {
        character_id: CharacterId::from_bytes(id(60)).map_err(debug)?,
        kind: PvpContributorKind::Damage,
        unjustified: true,
    }];
    let before_replay = owner
        .root
        .read_current_gameplay_fence(owner.character, session)
        .await
        .map_err(debug)?
        .ok_or("replacement gameplay fence")?;
    let mut predecessor = fence(1)?;
    predecessor.character_lease_generation = 2;
    assert!(matches!(
        owner
            .settle_source_player_death(predecessor, death.clone(), None, None)
            .await,
        Err(CharacterProgressionError::AuthorityRejected)
    ));
    assert_eq!(consequences(&h.pool).await?, (0, 0, 0));
    let committed = owner
        .settle_source_player_death(before_replay, death.clone(), None, None)
        .await
        .map_err(debug)?;
    let recovered = resume(&owner, lost_again, resumed.continuity.server_sequence, 3).await?;
    let current = owner
        .root
        .read_current_gameplay_fence(owner.character, session)
        .await
        .map_err(debug)?
        .ok_or("death replay fence")?;
    assert_eq!(
        recovered.continuity.connection_generation,
        current.connection_generation.get()
    );
    assert_ne!(
        current.connection_generation,
        before_replay.connection_generation
    );
    assert_eq!(
        owner
            .settle_source_player_death(current, death, None, None)
            .await
            .map_err(debug)?,
        committed,
    );
    assert_eq!(consequences(&h.pool).await?, (1, 1000, 1));
    Ok(())
}

async fn consequences(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_unjustified_points),
                (SELECT COALESCE(sum(points_milli), 0) FROM game_character_unjustified_points),
                (SELECT count(*) FROM game_character_revenge_marks)",
    )
    .fetch_one(pool)
    .await?)
}

async fn resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    last_applied_server_sequence: u64,
    nonce: u8,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(nonce)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: token.as_bytes(),
            transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[nonce; 16])
                .map_err(debug)?,
            last_applied_server_sequence,
            supported_capabilities: SUPPORTED,
        })
        .await
        .map_err(debug)?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    Ok(resumed)
}

async fn joined_mode(peer: &mut tokio::io::DuplexStream) -> TestResult<(ExpertFightModes, u64)> {
    let mut body = Vec::new();
    let mut baseline = None;
    loop {
        let frame = read_frame(peer).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotBegin => {
                baseline = Some(
                    decode_snapshot_begin(envelope.payload())
                        .map_err(debug)?
                        .target_server_sequence,
                );
            }
            MessageType::SnapshotChunk => {
                let (_, bytes) =
                    decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
                body.extend_from_slice(bytes);
            }
            MessageType::SnapshotCommit => {
                let snapshot = decode_snapshot_body(&body).map_err(debug)?;
                let modes = snapshot
                    .iter()
                    .find(|domain| domain.domain_id == wire::STATE_DOMAIN_EXPERT_FIGHT_MODES)
                    .ok_or("missing expert fight modes on join")?;
                return Ok((
                    wire::decode_expert_fight_modes(modes.payload).map_err(debug)?,
                    baseline.ok_or("missing snapshot declaration")?,
                ));
            }
            _ => {}
        }
    }
}

async fn send_mode(
    peer: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    state: ExpertFightModes,
) -> TestResult {
    write_frame(
        peer,
        &encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: wire::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                payload: &wire::encode_expert_fight_modes(&state),
            },
        )
        .map_err(debug)?,
    )
    .await?;
    Ok(())
}

async fn expect_mode_reply(
    peer: &mut tokio::io::DuplexStream,
    status: CommandStatus,
) -> TestResult {
    loop {
        let frame = read_frame(peer).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!((reply.command_id, reply.status), (1, status));
            assert_eq!(
                attack::decode_attack_intent_result(reply.payload).map_err(debug)?,
                AttackIntentDisposition::Ok
            );
            return Ok(());
        }
    }
}

use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, GameSessionId, GameSessionState, WorldId,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
    FreshAdmissionAuthority, admit_frame,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_protocol_oteryn::recovery::{
    ClientResumeValue, decode_resume_prepared, encode_client_resume,
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, MessageType, decode_wire_envelope, encode_client_bootstrap,
};
use sha2::{Digest, Sha256};
use std::time::Duration;

const FRESH_TRANSPORT: u8 = 91;

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Issue,
    Reconnect,
    Replay,
    Expiry,
    OtherWorld,
    Rotate,
    Logout,
    Kick,
    Death,
    Shutdown,
}

#[test]
fn fresh_acceptance_issues_fast_reconnect_material_postgres() -> TestResult {
    scenario(Case::Issue)
}

#[test]
fn fast_reconnect_commits_prepared_successor_postgres() -> TestResult {
    scenario(Case::Reconnect)
}

#[test]
fn fast_reconnect_refuses_predecessor_replay_without_changing_fence_postgres() -> TestResult {
    scenario(Case::Replay)
}

#[test]
fn fast_reconnect_refuses_expired_proof_without_changing_fence_postgres() -> TestResult {
    scenario(Case::Expiry)
}

#[test]
fn fast_reconnect_refuses_other_world_without_changing_fence_postgres() -> TestResult {
    scenario(Case::OtherWorld)
}

#[test]
fn fast_reconnect_rotates_again_after_a_second_loss_postgres() -> TestResult {
    scenario(Case::Rotate)
}

#[test]
fn fast_reconnect_logout_keeps_expiry_and_fences_terminal_session_postgres() -> TestResult {
    scenario(Case::Logout)
}

#[test]
fn fast_reconnect_kick_keeps_expiry_and_fences_terminal_session_postgres() -> TestResult {
    scenario(Case::Kick)
}

#[test]
fn fast_reconnect_death_keeps_current_proof_expiry_postgres() -> TestResult {
    scenario(Case::Death)
}

#[test]
fn fast_reconnect_shutdown_keeps_expiry_and_refuses_input_postgres() -> TestResult {
    scenario(Case::Shutdown)
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "spine_reconnect_issue", true, false)
                .await?;
        let result: TestResult = async {
            let evidence = RecoverySource::start(&harness).await?;
            let now = crate::gameplay_transport::unix_seconds().ok_or("admission clock")?;
            let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
            runtime.rows.retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
            harness.root.publish_runtime_readiness(&harness.node, &publication).await.map_err(debug)?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let mut owner = dependencies.owner(&harness, &authority);
            owner.evidence = &evidence.evidence;
            std::sync::Arc::get_mut(&mut owner.states).ok_or("unique test Channel state")?
                .game_reconnect_key = Some(std::sync::Arc::new(
                    crate::gameplay_transport::game_reconnect_key::GameReconnectKey::from_seed([79; 32]),
                ));
            let grant = RecoverySource::fresh_token(FRESH_TRANSPORT)?;
            let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: grant.as_bytes(),
                client_build_id: "fast-reconnect-pg",
                supported_capabilities: &[],
            }).map_err(debug)?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let admitted = admit_frame(&mut server, &bootstrap, &owner, &Identifiers(FRESH_TRANSPORT))
                .await
                .map_err(debug)?;
            let bytes = read_frame(&mut client).await?;
            let acceptance = decode_wire_envelope(&bytes).map_err(debug)?;
            assert_eq!(acceptance.message_type(), MessageType::ServerAccepted);
            eprintln!("PG_EXECUTED spine_reconnect_issue");
            let material = acceptance.reconnect_material().map_err(debug)?.ok_or("ServerAccepted has no proof")?;
            let expiry = assert_stored_hash(&harness, admitted, material).await?;
            if case == Case::Issue {
                return Ok(());
            }
            if !matches!(case, Case::Logout | Case::Kick | Case::Death) {
                record_loss(&owner, admitted).await;
            }
            match case {
                Case::Logout => {
                    let _ = owner.logout(admitted).await;
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused_in_state(&harness, &owner, admitted, material, 92, GameSessionState::Terminal).await?;
                }
                Case::Kick => {
                    let signing = super::staff_fixtures::Signing::new()?;
                    harness.seed_pvp_target().await?;
                    super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&harness).await?;
                    signing.bootstrap(&harness).await?;
                    let issuer = super::FreshAdmissionStore::from_root(harness.root.clone())
                        .current_session(GameSessionId::decode(&id(110)).map_err(debug)?)
                        .await?;
                    super::staff_fixtures::authorized_kick(
                        &signing,
                        &harness,
                        &authority,
                        crate::gameplay_transport::item_fence_of(issuer).ok_or("staff issuer fence")?,
                        98,
                    ).await?;
                    assert_eq!(owner.release_staff_session(admitted).await,
                        crate::gameplay_transport::connection::GraceExpiryResult::Released);
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused_in_state(&harness, &owner, admitted, material, 92, GameSessionState::Terminal).await?;
                }
                Case::Death => {
                    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
                    let session = admitted.game_session_id;
                    let death = {
                        let mut runtime = owner.runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        states.apply_creature_damage(
                            &mut runtime, actor, session, 100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()),
                        ).ok_or("lethal damage")?;
                        states.player_death(&runtime, actor, session).ok_or("death occurrence")?
                    };
                    assert!(matches!(owner.settle_death(actor, session, death, false).await.0,
                        crate::gameplay_transport::SessionDeath::Durable));
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                }
                Case::Shutdown => {
                    let flush = crate::gameplay_transport::last_position::LastPositionFlush::default();
                    flush.request();
                    tokio::time::timeout(Duration::from_secs(10), flush.serve(&owner)).await?;
                    assert_eq!(assert_stored_hash(&harness, admitted, material).await?, expiry);
                    refused(&harness, &owner, admitted, material, 92).await?;
                }
                Case::Expiry => {
                    use crate::gameplay_transport::game_reconnect_key::{ProofSession, VALIDITY_SECONDS};
                    let (current, database_now) = super::FreshAdmissionStore::from_root(harness.root.clone())
                        .current_session_at(admitted.game_session_id).await?;
                    let key = owner.states.game_reconnect_key.as_ref().ok_or("reconnect signer")?;
                    let expired = key.issue(ProofSession {
                        session: admitted.game_session_id,
                        character: current.commit().character_id(),
                        world: current.commit().world_id(),
                        generation: current.current_connection_generation(),
                    }, database_now - VALIDITY_SECONDS).ok_or("expired proof fixture")?;
                    let digest: [u8; 32] = Sha256::digest(&expired.bytes).into();
                    sqlx::query("UPDATE game_durability_reconnect_sessions SET reconnect_proof_hash=$2, reconnect_proof_expires_at=$3 WHERE game_session_id=encode($1,'hex')::uuid")
                        .bind(admitted.game_session_id.as_bytes().as_slice())
                        .bind(digest.as_slice())
                        .bind(expired.expires_at)
                        .execute(&harness.pool).await?;
                    refused(&harness, &owner, admitted, &expired.bytes, 92).await?;
                }
                Case::OtherWorld => {
                    let mut wrong = owner.clone();
                    wrong.world_id = WorldId::decode(&id(99)).map_err(debug)?;
                    refused(&harness, &wrong, admitted, material, 92).await?;
                    reconnect(&owner, admitted, material, 93).await?;
                }
                Case::Reconnect | Case::Replay | Case::Rotate => {
                    let (resumed, successor) = reconnect(&owner, admitted, material, 92).await?;
                    assert_stored_hash(&harness, resumed, &successor).await?;
                    if case == Case::Replay || case == Case::Rotate {
                        record_loss(&owner, resumed).await;
                        if case == Case::Replay {
                            refused(&harness, &owner, resumed, material, 93).await?;
                        }
                        let (again, newest) = reconnect(&owner, resumed, &successor, 94).await?;
                        assert_stored_hash(&harness, again, &newest).await?;
                    }
                }
                Case::Issue => {}
            }
            eprintln!("PG_EXECUTED spine_reconnect_assertions");
            Ok(())
        }.await;
        let cleanup = harness.cleanup().await;
        result?;
        cleanup
    })
}

fn resume_frame(admitted: AdmittedSession, proof: &[u8]) -> TestResult<Vec<u8>> {
    encode_client_resume(&ClientResumeValue {
        game_session_id: admitted.game_session_id,
        reconnect_material: proof,
        last_applied_server_sequence: admitted.continuity.server_sequence,
        schema_revision: 1,
        client_build_id: "fast-reconnect-pg",
        supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)
}

async fn record_loss(owner: &impl FreshAdmissionAuthority, admitted: AdmittedSession) {
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
}

async fn assert_stored_hash(
    harness: &Harness,
    admitted: AdmittedSession,
    proof: &[u8],
) -> TestResult<i64> {
    let (hash, expiry): (Vec<u8>, i64) = sqlx::query_as(
        "SELECT reconnect_proof_hash, reconnect_proof_expires_at FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid AND reconnect_proof_generation=$2::text::numeric AND reconnect_proof_channel_id=encode($3,'hex')::uuid",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(admitted.continuity.connection_generation.to_string())
    .bind(admitted.channel_id.as_bytes().as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(hash, Sha256::digest(proof).to_vec());
    Ok(expiry)
}

async fn refused(
    harness: &Harness,
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
) -> TestResult {
    refused_in_state(
        harness,
        owner,
        admitted,
        proof,
        transport,
        GameSessionState::Reconnectable,
    )
    .await
}

async fn refused_in_state(
    harness: &Harness,
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
    state: GameSessionState,
) -> TestResult {
    let store = super::FreshAdmissionStore::from_root(harness.root.clone());
    let before = store.current_session(admitted.game_session_id).await?;
    assert_eq!(before.session_state(), state);
    let frame = resume_frame(admitted, proof)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let result = admit_frame(&mut server, &frame, owner, &Identifiers(transport)).await;
    assert!(matches!(result, Err(ConnectionEnd::ResumeUnavailable)));
    assert_eq!(
        store.current_session(admitted.game_session_id).await?,
        before
    );
    Ok(())
}

async fn reconnect(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    proof: &[u8],
    transport: u8,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let first = resume_frame(admitted, proof)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let server = async move {
        admit_frame(&mut server, &first, owner, &Identifiers(transport))
            .await
            .map_err(debug)
    };
    let client = async {
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), MessageType::ServerResumePrepared);
        let prepared = decode_resume_prepared(frame.payload()).map_err(debug)?;
        assert_eq!(prepared.game_session_id, admitted.game_session_id);
        assert_eq!(
            prepared.candidate_generation,
            admitted.continuity.connection_generation + 1
        );
        assert!(prepared.reconnect_material != proof);
        write_frame(&mut client, &resume_frame(admitted, proof)?).await?;
        let repeated = read_frame(&mut client).await?;
        assert!(
            bytes == repeated,
            "same transport must receive the same prepared candidate"
        );
        let commit = resume_frame(admitted, prepared.reconnect_material)?;
        write_frame(&mut client, &commit).await?;
        let bytes = read_frame(&mut client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), MessageType::ServerResumeAccepted);
        let rotated = frame
            .reconnect_material()
            .map_err(debug)?
            .ok_or("rotated proof")?;
        assert!(rotated == prepared.reconnect_material);
        Ok::<_, Box<dyn std::error::Error>>(rotated.to_vec())
    };
    let (resumed, rotated) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(server, client)
    })
    .await?;
    let resumed = resumed?;
    assert_eq!(resumed.game_session_id, admitted.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    Ok((resumed, rotated?))
}

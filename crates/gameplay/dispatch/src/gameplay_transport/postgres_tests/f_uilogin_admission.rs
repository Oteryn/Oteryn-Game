use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
use super::{Dependencies, FreshAdmissionStore, TestResult};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError, GameSessionId,
    GameSessionState,
};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
    FreshAdmissionAuthority, IDLE_LIVENESS, LogoutReply, admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, encode_client_bootstrap, encode_protocol_error,
};
use tokio::io::AsyncReadExt;

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

enum Entry {
    Playable,
    Malformed,
    Expired,
    QueueFull,
    LostAcceptance,
}

#[test]
fn f_uilogin_commits_one_active_session_before_publishing_playable_snapshot() -> TestResult {
    admission_case(
        "f_uilogin_commits_one_active_session_before_publishing_playable_snapshot",
        Entry::Playable,
    )
}

#[test]
fn f_uilogin_malformed_bootstrap_refuses_before_creating_a_session() -> TestResult {
    admission_case(
        "f_uilogin_malformed_bootstrap_refuses_before_creating_a_session",
        Entry::Malformed,
    )
}

#[test]
fn f_uilogin_expired_grant_refuses_without_creating_a_session() -> TestResult {
    admission_case(
        "f_uilogin_expired_grant_refuses_without_creating_a_session",
        Entry::Expired,
    )
}

#[test]
fn f_uilogin_full_wait_queue_refuses_without_creating_a_session() -> TestResult {
    admission_case(
        "f_uilogin_full_wait_queue_refuses_without_creating_a_session",
        Entry::QueueFull,
    )
}

#[test]
fn f_uilogin_lost_acceptance_consumes_grant_once_and_refuses_replay() -> TestResult {
    admission_case(
        "f_uilogin_lost_acceptance_consumes_grant_once_and_refuses_replay",
        Entry::LostAcceptance,
    )
}

fn admission_case(name: &'static str, entry: Entry) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_uilogin_admission", true, false).await?;
        let result: TestResult = async {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            let seconds = i64::try_from(now)?;
            let _clock = FrozenAdmissionClock::install(&h, seconds).await?;
            let evidence = RecoverySource::start_at(&h, Some(now)).await?;
            let mut runtime = super::fresh_fixture::fresh::Source::new(seconds)?;
            runtime
                .rows
                .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication =
                AdmissionAuthorityPublicationV1::prepare(&runtime, seconds).map_err(debug)?;
            h.root
                .publish_runtime_readiness(&h.node, &publication)
                .await
                .map_err(debug)?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let mut owner = dependencies.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            let mut peer = Identifiers(91);
            let grant = race_grant(if matches!(entry, Entry::Expired) {
                now - 120
            } else {
                now
            })?;
            let mut frame = encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: grant.as_bytes(),
                client_build_id: "native-login-pg",
                supported_capabilities: &[],
            })
            .map_err(debug)?;

            let expected = match entry {
                Entry::Playable => {
                    use oteryn_session::{Admission, Session};
                    use std::time::Duration;

                    let (mut server, client) = tokio::io::duplex(1 << 20);
                    let serving = async {
                        let bootstrap = read_frame(&mut server).await?;
                        let admitted = admit_frame(&mut server, &bootstrap, &owner, &peer)
                            .await
                            .map_err(debug)?;
                        let end =
                            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                        assert!(
                            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                            "{end:?}"
                        );
                        Ok::<(), Box<dyn std::error::Error>>(())
                    };
                    let joining = async {
                        let session = Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                                admission_material: grant.as_bytes(),
                                client_build_id: "native-login-pg",
                                supported_capabilities: &[],
                                deadline: Duration::from_secs(30),
                            },
                        )
                        .await?;
                        let snapshot = session.join_snapshot();
                        let expected = peer.game_session_id().ok_or("fixture session ID")?;
                        assert_eq!(snapshot.game_session_id, expected);
                        assert!(snapshot.world_spatial_revision > 0);
                        let door = owner
                            .observe_world_object_overlay()
                            .await
                            .ok_or("qualified entry-room door overlay")?;
                        assert_eq!(snapshot.world_object_overlay_revision, door.revision);
                        assert_eq!(snapshot.world_object_overlay, [door]);
                        let current = FreshAdmissionStore::from_root(h.root.clone())
                            .current_session(expected)
                            .await?;
                        assert_eq!(current.session_state(), GameSessionState::Active);
                        assert_eq!(current.current_transport(), peer.transport_ref());
                        assert_eq!(session_rows(&h).await?, (1, 1));
                        Ok::<(), Box<dyn std::error::Error>>(())
                    };
                    tokio::time::timeout(Duration::from_secs(40), async {
                        tokio::try_join!(serving, joining)
                    })
                    .await??;
                    return Ok(());
                }
                Entry::Malformed => {
                    frame.pop();
                    FoundationProtocolError::MalformedEnvelope
                }
                Entry::Expired => FoundationProtocolError::AdmissionGrantExpired,
                Entry::QueueFull => {
                    use oteryn_protocol_oteryn::admission_queue::MAX_QUEUE_POSITION;
                    let mut runtime = owner.runtime.lock().await;
                    let mut queue = owner.states.admission_queue.lock().map_err(debug)?;
                    let held = runtime
                        .reserve_fresh_session(GameSessionId::decode(&id(89)).map_err(debug)?)
                        .map_err(debug)?;
                    // Hold existing wait leases across the independent PG admission checks.
                    let now = std::time::Instant::now() + std::time::Duration::from_secs(60);
                    for position in 1..=MAX_QUEUE_POSITION {
                        let key = [u8::try_from(position)?; 32];
                        match queue.reserve(
                            &mut runtime,
                            GameSessionId::decode(&id(90)).map_err(debug)?,
                            key,
                            false,
                            now,
                        ) {
                            Err(AdmissionRefusal::Queued(queued)) => {
                                assert_eq!(queued.position, position)
                            }
                            other => {
                                return Err(format!(
                                    "expected queued at {position}, got {other:?}"
                                )
                                .into());
                            }
                        }
                    }
                    runtime
                        .rollback_definitely_uncommitted(held)
                        .map_err(debug)?;
                    FoundationProtocolError::AdmissionCapacityExceeded
                }
                Entry::LostAcceptance => {
                    let (mut stream, client) = tokio::io::duplex(4096);
                    // The bootstrap was already received by the listener. Close the reply side
                    // before ServerAccepted is written to exercise the post-commit loss path.
                    drop(client);
                    let admitted = match admit_frame(&mut stream, &frame, &owner, &peer).await {
                        Err(ConnectionEnd::AdmittedThenDisconnected(admitted)) => admitted,
                        other => {
                            return Err(format!(
                                "expected post-commit transport loss, got {other:?}"
                            )
                            .into());
                        }
                    };
                    let store = FreshAdmissionStore::from_root(h.root.clone());
                    let current_session = async || {
                        AdmissionRetryBudget::for_foreground_command(&h.root)?
                            .retry_durability("login_fixture_session", || {
                                store.current_session(admitted.game_session_id)
                            })
                            .await
                    };
                    let committed = current_session().await?;
                    assert_eq!(committed.session_state(), GameSessionState::Active);
                    assert_eq!(committed.current_connection_generation().get(), 1);
                    assert_eq!(committed.current_transport(), peer.transport_ref());
                    assert_eq!(session_rows(&h).await?, (1, 1));
                    assert_eq!(
                        owner
                            .lose_control(admitted, std::time::Duration::ZERO, None)
                            .await,
                        ControlLossResult::Recorded,
                    );
                    let resumed = resume_same_session(
                        &owner,
                        admitted.game_session_id,
                        &RecoverySource::token(92)?,
                        92,
                        &[],
                    )
                    .await?;
                    assert_eq!(resumed.runtime_actor, admitted.runtime_actor);
                    let current = current_session().await?;
                    assert_eq!(current.session_state(), GameSessionState::Active);
                    assert_eq!(current.current_connection_generation().get(), 2);
                    assert_eq!(current.current_transport(), Identifiers(92).transport_ref());
                    assert_ne!(
                        owner
                            .lose_control(admitted, std::time::Duration::ZERO, None)
                            .await,
                        ControlLossResult::Recorded,
                    );
                    assert_eq!(current_session().await?, current);
                    assert_eq!(session_rows(&h).await?, (1, 1));
                    // Release the incumbent so the retry reaches durable grant consumption
                    // before the active-character guard can stop it.
                    assert_eq!(
                        owner.logout_session(resumed).await,
                        LogoutReply::Result(LogoutResult::Accepted),
                    );
                    peer = Identifiers(93);
                    FoundationProtocolError::AdmissionGrantReplayed
                }
            };

            let (mut stream, mut client) = tokio::io::duplex(4096);
            let result = admit_frame(&mut stream, &frame, &owner, &peer).await;
            let actual = match result {
                Err(ConnectionEnd::ProtocolViolation(error))
                    if matches!(entry, Entry::Malformed) =>
                {
                    error
                }
                Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(error)))
                    if !matches!(entry, Entry::Malformed) =>
                {
                    error
                }
                other => return Err(format!("expected refusal {expected:?}, got {other:?}").into()),
            };
            assert_eq!(actual, expected);
            drop(stream);
            assert_eq!(
                read_frame(&mut client).await?,
                encode_protocol_error(expected, 0).map_err(debug)?
            );
            let mut remaining = Vec::new();
            client.read_to_end(&mut remaining).await?;
            assert!(remaining.is_empty(), "refusal must be terminal");
            let original = i64::from(matches!(entry, Entry::LostAcceptance));
            assert_eq!(session_rows(&h).await?, (original, original));
            Ok(())
        }
        .await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn session_rows(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_durability_fresh_admission_receipts),
                (SELECT count(*) FROM game_durability_reconnect_sessions)",
    )
    .fetch_one(&h.pool)
    .await?)
}

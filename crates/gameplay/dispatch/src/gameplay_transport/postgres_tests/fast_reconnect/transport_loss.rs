use super::*;
use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, STALL_FRAME_WRITE, tls_config};
use crate::gameplay_transport::{ConnectionObserver, ListenerLimits, serve_listener};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::recovery::decode_server_resume_accepted;
use oteryn_protocol_oteryn::{decode_protocol_error, decode_snapshot_begin};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_rustls::rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
use tokio_rustls::{TlsConnector, rustls};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Eof,
    FrameLength,
    Envelope,
    TlsRecord,
    Write,
}

#[test]
fn published_session_reconnects_after_eof() -> TestResult {
    scenario(Case::TransportLoss(Failure::Eof))
}

#[test]
fn published_session_reconnects_after_invalid_frame_length() -> TestResult {
    scenario(Case::TransportLoss(Failure::FrameLength))
}

#[test]
fn published_session_reconnects_after_malformed_envelope() -> TestResult {
    scenario(Case::TransportLoss(Failure::Envelope))
}

#[test]
fn published_session_reconnects_after_tls_record_error() -> TestResult {
    scenario(Case::TransportLoss(Failure::TlsRecord))
}

#[test]
fn published_session_reconnects_after_probe_write_error() -> TestResult {
    scenario(Case::TransportLoss(Failure::Write))
}

struct TransportIds(AtomicU8);

impl ConnectionIdentifiers for TransportIds {
    fn game_session_id(&self) -> Option<GameSessionId> {
        Identifiers(self.0.load(Ordering::Relaxed)).game_session_id()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Identifiers(self.0.fetch_add(1, Ordering::Relaxed)).transport_ref()
    }
}

struct Ends(mpsc::UnboundedSender<ConnectionEnd>);

impl ConnectionObserver for Ends {
    fn ended(&self, end: ConnectionEnd) {
        let _ = self.0.send(end);
    }
}

pub(super) async fn reconnect_after_drop(
    owner: &impl FreshAdmissionAuthority,
    bootstrap: &[u8],
    failure: Failure,
) -> TestResult {
    let (server, connector) = tls_pair()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let shutdown = CancellationToken::new();
    let limits = ListenerLimits::new(4, 4, Duration::from_secs(5)).ok_or("listener limits")?;
    let (ends, mut ended) = mpsc::unbounded_channel();
    let observer = Ends(ends);
    let ids = TransportIds(AtomicU8::new(FRESH_TRANSPORT));
    let serve = serve_listener(
        &listener, &server, limits, owner, &ids, &observer, &shutdown,
    );
    let serve = async {
        if failure == Failure::Write {
            FAIL_FRAME_WRITE.scope(is_liveness_probe, serve).await;
        } else {
            serve.await;
        }
    };
    let connect = || async {
        let tcp = TcpStream::connect(address).await?;
        let stream = connector
            .connect(ServerName::try_from("localhost")?, tcp)
            .await?;
        Ok::<_, Box<dyn std::error::Error>>(stream)
    };
    let client = async {
        let mut original = connect().await?;
        write_frame(&mut original, bootstrap).await?;
        let accepted = read_frame(&mut original).await?;
        let accepted = decode_wire_envelope(&accepted)?;
        assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
        let proof = accepted
            .reconnect_material()?
            .ok_or("fresh reconnect proof")?;
        let mut snapshot_sequence = None;
        loop {
            let bytes = read_frame(&mut original).await?;
            let frame = decode_wire_envelope(&bytes)?;
            match frame.message_type() {
                MessageType::SnapshotBegin => {
                    snapshot_sequence =
                        Some(decode_snapshot_begin(frame.payload())?.target_server_sequence);
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }

        let started = Instant::now();
        match failure {
            Failure::Eof => {
                original.shutdown().await?;
                drop(original);
            }
            Failure::FrameLength => original.write_all(&[0; 4]).await?,
            Failure::Envelope => write_frame(&mut original, &[0xff]).await?,
            Failure::TlsRecord => original.get_mut().0.write_all(&[0xff; 5]).await?,
            Failure::Write => {} // The probe write fails while the client stays connected.
        }
        let end = timeout(Duration::from_secs(7), ended.recv())
            .await
            .map_err(|_| format!("{failure:?}: listener did not observe the failure"))?;
        let mut admitted = match end {
            Some(ConnectionEnd::AdmittedThenClosed(admitted, error))
                if matches!(failure, Failure::Envelope | Failure::FrameLength) =>
            {
                assert_eq!(
                    error,
                    if failure == Failure::Envelope {
                        crate::foundation::FoundationProtocolError::MalformedEnvelope
                    } else {
                        crate::foundation::FoundationProtocolError::MalformedFrame
                    }
                );
                admitted
            }
            // The TLS layer reports a broken record as an InvalidData read error.
            Some(ConnectionEnd::AdmittedThenFrameReadFailed(
                admitted,
                std::io::ErrorKind::InvalidData,
            )) if failure == Failure::TlsRecord => admitted,
            Some(ConnectionEnd::AdmittedThenDisconnected(admitted))
                if matches!(failure, Failure::Eof | Failure::Write) =>
            {
                admitted
            }
            other => return Err(format!("{failure:?}: unexpected connection end {other:?}").into()),
        };
        // Report only what this client read from the closed transport.
        admitted.continuity.server_sequence = snapshot_sequence.ok_or("snapshot begin")?;
        timeout(Duration::from_secs(4), async {
            let mut replacement = connect().await?;
            write_frame(&mut replacement, &resume_frame(admitted, proof)?).await?;
            let first = read_frame(&mut replacement).await?;
            let prepared = decode_wire_envelope(&first)?;
            if prepared.message_type() == MessageType::ProtocolError {
                let code = decode_protocol_error(prepared.payload())?.error_code;
                return Err(format!("{failure:?}: Prepare refused with E{code}").into());
            }
            assert_eq!(prepared.message_type(), MessageType::ServerResumePrepared);
            let prepared = decode_resume_prepared(prepared.payload())?;
            assert_eq!(prepared.game_session_id, admitted.game_session_id);
            let generation = admitted.continuity.connection_generation + 1;
            assert_eq!(prepared.candidate_generation, generation);

            write_frame(
                &mut replacement,
                &resume_frame(admitted, prepared.reconnect_material)?,
            )
            .await?;
            let accepted = read_frame(&mut replacement).await?;
            let accepted = decode_wire_envelope(&accepted)?;
            assert_eq!(accepted.message_type(), MessageType::ServerResumeAccepted);
            let accepted = decode_server_resume_accepted(accepted.payload())?;
            assert_eq!(accepted.game_session_id, admitted.game_session_id);
            assert_eq!(accepted.connection_generation, generation);
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| format!("{failure:?}: Prepare/Commit did not finish within four seconds"))??;
        assert!(started.elapsed() < Duration::from_secs(12));
        eprintln!(
            "PG_EXECUTED {failure:?}: ServerResumeAccepted after {:?}",
            started.elapsed()
        );
        Ok(())
    };
    let check = async {
        let result = timeout(Duration::from_secs(25), client)
            .await
            .map_err(|_| format!("{failure:?}: listener reconnect scenario timed out"));
        shutdown.cancel();
        result?
    };
    let ((), result) = timeout(Duration::from_secs(30), async {
        tokio::join!(serve, check)
    })
    .await
    .map_err(|_| format!("{failure:?}: listener did not shut down"))?;
    result
}

fn is_liveness_probe(bytes: &[u8]) -> bool {
    decode_wire_envelope(bytes)
        .is_ok_and(|frame| frame.message_type() == MessageType::LivenessProbe)
}

fn tls_pair() -> TestResult<(Arc<rustls::ServerConfig>, TlsConnector)> {
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let cert = certificate.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der());
    let server = tls_config(vec![cert.clone()], key.into())?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert)?;
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.alpn_protocols = server.alpn_protocols.clone();
    let connector = TlsConnector::from(Arc::new(config));

    Ok((server, connector))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Overlap {
    BeforeEnd(Failure),
    Security,
    Hotkey,
    Preframed,
    PreframedTimeout,
    FramedTimeout,
    StaleGeneration,
    Budget,
}

#[test]
fn fast_reconnect_loss_overlap_before_end_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::BeforeEnd(Failure::Eof)))
}

#[test]
fn fast_reconnect_loss_overlap_invalid_length_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::BeforeEnd(
        Failure::FrameLength,
    )))
}

#[test]
fn fast_reconnect_loss_overlap_tls_read_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::BeforeEnd(Failure::TlsRecord)))
}

#[test]
fn fast_reconnect_loss_overlap_malformed_envelope_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::BeforeEnd(Failure::Envelope)))
}

#[test]
fn fast_reconnect_loss_overlap_framed_write_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::BeforeEnd(Failure::Write)))
}

#[test]
fn fast_reconnect_loss_overlap_security_read_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::Security))
}

#[test]
fn fast_reconnect_loss_overlap_hotkey_settle_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::Hotkey))
}

#[test]
fn fast_reconnect_loss_overlap_preframed_write_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::Preframed))
}

#[test]
fn fast_reconnect_loss_overlap_preframed_timeout_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::PreframedTimeout))
}

#[test]
fn fast_reconnect_loss_overlap_framed_timeout_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::FramedTimeout))
}

#[test]
fn fast_reconnect_loss_overlap_stale_generation_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::StaleGeneration))
}

#[test]
fn fast_reconnect_loss_overlap_budget_postgres() -> TestResult {
    scenario(Case::PrepareOverlap(Overlap::Budget))
}

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::listener::{
    RECONNECT_PAUSES, ReconnectCheckpoint as At, ReconnectPause,
};
use oteryn_protocol_oteryn::{decode_server_accepted, decode_state_delta};

#[derive(Debug)]
pub(super) struct MissingInitialProof;

impl std::fmt::Display for MissingInitialProof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ServerAccepted omitted optional reconnect proof during framed-write setup")
    }
}

impl std::error::Error for MissingInitialProof {}

pub(super) const OVERLAP_BOUND: Duration = Duration::from_secs(14);

pub(super) async fn reconnect_overlap(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    bootstrap: &[u8],
    overlap: Overlap,
) -> TestResult {
    let points: &[At] = match overlap {
        Overlap::BeforeEnd(_)
        | Overlap::Preframed
        | Overlap::PreframedTimeout
        | Overlap::FramedTimeout
        | Overlap::StaleGeneration => &[At::ServeEnded, At::ProofRead],
        Overlap::Hotkey => &[At::HotkeyEof, At::ProofRead],
        Overlap::Security => &[At::SecurityRead],
        Overlap::Budget => &[At::LossLifecycle, At::ProofRead],
    };
    let pauses: Vec<_> = points
        .iter()
        .map(|point| (*point, std::rc::Rc::new(ReconnectPause::default())))
        .collect();
    let pause = std::rc::Rc::clone(&pauses[0].1);
    let proof_read = pauses.get(1).map(|(_, pause)| pause.clone());
    let (server, connector) = tls_pair()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let shutdown = CancellationToken::new();
    let limits = ListenerLimits::new(4, 4, Duration::from_secs(10)).ok_or("listener limits")?;
    let (ends, mut ended) = mpsc::unbounded_channel();
    let observer = Ends(ends);
    let ids = TransportIds(AtomicU8::new(FRESH_TRANSPORT));
    let serve = RECONNECT_PAUSES.scope(
        pauses,
        serve_listener(
            &listener, &server, limits, owner, &ids, &observer, &shutdown,
        ),
    );
    let serve = async {
        match overlap {
            Overlap::Preframed => FAIL_FRAME_WRITE.scope(is_cooldown_delta, serve).await,
            Overlap::PreframedTimeout => STALL_FRAME_WRITE.scope(is_cooldown_delta, serve).await,
            Overlap::FramedTimeout => STALL_FRAME_WRITE.scope(is_liveness_probe, serve).await,
            Overlap::BeforeEnd(Failure::Write) => {
                // The real proof must be on ServerAccepted before we induce the
                // framed write failure. Don't start the unrelated title pass.
                crate::gameplay_transport::connection::OMIT_OPTIONAL_JOIN_ENRICHMENT
                    .scope((), Box::pin(FAIL_FRAME_WRITE.scope(is_liveness_probe, serve)))
                    .await;
            }
            // Every other loss overlap also needs the real proof on
            // ServerAccepted; the unrelated title pass can starve its optional
            // issuance, so it is omitted for these overlaps too.
            Overlap::BeforeEnd(_) => {
                crate::gameplay_transport::connection::OMIT_OPTIONAL_JOIN_ENRICHMENT
                    .scope((), Box::pin(serve))
                    .await;
            }
            _ => serve.await,
        }
    };
    let connect = || async {
        Ok::<_, Box<dyn std::error::Error>>(
            connector
                .connect(
                    ServerName::try_from("localhost")?,
                    TcpStream::connect(address).await?,
                )
                .await?,
        )
    };
    let drive = async {
        let title_lock = if overlap == Overlap::Preframed {
            // Login titles are optional. Hold their table through proof delivery so
            // a blocked title refresh cannot quietly take the proof's holder budget.
            let mut tx = harness.pool.begin().await?;
            sqlx::query("LOCK TABLE game_character_titles IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *tx)
                .await?;
            Some(tx)
        } else {
            None
        };
        let mut original = connect().await?;
        write_frame(&mut original, bootstrap).await?;
        let bytes = read_frame(&mut original).await?;
        let accepted = decode_wire_envelope(&bytes)?;
        assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
        let proof = match accepted.reconnect_material()? {
            Some(proof) => proof,
            // Admission can omit the proof if its optional issuance runs out of time.
            // Retry setup before driving the overlap, using a fresh database.
            None if overlap == Overlap::BeforeEnd(Failure::Write) => {
                return Err(MissingInitialProof.into());
            }
            None => return Err("reconnect proof".into()),
        };
        if let Some(tx) = title_lock {
            tx.rollback().await?;
        }
        if matches!(overlap, Overlap::BeforeEnd(_)) {
            eprintln!("HOLDER_PG before_end_server_accepted_proof {overlap:?}");
        }
        let accepted = decode_server_accepted(accepted.payload())?;
        let required = match overlap {
            Overlap::Hotkey => {
                Some(oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1)
            }
            Overlap::Preframed | Overlap::PreframedTimeout => {
                Some(oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1)
            }
            _ => None,
        };
        if let Some(required) = required {
            assert!(
                accepted.selected_capabilities.contains(&required),
                "{overlap:?} negotiated capability {required}: {:?}",
                accepted.selected_capabilities
            );
        }
        let mut sequence = None;
        loop {
            let bytes = read_frame(&mut original).await?;
            let envelope = decode_wire_envelope(&bytes)?;
            match envelope.message_type() {
                MessageType::SnapshotBegin => {
                    sequence =
                        Some(decode_snapshot_begin(envelope.payload())?.target_server_sequence);
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let resume = |proof: &[u8]| -> TestResult<Vec<u8>> {
            Ok(encode_client_resume(&ClientResumeValue {
                game_session_id: accepted.game_session_id,
                reconnect_material: proof,
                last_applied_server_sequence: sequence.ok_or("original SnapshotBegin")?,
                schema_revision: 1,
                client_build_id: "fast-reconnect-overlap",
                supported_capabilities: &accepted.selected_capabilities,
            })?)
        };
        let mut replacement = if overlap == Overlap::FramedTimeout {
            None
        } else {
            Some(connect().await?)
        };
        let started = Instant::now();
        match overlap {
            Overlap::BeforeEnd(Failure::Eof) | Overlap::Budget => original.shutdown().await?,
            Overlap::BeforeEnd(Failure::FrameLength) => original.write_all(&[0; 4]).await?,
            Overlap::BeforeEnd(Failure::Envelope) => write_frame(&mut original, &[0xff]).await?,
            Overlap::BeforeEnd(Failure::TlsRecord) => {
                original.get_mut().0.write_all(&[0xff; 5]).await?
            }
            Overlap::BeforeEnd(Failure::Write) => {}
            Overlap::Security => {
                write_frame(replacement.as_mut().ok_or("security contender")?, &resume(proof)?).await?;
            }
            Overlap::Hotkey => {
                arm_hotkey(owner, &accepted, &mut original).await?;
                original.shutdown().await?;
            }
            Overlap::Preframed | Overlap::PreframedTimeout => {
                publish_cooldown(owner, accepted.game_session_id).await?;
            }
            Overlap::FramedTimeout => {}
            Overlap::StaleGeneration => {
                let stale = oteryn_protocol_oteryn::encode_liveness_ack(2, 1, 0)?;
                write_frame(&mut original, &stale).await?;
                let reply = timeout(Duration::from_secs(2), read_frame(&mut original)).await??;
                let error = crate::foundation::FoundationProtocolError::StaleConnectionGeneration;
                assert_eq!(describe_reply(&reply)?, format!("E{}", error.code()));
            }
        }
        let end_bound = if overlap == Overlap::FramedTimeout {
            Duration::from_secs(15)
        } else {
            Duration::from_secs(7)
        };
        timeout(end_bound, pause.reached.notified())
            .await
            .map_err(|_| {
                format!(
                    "{overlap:?}: incumbent/Prepare did not reach {:?}",
                    points[0]
                )
            })?;
        let mut replacement = match replacement {
            Some(stream) => stream,
            None => connect().await?,
        };
        if overlap == Overlap::Security {
            original.shutdown().await?;
            timeout(Duration::from_secs(2), ended.recv())
                .await?
                .ok_or("incumbent end")?;
            timeout(Duration::from_secs(2), async {
                loop {
                    let state: i16 = sqlx::query_scalar(
                        "SELECT session_state FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
                    ).bind(accepted.game_session_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                    if state == 1 { break Ok::<_, sqlx::Error>(()); }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }).await??;
            pause.proceed.notify_one();
        } else {
            if overlap != Overlap::Budget {
                assert!(
                    ended.try_recv().is_err(),
                    "Prepare starts before the incumbent end observer"
                );
            }
            let prepare_started = Instant::now();
            write_frame(&mut replacement, &resume(proof)?).await?;
            let proof_read = proof_read.ok_or("proof checkpoint")?;
            if overlap == Overlap::Budget {
                return budget_response(
                    harness,
                    &mut replacement,
                    &pause,
                    &proof_read,
                    prepare_started,
                )
                .await;
            }
            timeout(Duration::from_secs(2), proof_read.reached.notified()).await?;
            proof_read.proceed.notify_one();
            // Keep the incumbent paused until the contender has had a chance to
            // return a stale conflict. The read remains in flight across release.
            let mut reply = Box::pin(read_frame(&mut replacement));
            let early = timeout(Duration::from_millis(350), reply.as_mut()).await;
            pause.proceed.notify_one();
            if let Ok(bytes) = early {
                return Err(format!(
                    "{overlap:?}: Prepare returned before incumbent loss settled: {}",
                    describe_reply(&bytes?)?
                )
                .into());
            }
            let bytes = timeout(Duration::from_secs(4), reply).await??;
            confirm_resume(&mut replacement, &bytes, &accepted, resume).await?;
            if overlap == Overlap::Hotkey {
                let equipped: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_equipment_slots WHERE slot=5",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(equipped, 1, "the pending equip must settle before loss");
            }
            eprintln!(
                "PG_EXECUTED {overlap:?}: ServerResumeAccepted in {:?}",
                started.elapsed()
            );
            return Ok(());
        }
        let bytes = timeout(Duration::from_secs(4), read_frame(&mut replacement)).await??;
        confirm_resume(&mut replacement, &bytes, &accepted, resume).await?;
        eprintln!(
            "PG_EXECUTED {overlap:?}: ServerResumeAccepted in {:?}",
            started.elapsed()
        );
        Ok(())
    };
    let run = async {
        tokio::select! {
            result = drive => result,
            () = serve => Err("listener stopped before driving overlap".into()),
        }
    };
    match overlap {
        // The retrying fixture owns this case's deadline, starting before database setup.
        Overlap::BeforeEnd(Failure::Write) => run.await,
        Overlap::FramedTimeout => timeout(Duration::from_secs(22), run).await?,
        _ => timeout(OVERLAP_BOUND, run).await?,
    }
}

async fn confirm_resume(
    replacement: &mut (impl tokio::io::AsyncRead + AsyncWriteExt + Unpin),
    response: &[u8],
    original: &oteryn_protocol_oteryn::ServerAcceptedFields,
    resume: impl FnOnce(&[u8]) -> TestResult<Vec<u8>>,
) -> TestResult {
    let prepared = decode_wire_envelope(response)?;
    if prepared.message_type() != MessageType::ServerResumePrepared {
        return Err(format!(
            "Prepare expected ServerResumePrepared, got {}",
            describe_reply(response)?
        )
        .into());
    }
    let prepared = decode_resume_prepared(prepared.payload())?;
    let generation = original.connection_generation + 1;
    assert_eq!(prepared.game_session_id, original.game_session_id);
    assert_eq!(prepared.candidate_generation, generation);
    write_frame(replacement, &resume(prepared.reconnect_material)?).await?;
    let bytes = timeout(Duration::from_secs(4), read_frame(replacement)).await??;
    let accepted = decode_wire_envelope(&bytes)?;
    assert_eq!(accepted.message_type(), MessageType::ServerResumeAccepted);
    let accepted = decode_server_resume_accepted(accepted.payload())?;
    assert_eq!(accepted.game_session_id, original.game_session_id);
    assert_eq!(accepted.connection_generation, generation);
    Ok(())
}

fn describe_reply(bytes: &[u8]) -> TestResult<String> {
    let envelope = decode_wire_envelope(bytes)?;
    Ok(if envelope.message_type() == MessageType::ProtocolError {
        format!("E{}", decode_protocol_error(envelope.payload())?.error_code)
    } else {
        format!("{:?}", envelope.message_type())
    })
}

async fn budget_response(
    harness: &Harness,
    replacement: &mut (impl tokio::io::AsyncRead + Unpin),
    lifecycle: &ReconnectPause,
    proof: &ReconnectPause,
    started: Instant,
) -> TestResult {
    timeout(Duration::from_secs(2), proof.reached.notified()).await?;
    let mut lock = harness.pool.begin().await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    sqlx::query("SELECT singleton FROM game_reconnect_signing_key FOR UPDATE")
        .execute(&mut *lock)
        .await?;
    proof.proceed.notify_one();
    let budget = crate::durability::ROOT_RECOVERY_WINDOW;
    tokio::time::sleep_until(started + budget - Duration::from_millis(1400)).await;
    lifecycle.proceed.notify_one();
    timeout(
        Duration::from_millis(1300),
        super::super::boss_activity_fixtures::wait_for_blocked_query(&harness.pool, blocker),
    )
    .await
    .map_err(|_| "PostgreSQL never began the blocked proof reread")??;
    let bytes =
        timeout_at_reply(started + budget + Duration::from_millis(350), replacement).await?;
    let reply = describe_reply(&bytes)?;
    let expected = crate::foundation::FoundationProtocolError::ReconnectReconciliationUnavailable;
    assert_eq!(reply, format!("E{}", expected.code()));
    lock.rollback().await?;
    eprintln!(
        "PG_EXECUTED Budget: {reply} in {:?} with proof reread blocked",
        started.elapsed()
    );
    Ok(())
}

async fn timeout_at_reply(
    deadline: Instant,
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
) -> TestResult<Vec<u8>> {
    Ok(tokio::time::timeout_at(deadline, read_frame(stream))
        .await
        .map_err(
            |_| "Prepare exceeded its five-second budget during the PostgreSQL proof reread",
        )??)
}

async fn arm_hotkey(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    accepted: &oteryn_protocol_oteryn::ServerAcceptedFields,
    original: &mut (impl AsyncWriteExt + Unpin),
) -> TestResult {
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command, hotkey_equip};
    let (actor, _) = owner
        .runtime
        .lock()
        .await
        .positioned_player_for_session(accepted.game_session_id)
        .map_err(debug)?
        .ok_or("positioned incumbent actor")?;
    let definition = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i3264", "definition-r1"))
        .ok_or("sword definition")?;
    owner
        .states
        .world_gate
        .lock()
        .map_err(debug)?
        .equip_committed(actor, 5, owner.clock_origin.elapsed());
    let frame = encode_client_command(
        accepted.connection_generation,
        &ClientCommandValue {
            command_id: accepted.next_command_id,
            command_type: hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
            payload: &hotkey_equip::Request { definition }.encode(),
        },
    )?;
    write_frame(original, &frame).await?;
    Ok(())
}

fn is_cooldown_delta(bytes: &[u8]) -> bool {
    use oteryn_protocol_oteryn::presentation::STATE_DOMAIN_ACTOR_COOLDOWNS;
    decode_wire_envelope(bytes).is_ok_and(|envelope| {
        envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())
                .is_ok_and(|delta| delta.domain_id == STATE_DOMAIN_ACTOR_COOLDOWNS)
    })
}

async fn publish_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let (actor, _) = runtime
        .positioned_player_for_session(session)
        .map_err(debug)?
        .ok_or("positioned cooldown subscriber")?;
    let (spell, _) = owner
        .spells
        .source_indexed(std::num::NonZeroU32::MIN)
        .ok_or("fixture spell")?;
    let mut after = oteryn_gameplay_spell_rules::cast::Cooldowns::default();
    after.rearm(spell, owner.owner_now()).map_err(debug)?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .record_cooldown_changes(&runtime, actor, session, &Default::default(), &after, None, None);
    Ok(())
}

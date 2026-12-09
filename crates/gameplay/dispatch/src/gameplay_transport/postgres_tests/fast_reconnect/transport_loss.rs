use super::*;
use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, tls_config};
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
                if failure == Failure::Envelope =>
            {
                assert_eq!(
                    error,
                    crate::foundation::FoundationProtocolError::MalformedEnvelope
                );
                admitted
            }
            Some(ConnectionEnd::AdmittedThenDisconnected(admitted))
                if failure != Failure::Envelope =>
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

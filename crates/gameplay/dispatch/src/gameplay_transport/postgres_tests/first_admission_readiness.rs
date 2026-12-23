//! Admission at the handoff from boot's last holder to the first player.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, GameSessionId, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::connection::{
    ConnectionIdentifiers, FirstEntryOutcome, admit_frame,
};
use std::time::Duration;
use tokio::io::AsyncReadExt;

struct Identifiers;

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

#[test]
fn first_admission_on_fresh_stack_succeeds() -> TestResult {
    run(async |admin| first_admission(admin, true).await)
}

#[test]
fn admission_before_root_ready_returns_typed_retryable_refusal() -> TestResult {
    run(async |admin| first_admission(admin, false).await)
}

async fn first_admission(admin: String, return_before_deadline: bool) -> TestResult {
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };

    let h =
        Harness::create_with_admission_seed(admin, "first_admission_ready", true, false).await?;
    let result: TestResult = async {
        let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        let now = i64::try_from(std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs())?;
        let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
        runtime.rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
        h.root
            .publish_runtime_readiness(&h.node, &publication)
            .await
            .map_err(debug)?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &source.evidence;
        let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
        let frame = oteryn_protocol_oteryn::encode_client_bootstrap(&oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "first-admission-readiness",
            supported_capabilities: &[],
        }).map_err(debug)?;
        let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        assert!(!h.root.is_ready());
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let admitted = {
            let mut admission =
                std::pin::pin!(admit_frame(&mut server, &frame, &owner, &Identifiers));
            tokio::time::pause();
            if return_before_deadline {
                // Return the real boot holder inside the readiness window, during the
                // last backoff interval. Resume wall time for database and source I/O.
                let wait = crate::durability::ROOT_RECOVERY_WINDOW - Duration::from_millis(50);
                let premature = tokio::time::timeout(wait, &mut admission).await;
                tokio::time::resume();
                return_holder(&mut held).await?;
                assert!(
                    premature.is_err(),
                    "first admission ended before the boot holder returned: {premature:?}"
                );
                tokio::time::timeout(Duration::from_secs(20), admission).await?
            } else {
                let outcome = tokio::time::timeout(
                    crate::durability::ROOT_RECOVERY_WINDOW + Duration::from_secs(1),
                    admission,
                )
                .await;
                tokio::time::resume();
                assert!(!h.root.is_ready(), "holder must still be unavailable at refusal");
                return_holder(&mut held).await?;
                outcome?
            }
        };
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
            .fetch_one(&h.pool).await?;
        if return_before_deadline {
            let admitted = admitted.map_err(debug)?;
            assert_eq!(
                admitted.game_session_id,
                Identifiers.game_session_id().ok_or("fixture session")?
            );
            assert_eq!(admitted.continuity.connection_generation, 1);
            assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
            let prefix = bytes.get(..4).ok_or("acceptance length")?;
            let length = usize::try_from(u32::from_be_bytes(prefix.try_into()?))?;
            let accepted = bytes.get(4..4 + length).ok_or("complete ServerAccepted")?;
            let reply = decode_wire_envelope(accepted).map_err(debug)?;
            assert_eq!(reply.message_type(), MessageType::ServerAccepted);
            assert_eq!(receipts, 1);
            eprintln!("PG_EXECUTED first_admission_on_fresh_stack_succeeds receipts=1 generation=1");
        } else {
            assert!(admitted.is_err(), "unready root must refuse");
            assert_eq!(receipts, 0);
            let prefix = bytes
                .get(..4)
                .ok_or_else(|| format!("bare close from unready root: {admitted:?}"))?;
            let length = usize::try_from(u32::from_be_bytes(prefix.try_into()?))?;
            assert_eq!(bytes.len(), 4 + length, "exactly one refusal frame");
            let reply = decode_wire_envelope(&bytes[4..]).map_err(debug)?;
            assert_eq!(reply.connection_generation(), 0);
            assert_eq!(reply.message_type(), MessageType::ProtocolError);
            let error = oteryn_protocol_oteryn::decode_protocol_error(reply.payload()).map_err(debug)?;
            assert_eq!(
                error.disposition,
                oteryn_protocol_oteryn::ProtocolDisposition::TransportFatal
            );
            assert_eq!(error.error_code, 1127);
            assert_eq!(
                oteryn_protocol_oteryn::admission_refusal_class(error.error_code),
                Some((
                    oteryn_protocol_oteryn::AdmissionProgression::Retryable,
                    oteryn_protocol_oteryn::AdmissionPublicClass::TemporarilyUnavailable,
                ))
            );
            eprintln!(
                "PG_EXECUTED admission_before_root_ready_returns_typed_retryable_refusal receipts=0 code=1127 generation=0"
            );
        }
        Ok(())
    }.await;
    let cleanup = h.cleanup().await;
    result?;
    cleanup
}

async fn return_holder(held: &mut sqlx::pool::PoolConnection<sqlx::Postgres>) -> TestResult {
    let disposition = held
        .return_to_pool_observed_until(
            std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
        )
        .await;
    assert_eq!(
        disposition,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    );
    Ok(())
}

#[test]
fn admission_equipment_effects_phase_not_exhausted() -> TestResult {
    use crate::gameplay_transport::AdmissionRetryBudget;
    use crate::gameplay_transport::equipment_move::equipment_effects_owner::ADMISSION_IMBUEMENT_CHECKOUT;
    use std::future::{Future, poll_fn};
    use std::sync::Arc;
    use std::task::Poll;
    use tokio::sync::Notify;

    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "admission_equipment_checkout", true, false)
                .await?;
        let result: TestResult = async {
            let request = super::prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (content, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
            super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
            let active = content.active().ok_or("native generation")?;
            super::tutorial_vitals_fixture::native_asset_revisions(&h, active).await?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let room = pin.qualified_room().clone();
            let (pin, _, _, _) = pin.into_channel_parts();
            let deps = Dependencies::with_content(pin, room, native.spell_book().clone())?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
            native.install_companion_policies(&mut *owner.runtime.lock().await).map_err(debug)?;
            let session = deps.admitted.game_session_id;
            let transport = deps.admitted.controller.ok_or("fixture controller")?.transport;
            let budget = AdmissionRetryBudget::for_root(&session, &h.root);
            let checkout = Arc::new((Notify::new(), Notify::new()));
            let mut entry = Box::pin(ADMISSION_IMBUEMENT_CHECKOUT.scope(
                checkout.clone(),
                owner.enter_committed_actor(&budget, &request, session, transport, deps.actor),
            ));

            tokio::time::timeout(Duration::from_secs(20), async {
                tokio::select! {
                    result = &mut entry => return Err(format!("entry ended before the worn imbuement read: {:?}", result.0).into()),
                    () = checkout.0.notified() => {}
                }
                let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
                // Equipment and its fence were already read. Only the last durable checkout
                // sees the busy holder. Poll once while held, then observe its actual return.
                assert!(owner.runtime.try_lock().is_ok(), "equipment I/O must precede the runtime lock");
                checkout.1.notify_one();
                let progress = poll_fn(|cx| Poll::Ready(entry.as_mut().poll(cx))).await;
                return_holder(&mut held).await?;
                assert!(progress.is_pending(), "entry closed while the holder was occupied");
                let (outcome, fence, _) = tokio::select! {
                    result = &mut entry => result,
                    () = checkout.0.notified() => return Err("equipment holder contention replayed first entry".into()),
                };
                assert_eq!(outcome, FirstEntryOutcome::Positioned);
                assert_eq!(fence.ok_or("positioned item fence")?.connection_generation.get(), 1);
                eprintln!("PG_EXECUTED admission_equipment_effects_phase_not_exhausted positioned=1 equipment_reads=1");
                Ok(())
            }).await?
        }.await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

mod listener_path {
    //! TLS accept through the real first admission, with S2 custody contending for the holder.
    use super::super::fixture::{Harness, debug, id};
    use super::super::house_transfer_fixtures::RecoverySource;
    use super::super::kill_reward_e2e_fixtures::scenario_thread::run;
    use super::super::{Dependencies, TestResult};
    use crate::foundation::{CharacterId, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::{
        FIRST_ADMISSION_DEADLINE, ListenerLimits, serve_listener, tcp_tls,
    };
    use oteryn_protocol_oteryn as wire;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::oneshot;
    use tokio::time::Instant;
    use tokio_rustls::TlsConnector;
    use tokio_rustls::rustls::{self, pki_types::PrivatePkcs8KeyDer};

    use super::{Identifiers, return_holder};

    #[test]
    fn fresh_stack_first_admission_admits_after_ready() -> TestResult {
        scenario(true)
    }

    #[test]
    fn first_admission_refusal_names_unavailable_resource() -> TestResult {
        scenario(false)
    }

    fn scenario(return_before_deadline: bool) -> TestResult {
        run("first-admission-listener", move || {
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = super::super::fixture::run(async |admin| {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        "first_admission_live",
                        true,
                        false,
                    )
                    .await?;
                    let result = admission(&h, return_before_deadline).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                });
            });
            if result.is_err() {
                for line in &lines {
                    if line.contains("connection_admit_failed") || line.contains("holder_wait") {
                        eprintln!("{line}");
                    }
                }
            }
            result?;
            if !return_before_deadline
                && std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_some()
            {
                let refusal = lines
                    .iter()
                    .find(|line| line.contains("event=connection_admit_failed"))
                    .ok_or("missing listener refusal event")?;
                assert!(refusal.contains("resource=postgres_holder"), "{refusal}");
                assert!(refusal.contains("wait_ms="), "{refusal}");
                eprintln!(
                    "PG_EXECUTED first_admission_refusal_names_unavailable_resource {refusal}"
                );
            }
            Ok(())
        })
    }

    async fn admission(h: &Harness, return_before_deadline: bool) -> TestResult {
        use crate::foundation::admission_authority_publication::{
            AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
        };

        let (deadline, budget_end) = oneshot::channel::<Instant>();
        let (entered, in_exchange) = oneshot::channel();
        let (proceed, respond) = oneshot::channel();
        let source =
            RecoverySource::start_with_exchange_gate(h, None, Some((entered, respond))).await?;
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs(),
        )?;
        let mut runtime = super::super::fresh_fixture::fresh::Source::new(now)?;
        runtime
            .rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        h.root
            .publish_runtime_readiness(
                &h.node,
                &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
            )
            .await
            .map_err(debug)?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(h, &authority);
        owner.evidence = &source.evidence;
        let token = RecoverySource::fresh_token(91)?;
        let frame = wire::encode_client_bootstrap(&wire::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "first-admission-live-holder",
            supported_capabilities: &[],
        })
        .map_err(debug)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let cert = certificate.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der());
        let server = tcp_tls::tls_config(vec![cert.clone()], key.into())?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert)?;
        let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
        config.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
        let client = TlsConnector::from(Arc::new(config));
        let shutdown = oteryn_foundation::CancellationToken::new();
        let limits = ListenerLimits::new(1, 1, Duration::from_secs(2)).ok_or("listener limits")?;

        let drive_client = async {
            let mut stream = client
                .connect("localhost".try_into()?, TcpStream::connect(address).await?)
                .await?;
            tcp_tls::write_frame(&mut stream, &frame).await?;
            let budget_end = budget_end.await?;
            in_exchange.await?;
            // S2 has started after the initial fenced Character read and released
            // its pending-slot read. The competing pass now takes the one real holder.
            h.root.maintain_ready_once().await?;
            let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
            assert!(!h.root.has_ready_demand());
            assert!(!h.root.is_ready());
            proceed.send(()).map_err(|_| "evidence peer closed")?;
            let reply = if return_before_deadline {
                // Wait for custody to ask for the occupied holder before advancing
                // into the last backoff. Keep real time for the observed pool return.
                while !h.root.has_ready_demand() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                let final_backoff = budget_end - Duration::from_millis(175);
                tokio::time::pause();
                tokio::time::advance(final_backoff.saturating_duration_since(Instant::now())).await;
                tokio::time::resume();
                let release = budget_end - Duration::from_millis(85);
                let premature =
                    tokio::time::timeout_at(release, tcp_tls::read_frame(&mut stream)).await;
                return_holder(&mut held).await?;
                assert!(
                    premature.is_err(),
                    "first admission ended before the holder returned: {premature:?}"
                );
                tcp_tls::read_frame(&mut stream).await?
            } else {
                let reply = tcp_tls::read_frame(&mut stream).await;
                assert!(!h.root.is_ready());
                return_holder(&mut held).await?;
                reply?
            };
            let reply = decode_wire_envelope(&reply).map_err(debug)?;
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            if return_before_deadline {
                // An error, unlike a panic, prints the captured refusal lines.
                if reply.message_type() == MessageType::ProtocolError {
                    let code = wire::decode_protocol_error(reply.payload())
                        .map_err(debug)?
                        .error_code;
                    return Err(format!("refused after the holder returned: code={code}").into());
                }
                assert_eq!(reply.message_type(), MessageType::ServerAccepted);
                assert_eq!(
                    wire::decode_server_accepted(reply.payload())
                        .map_err(debug)?
                        .connection_generation,
                    1
                );
                assert_eq!(receipts, 1);
                eprintln!(
                    "PG_EXECUTED fresh_stack_first_admission_admits_after_ready receipts=1 generation=1"
                );
            } else {
                assert_eq!(reply.message_type(), MessageType::ProtocolError);
                assert_eq!(reply.connection_generation(), 0);
                let error = wire::decode_protocol_error(reply.payload()).map_err(debug)?;
                assert_eq!(error.error_code, 1127);
                assert_eq!(
                    wire::admission_refusal_class(error.error_code),
                    Some((
                        wire::AdmissionProgression::Retryable,
                        wire::AdmissionPublicClass::TemporarilyUnavailable,
                    ))
                );
                assert_eq!(receipts, 0);
            }
            Ok(())
        };
        let serve: std::pin::Pin<Box<dyn Future<Output = ()>>> = Box::pin(serve_listener(
            &listener, &server, limits, &owner, &Identifiers, &(), &shutdown,
        ));
        let serve = FIRST_ADMISSION_DEADLINE.scope(std::cell::Cell::new(Some(deadline)), serve);
        let (result, ()) = tokio::join!(
            async {
                let result = tokio::time::timeout(Duration::from_secs(20), drive_client).await;
                shutdown.cancel();
                result
            },
            serve
        );
        result?
    }
}

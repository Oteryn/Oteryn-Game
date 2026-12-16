use super::*;

pub(super) async fn use_wire<'a>(
    clients: &SeamClients<'a>,
    exact: &TlsConnector,
    next_grant: &mut impl FnMut(&str, [u8; 16], u64) -> OwnedGrant<'a>,
) -> TestResult<()> {
    let &SeamClients {
        address,
        accounts,
        characters,
        world,
        descriptor,
        url,
        ..
    } = clients;
    evidence("stage=use_wire");
    // USE-WIRE-V1 (#162 5868482467, M2b): the released character[1] (now TERMINAL, above) is
    // admitted fresh (a 3rd durable admission — the receipt count never decreases, see
    // `committed_admissions`), then drives the full door interaction in one batch (see
    // `use_wire_frames` for the exact expected disposition of each command). The connection ends
    // the same way the "admission" stage's own `session` does (a command replay closes it): the
    // resulting durable GameSession becomes RECONNECTABLE and is then released after its own
    // grace, exactly like `session`/`concurrent[0]` above. This whole stage — admission through
    // full release — runs *before* character[0]'s own final re-admission below, and not
    // concurrently with it: character[0]'s plain-disconnect connection (below) survives only
    // because `seam_clients` returns, and `shutdown` cancels the listener, before its own missed-
    // liveness control-loss timer fires; letting this stage's ~160s release wait run afterward
    // (delaying that return) would give that timer time to fire too and terminally release
    // character[0] as well, breaking `seam_flow`'s final invariant (exactly the P1 this ordering
    // fixes: r4122215795's companion CI finding).
    let (use_session, operation) = {
        use oteryn_protocol_oteryn::world_object::{
            COMMAND_TYPE_USE_INTENT, WorldObjectTarget, encode_use_intent,
        };
        let door_key = crate::content::accepted::DOOR_CELL.0;
        let use_type = u64::from(COMMAND_TYPE_USE_INTENT);
        let step_type = u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
        let use_frame = |id: u64, placement: &str, expected_revision: u64| -> TestResult<Vec<u8>> {
            let payload = encode_use_intent(&WorldObjectTarget {
                placement: placement.as_bytes().to_vec(),
                expected_revision,
            })
            .map_err(|_| "encode use intent")?;
            Ok(client_command(id, use_type, &payload))
        };
        let step_frame = |id: u64, direction: StepDirection| {
            client_command(id, step_type, &encode_step_intent(direction))
        };
        let expected = use_wire_frames(WorldId::decode(&world)?)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let generation = platform_generation(descriptor, &accounts[1]).await?;
            let again = next_grant(&accounts[1], characters[1], generation);
            let token = sign_grant(&again.borrowed(), now_seconds()?);
            // SPEED-1: the client paces its steps: each step after the first follows the
            // previous segment's results by a step duration.
            let snapshot = 1 + expected.len() - 15;
            let segment = |frames: Vec<Vec<u8>>| -> Vec<u8> {
                frames.iter().flat_map(|frame| framed(frame)).collect()
            };
            let mut first = framed(&bootstrap(1, 1, &characters[1], &token));
            first.extend(segment(vec![
                step_frame(1, StepDirection::East),
                use_frame(2, door_key, 0)?,
            ]));
            let segments = [
                (0, first),
                (
                    snapshot + 4,
                    segment(vec![
                        step_frame(3, StepDirection::North),
                        use_frame(4, door_key, 1)?,
                    ]),
                ),
                (
                    snapshot + 7,
                    segment(vec![
                        step_frame(5, StepDirection::South),
                        use_frame(6, door_key, 1)?,
                    ]),
                ),
                (
                    snapshot + 11,
                    segment(vec![
                        step_frame(7, StepDirection::North),
                        use_frame(8, door_key, 0)?,
                        use_frame(9, "oteryn:cell/unknown", 2)?,
                    ]),
                ),
                // The old command intentionally closes the transport. Wait for the
                // two ordinary Use replies before requesting a terminal outcome, so
                // closing cannot overtake the still-pending command receipts.
                (expected.len(), segment(vec![use_frame(6, door_key, 1)?])),
            ];
            let exchange =
                exchange_must_close_paced(address, exact, &segments, Duration::from_secs(20)).await;
            if exchange.accepted_session.is_some() {
                let (session, reply) =
                    enter_use_wire_phase(async { exchange }, |session| async move {
                        client_dev_client::release_session(url, session, "use_wire").await
                    })
                    .await?;
                let Reply::Frames(frames) = &reply else {
                    break (session, Err("missing frames".into()));
                };
                if frames.get(1..) != Some(expected.as_slice()) {
                    break (
                        session,
                        Err(format!("use-wire scenario diverged: {reply:?}").into()),
                    );
                }
                break (session, Ok(()));
            }
            let reply = exchange.outcome?;
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("use-wire character was not admitted again: {reply:?}").into());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    let operation = finish_success_evidence(operation, committed_admissions(url), || {
        evidence(
            "use_wire door_open=committed step_through=moved use_in_doorway=occupied step_out=moved door_close=committed step_blocked=blocked stale_revision=stale_state unknown_placement=nothing_to_use replayed_command_id=expired admissions=3",
        );
    })
    .await;

    // Release the use-wire actor the same way the "closed" transport above is released:
    // control loss (RECONNECTABLE, epoch 1) after the missed-liveness window, then terminal
    // release after its own grace. No resume is attempted for it. This completes in full, here,
    // before character[0]'s own final re-admission below is even attempted.
    finish_use_wire_phase(operation, use_session, |session| async move {
        client_dev_client::release_session(url, session, "use_wire").await
    })
    .await
}

async fn enter_use_wire_phase(
    exchange: impl std::future::Future<Output = Exchange>,
    release: impl AsyncFnOnce([u8; 16]) -> TestResult,
) -> TestResult<([u8; 16], Reply)> {
    let exchange = exchange.await;
    let session = exchange
        .accepted_session
        .ok_or("use-wire exchange was not accepted")?;
    match exchange.outcome {
        Ok(reply) => Ok((session, reply)),
        Err(primary) => {
            let _ = release(session).await;
            Err(primary)
        }
    }
}

async fn finish_use_wire_phase(
    operation: TestResult,
    accepted_session: [u8; 16],
    release: impl AsyncFnOnce([u8; 16]) -> TestResult,
) -> TestResult {
    client_dev_client::finish_after_release(operation, release(accepted_session)).await
}

async fn finish_success_evidence(
    operation: TestResult,
    admissions: impl std::future::Future<Output = TestResult<i64>>,
    emit: impl FnOnce(),
) -> TestResult {
    operation?;
    if admissions.await? != 3 {
        return Err("use-wire admission did not commit exactly one GameSession".into());
    }
    emit();
    Ok(())
}

#[cfg(test)]
#[test]
fn mismatched_door_reply_emits_no_success_evidence() -> TestResult {
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let emitted = Cell::new(false);
        let result =
            finish_success_evidence(Err("door reply mismatch".into()), async { Ok(3) }, || {
                emitted.set(true);
            })
            .await;
        assert!(result.is_err());
        assert!(!emitted.get());
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn use_wire_real_exchange_stall_after_acceptance_releases_accepted_session() -> TestResult {
    use std::cell::Cell;

    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let generated = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
                    let certificate = generated.cert.der().clone();
                    let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
                    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
                        rustls::crypto::aws_lc_rs::default_provider(),
                    ))
                    .with_protocol_versions(&[&rustls::version::TLS13])?
                    .with_no_client_auth()
                    .with_single_cert(vec![certificate.clone()], key.into())?;
                    config.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
                    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let accepted = v7(9, 1);
                    let server = tokio::spawn(async move {
                        let (tcp, _) = listener.accept().await?;
                        let mut stream = acceptor.accept(tcp).await?;
                        let mut bootstrap = [0_u8; 1];
                        stream.read_exact(&mut bootstrap).await?;
                        let frame = oteryn_protocol_oteryn::encode_server_accepted(
                            &oteryn_protocol_oteryn::ServerAcceptedValue {
                                game_session_id: oteryn_protocol_oteryn::GameSessionId::decode(
                                    &accepted,
                                )?,
                                world_id: WorldId::decode(&v7(9, 2))?,
                                channel_id: ChannelId::decode(&v7(9, 3))?,
                                connection_generation: 1,
                                current_server_sequence: 0,
                                next_command_id: 1,
                                schema_revision: 1,
                                selected_capabilities: &[],
                            },
                        )?;
                        stream.write_all(&framed(&frame)).await?;
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                    });
                    let connector = connector(&certificate, &EXACT)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                    let released = Cell::new(None);
                    let released_ref = &released;
                    let error = enter_use_wire_phase(
                        exchange_must_close_paced(
                            address,
                            &connector,
                            &[(0, vec![0])],
                            Duration::from_millis(100),
                        ),
                        |session| async move {
                            released_ref.set(Some(session));
                            Ok(())
                        },
                    )
                    .await
                    .err()
                    .ok_or("expected exchange failure")?;
                    assert_eq!(released.get(), Some(accepted));
                    assert!(error.to_string().contains("server did not close"));
                    server.abort();
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "use-wire test thread panicked")?;
    result.map_err(|error| io::Error::other(error.to_string()).into())
}

#[cfg(test)]
#[test]
fn use_wire_partial_frame_timeout_releases_accepted_session_and_returns_primary_error() -> TestResult
{
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let accepted = v7(9, 1);
        let released = Cell::new(None);
        let released_ref = &released;
        let error = enter_use_wire_phase(
            async {
                Exchange {
                    accepted_session: Some(accepted),
                    outcome: Err("partial or trailing server frame".into()),
                }
            },
            |session| async move {
                released_ref.set(Some(session));
                Ok(())
            },
        )
        .await
        .err()
        .ok_or("expected exchange failure")?;
        assert_eq!(released.get(), Some(accepted));
        assert_eq!(error.to_string(), "partial or trailing server frame");
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn use_wire_segment_write_error_releases_accepted_session_and_returns_primary_error() -> TestResult
{
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let accepted = v7(9, 2);
        let released = Cell::new(None);
        let released_ref = &released;
        let error = enter_use_wire_phase(
            async {
                Exchange {
                    accepted_session: Some(accepted),
                    outcome: Err(
                        io::Error::new(io::ErrorKind::BrokenPipe, "segment flush failed").into(),
                    ),
                }
            },
            |session| async move {
                released_ref.set(Some(session));
                Ok(())
            },
        )
        .await
        .err()
        .ok_or("expected exchange failure")?;
        assert_eq!(released.get(), Some(accepted));
        assert!(error.to_string().contains("segment flush failed"));
        Ok(())
    })
}

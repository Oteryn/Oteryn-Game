use super::super::{
    client_row_p06, client_row_p07,
    client_row_wheel::{CaptureStream, capture_capabilities},
};
use super::{CommandStatus, TestResult, capture_journey, wheel};
use oteryn_dev_client::native_session::{
    Admission, CharacterId, Session, SessionError, atelier, read_frame, write_frame,
};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, FrameLength, GameSessionId, ServerAcceptedValue, WorldId,
    decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot,
};
use oteryn_protocol_oteryn::{world_object, world_spatial};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};

const TLS_EOF: &str = "truncated TLS record";

struct TestStream {
    stream: DuplexStream,
    error_on_eof: bool,
}

impl AsyncRead for TestStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let reading = buf.remaining() != 0;
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        if self.error_on_eof && reading && buf.filled().len() == before {
            return Poll::Ready(Err(io::Error::new(io::ErrorKind::UnexpectedEof, TLS_EOF)));
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for TestStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

const INITIAL: wheel::WheelAllocationReply = wheel::WheelAllocationReply {
    refused: false,
    revision: 3,
    points: [0; wheel::WHEEL_SLOTS],
    vessels: None,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResourceReply {
    Normal,
    Disconnect,
    WrongGeneration,
    Timeout,
    AtelierDisconnect,
    Replay,
    WrongCommand,
    TruncatedPrefix,
    TruncatedBody,
    P07WrongCommand,
    TlsEof,
    P07TlsEof,
}

impl ResourceReply {
    fn is_p07(self) -> bool {
        matches!(self, Self::P07WrongCommand | Self::P07TlsEof)
    }

    fn is_tls_eof(self) -> bool {
        matches!(self, Self::TlsEof | Self::P07TlsEof)
    }
}

fn identity(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(
    stream: &mut DuplexStream,
    generation: u64,
    offer_v2: bool,
) -> TestResult<bool> {
    let bootstrap = read_frame(stream).await?;
    let bootstrap = decode_wire_envelope(&bootstrap)?;
    let offered = bootstrap.client_bootstrap()?.supported_capabilities;
    let v2 = offer_v2 && offered.contains(&atelier::v2::CAPABILITY_GEM_ATELIER_V2);
    let mut selected = vec![
        wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
        atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
    ];
    if v2 {
        selected.push(atelier::v2::CAPABILITY_GEM_ATELIER_V2);
    }
    selected.sort_unstable();
    write_frame(
        stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&identity(if generation == 1 { 1 } else { 5 }))?,
            world_id: WorldId::decode(&identity(2))?,
            channel_id: ChannelId::decode(&identity(3))?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &selected,
        })?,
    )
    .await?;
    let spatial = world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: world_spatial::ActorPosition {
            x: 1,
            y: 2,
            floor: 7,
        },
    });
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay: {error:?}"))?;
    let domains = [
        DomainSnapshot {
            domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        },
    ];
    for frame in encode_single_chunk_snapshot(generation, 1, 10, &domains)? {
        write_frame(stream, &frame).await?;
    }
    Ok(v2)
}

async fn peer(
    mut stream: DuplexStream,
    fresh_stream: Option<DuplexStream>,
    n02: bool,
    resource_reply: ResourceReply,
) -> TestResult<wheel::WheelAllocationReply> {
    let mut generation = 1;
    let offer_v2 = matches!(
        resource_reply,
        ResourceReply::AtelierDisconnect | ResourceReply::Replay
    );
    let mut v2 = admit_peer(&mut stream, generation, offer_v2).await?;
    let mut fresh_stream = fresh_stream;
    let mut state = INITIAL;
    let atelier_reply = atelier::AtelierReply {
        refused: false,
        revision: 1,
        gems: vec![],
        grades: vec![],
        quality_quotes: vec![],
        grade_quotes: vec![],
    };
    let atelier = atelier::encode_reply(&atelier_reply)
        .map_err(|error| format!("Atelier fixture: {error:?}"))?;
    let atelier_v2 = atelier::v2::encode_reply(&atelier::v2::AtelierReply {
        refused: false,
        revision: 1,
        wheel_revision: INITIAL.revision,
        in_temple: true,
        premium: true,
        gems: vec![],
        grades: vec![],
        quality_quotes: vec![],
        grade_quotes: vec![],
        vessels: vec![],
        vessel_nodes: vec![],
        vessel_node_bonus: 0,
        resistance_capped: false,
    })
    .map_err(|error| format!("Atelier v2 fixture: {error:?}"))?;
    let resources = atelier::resources::encode_reply(&atelier::resources::ResourceBalances {
        bank_gold: 100,
        carried_gold: 20,
        lesser_gems: 1,
        regular_gems: 0,
        greater_gems: 0,
        basic_fragments: 0,
        supreme_fragments: 0,
    });
    let last_operation = if n02 { 2 } else { 1 };
    for operation in 0..=last_operation {
        let stale_reveal = operation == 1 && resource_reply.is_p07();
        for (offset, kind) in [
            if stale_reveal {
                atelier::COMMAND_TYPE_ATELIER_MUTATE
            } else {
                wheel::COMMAND_TYPE_WHEEL_ALLOCATION
            },
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            if v2 {
                atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY
            } else {
                atelier::COMMAND_TYPE_ATELIER_QUERY
            },
            atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
        ]
        .into_iter()
        .enumerate()
        {
            let frame = read_frame(&mut stream).await?;
            let command = decode_wire_envelope(&frame)?.client_command(generation)?;
            assert_eq!(command.command_type, kind);
            if offset == 3
                && ((operation == 0 && resource_reply == ResourceReply::WrongCommand)
                    || (stale_reveal && resource_reply == ResourceReply::P07WrongCommand))
            {
                write_frame(
                    &mut stream,
                    &encode_command_result(
                        generation,
                        10 + command.command_id,
                        command.command_id + 1,
                        CommandStatus::Accepted,
                        &resources,
                    )?,
                )
                .await?;
                assert_eq!(stream.read(&mut [0]).await?, 0);
                return Ok(state);
            }
            if offset == 3 && operation == last_operation && resource_reply.is_tls_eof() {
                // No plaintext from the resource reply reaches the session.
                return Ok(state);
            }
            if operation == 1
                && offset == 3
                && matches!(
                    resource_reply,
                    ResourceReply::TruncatedPrefix | ResourceReply::TruncatedBody
                )
            {
                let reply = encode_command_result(
                    generation,
                    10 + command.command_id,
                    command.command_id,
                    CommandStatus::Accepted,
                    &resources,
                )?;
                let prefix = FrameLength::new(u32::try_from(reply.len())?)?.to_prefix();
                if resource_reply == ResourceReply::TruncatedPrefix {
                    stream.write_all(&prefix[..2]).await?;
                } else {
                    stream.write_all(&prefix).await?;
                    stream.write_all(&reply[..reply.len() / 2]).await?;
                }
                return Ok(state);
            }
            if kind == atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
                && operation == 1
                && resource_reply == ResourceReply::Timeout
            {
                // Keep the stream open without replying until the client times out and drops it.
                assert_eq!(stream.read(&mut [0]).await?, 0);
                return Ok(state);
            }
            let disconnect = if resource_reply == ResourceReply::AtelierDisconnect {
                operation == 1 && offset == 2
            } else if resource_reply == ResourceReply::Replay {
                operation == 0 && offset == 3
            } else {
                operation == usize::from(n02) && offset == 3
            };
            if disconnect && let Some(fresh) = fresh_stream.take() {
                if resource_reply == ResourceReply::WrongGeneration {
                    write_frame(
                        &mut stream,
                        &encode_command_result(
                            generation + 1,
                            10 + command.command_id,
                            command.command_id,
                            CommandStatus::Accepted,
                            &resources,
                        )?,
                    )
                    .await?;
                }
                drop(stream);
                stream = fresh;
                generation += 1;
                let admitted = admit_peer(&mut stream, generation, offer_v2).await;
                if resource_reply == ResourceReply::AtelierDisconnect
                    && matches!(admitted.as_ref().err().and_then(|error| error.downcast_ref::<SessionError>()),
                        Some(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof)
                {
                    // The original runner drops the unused fresh stream on its way out.
                    return Ok(state);
                }
                v2 = admitted?;
                break;
            }
            let (status, payload) = match offset {
                0 if stale_reveal => {
                    let request = atelier::decode_mutate(command.payload)
                        .map_err(|error| format!("Atelier request: {error:?}"))?;
                    assert!(request.expected_revision > atelier_reply.revision);
                    let mut refused = atelier_reply.clone();
                    refused.refused = true;
                    (
                        CommandStatus::Accepted,
                        atelier::encode_reply(&refused)
                            .map_err(|error| format!("Atelier refusal: {error:?}"))?,
                    )
                }
                0 | 1 => {
                    let request = wheel::decode_wheel_request(command.payload)
                        .map_err(|error| format!("Wheel request: {error:?}"))?;
                    let mut receipt = state.clone();
                    if offset == 0 && operation > 0 {
                        assert_eq!(request.action, 1);
                        if n02 {
                            assert_eq!(request.expected_revision, state.revision);
                            state.revision += 1;
                            state.points = request.points;
                            assert_eq!(state.points == INITIAL.points, operation == 2);
                            receipt = state.clone();
                        } else {
                            assert!(request.expected_revision > state.revision);
                            receipt.refused = true;
                        }
                    } else {
                        assert_eq!(request.action, 0);
                    }
                    (
                        CommandStatus::Accepted,
                        wheel::encode_wheel_reply(&receipt)
                            .map_err(|error| format!("Wheel reply: {error:?}"))?,
                    )
                }
                2 => (
                    CommandStatus::Accepted,
                    if v2 {
                        atelier_v2.clone()
                    } else {
                        atelier.clone()
                    },
                ),
                _ if operation == 0 => (CommandStatus::Accepted, resources.clone()),
                _ => (CommandStatus::Rejected, Vec::new()),
            };
            write_frame(
                &mut stream,
                &encode_command_result(
                    generation,
                    10 + command.command_id,
                    command.command_id,
                    status,
                    &payload,
                )?,
            )
            .await?;
        }
    }
    Ok(state)
}

fn exercise(n02: bool, resource_reply: ResourceReply) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?
                .block_on(exchange(n02, resource_reply))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Wheel qualification test thread panicked")??;
    Ok(())
}

async fn exchange(n02: bool, resource_reply: ResourceReply) -> TestResult {
    let (client, server) = tokio::io::duplex(16 * 1024);
    let disconnect = matches!(
        resource_reply,
        ResourceReply::Disconnect | ResourceReply::Replay
    );
    let (fresh_client, fresh_server) = if disconnect
        || matches!(
            resource_reply,
            ResourceReply::WrongGeneration | ResourceReply::AtelierDisconnect
        ) {
        let (client, server) = tokio::io::duplex(16 * 1024);
        (Some(client), Some(server))
    } else {
        (None, None)
    };
    let captures = RefCell::new(BTreeMap::new());
    let capture = |name: &str, bytes: &[u8]| {
        captures
            .borrow_mut()
            .insert(name.to_owned(), bytes.to_vec());
        Ok(())
    };
    let diagnostics = RefCell::new(Vec::new());
    let diagnostic = |line: &str| diagnostics.borrow_mut().push(line.to_owned());
    let (journey, state) = tokio::join!(
        async move {
            let mut streams = [Some(client), fresh_client].into_iter().flatten();
            let mut connect =
                async |supported: &[u32]| -> TestResult<Session<CaptureStream<TestStream>>> {
                    let stream = streams.next().ok_or("unexpected additional admission")?;
                    Ok(Session::admit(
                        CaptureStream::new(TestStream {
                            stream,
                            error_on_eof: resource_reply.is_tls_eof(),
                        }),
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&identity(4))?,
                            admission_material: b"grant",
                            client_build_id: "qualification-wheel-test",
                            supported_capabilities: supported,
                            deadline: Duration::from_secs(5),
                        },
                    )
                    .await?)
                };
            if n02 {
                capture_journey(connect, |session| session, &capture, &diagnostic).await
            } else if resource_reply.is_p07() {
                let mut session = connect(&capture_capabilities()).await?;
                client_row_p07::capture_journey(&mut session, &capture, &diagnostic).await
            } else {
                client_row_p06::capture_journey(connect, |session| session, &capture, &diagnostic)
                    .await
                    .map(|(_, expected)| expected)
            }
        },
        peer(server, fresh_server, n02, resource_reply),
    );
    let captures = captures.into_inner();
    let diagnostics = diagnostics.into_inner();
    let records = diagnostics.iter().map(String::as_str).collect::<Vec<_>>();
    if n02 && resource_reply == ResourceReply::Normal {
        assert_eq!(
            records,
            [
                "N02_CLIENT_RESOURCE_REFUSED operation=save status=Rejected",
                "N02_CLIENT_RESOURCE_REFUSED operation=restore status=Rejected",
            ]
        );
    } else if !n02 && resource_reply == ResourceReply::Normal {
        assert_eq!(
            records,
            ["P06_CLIENT_RESOURCE_REFUSED operation=stale status=Rejected"]
        );
    } else if resource_reply == ResourceReply::Disconnect {
        let prefix = if n02 {
            "N02_CLIENT_RESOURCE_DISCONNECTED operation=save error="
        } else {
            "P06_CLIENT_RESOURCE_DISCONNECTED operation=query error="
        };
        assert!(
            records.iter().any(|line| line.starts_with(prefix)),
            "{records:?}"
        );
    }
    if !n02 && (disconnect || resource_reply == ResourceReply::WrongCommand) {
        for kind in ["receipt", "wheel"] {
            let bytes = captures
                .get(&format!("p06-query-{kind}.bin"))
                .ok_or_else(|| format!("initial P06 {kind} missing after resource disconnect"))?;
            let reply = wheel::decode_wheel_reply(bytes)
                .map_err(|error| format!("initial Wheel {kind}: {error:?}"))?;
            assert_eq!(reply, INITIAL);
        }
        assert!(captures.contains_key("p06-query-atelier.bin"));
        assert!(!captures.contains_key("p06-query-resources.bin"));
    }
    let state = state?;
    assert_eq!(state.points, INITIAL.points);
    if resource_reply.is_tls_eof() {
        let error = journey
            .err()
            .ok_or("row accepted a TLS EOF error as a clean disconnect")?;
        assert!(
            matches!(error.downcast_ref::<SessionError>(),
            Some(SessionError::Io(error)) if error.kind() == io::ErrorKind::UnexpectedEof
                && error.to_string() == TLS_EOF),
            "{error}"
        );
        assert!(
            !records
                .iter()
                .any(|line| line.contains("RESOURCE_DISCONNECTED")),
            "{records:?}"
        );
        if n02 {
            assert_eq!(state.revision, INITIAL.revision + 2);
            assert!(captures.contains_key("n02-save-wheel.bin"));
            assert!(captures.contains_key("n02-save-receipt.bin"));
        } else {
            let row = if resource_reply.is_p07() {
                "p07"
            } else {
                "p06"
            };
            assert_eq!(state, INITIAL);
            let bytes = captures
                .get(&format!("{row}-stale-wheel.bin"))
                .ok_or("missing captured Wheel state")?;
            assert_eq!(
                wheel::decode_wheel_reply(bytes)
                    .map_err(|error| format!("Wheel capture: {error:?}"))?,
                INITIAL
            );
            assert!(captures.contains_key(&format!("{row}-stale-receipt.bin")));
            assert!(!captures.contains_key(&format!("{row}-stale-resources.bin")));
            assert!(!captures.contains_key(&format!("{row}-expected.txt")));
        }
        return Ok(());
    }
    if matches!(
        resource_reply,
        ResourceReply::TruncatedPrefix
            | ResourceReply::TruncatedBody
            | ResourceReply::P07WrongCommand
    ) {
        let p07 = resource_reply == ResourceReply::P07WrongCommand;
        let row = if p07 { "p07" } else { "p06" };
        let error = journey
            .err()
            .ok_or("row accepted a malformed resource reply")?;
        if p07 {
            assert!(
                matches!(
                    error.downcast_ref::<SessionError>(),
                    Some(SessionError::CommandIdMismatch {
                        expected: 8,
                        actual: 9
                    })
                ),
                "{error}"
            );
        } else {
            assert!(
                matches!(error.downcast_ref::<SessionError>(),
                Some(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof),
                "{error}"
            );
        }
        let bytes = captures
            .get(&format!("{row}-stale-wheel.bin"))
            .ok_or("missing captured Wheel state")?;
        assert_eq!(
            wheel::decode_wheel_reply(bytes)
                .map_err(|error| format!("Wheel capture: {error:?}"))?,
            INITIAL
        );
        assert!(captures.contains_key(&format!("{row}-stale-receipt.bin")));
        assert!(!captures.contains_key(&format!("{row}-stale-resources.bin")));
        assert!(!captures.contains_key(&format!("{row}-expected.txt")));
        assert!(records.is_empty(), "{records:?}");
        return Ok(());
    }
    if resource_reply == ResourceReply::WrongCommand {
        let error = journey
            .err()
            .ok_or("row accepted the wrong resource command ID")?;
        assert!(
            matches!(
                error.downcast_ref::<SessionError>(),
                Some(SessionError::CommandIdMismatch {
                    expected: 4,
                    actual: 5
                })
            ),
            "{error}"
        );
        assert!(!captures.contains_key("p06-stale-receipt.bin"));
        assert!(!captures.contains_key("p06-expected.txt"));
        assert!(records.is_empty(), "{records:?}");
        return Ok(());
    }

    let (row, operation, expected_revision) = if n02 {
        ("n02", "save", INITIAL.revision + 2)
    } else {
        ("p06", "stale", INITIAL.revision)
    };
    assert_eq!(state.revision, expected_revision);
    if resource_reply == ResourceReply::AtelierDisconnect {
        let error = journey
            .err()
            .ok_or("row accepted an incomplete Atelier capture")?;
        assert!(
            matches!(error.downcast_ref::<SessionError>(),
            Some(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof),
            "{error}"
        );
        assert!(captures.contains_key("n02-save-receipt.bin"));
        assert!(captures.contains_key("n02-save-wheel.bin"));
        assert!(!captures.contains_key("n02-save-atelier.bin"));
        return Ok(());
    }
    match resource_reply {
        ResourceReply::WrongGeneration => {
            let error = journey
                .err()
                .ok_or("row accepted a wrong-generation resource reply")?;
            assert!(
                matches!(
                    error.downcast_ref::<SessionError>(),
                    Some(SessionError::ConnectionGenerationMismatch {
                        expected: 1,
                        actual: 2
                    })
                ),
                "{error}"
            );
            assert!(
                !records
                    .iter()
                    .any(|line| line.contains("RESOURCE_DISCONNECTED")),
                "{records:?}"
            );
        }
        ResourceReply::Timeout => {
            let error = journey.err().ok_or("row accepted a resource timeout")?;
            assert!(
                matches!(
                    error.downcast_ref::<SessionError>(),
                    Some(SessionError::Timeout(_))
                ),
                "{error}"
            );
            assert!(
                !records
                    .iter()
                    .any(|line| line.contains("RESOURCE_DISCONNECTED")),
                "{records:?}"
            );
        }
        _ => {
            journey?;
        }
    }
    if resource_reply == ResourceReply::Replay {
        for op in ["query", operation] {
            let frame = captures
                .get(&format!("{row}-{op}-atelier.bin"))
                .ok_or("missing Atelier replay frame")?;
            atelier::decode_reply(frame)
                .map_err(|error| format!("{row} {op} v1 Atelier decoder: {error:?}"))?;
        }
    }
    let receipt = captures
        .get(&format!("{row}-{operation}-receipt.bin"))
        .ok_or("Wheel receipt missing after resource refusal")?;
    let receipt =
        wheel::decode_wheel_reply(receipt).map_err(|error| format!("Wheel capture: {error:?}"))?;
    assert_eq!(receipt.refused, !n02);
    assert_eq!(receipt.revision, INITIAL.revision + u64::from(n02));
    assert!(captures.contains_key(&format!("{row}-{operation}-wheel.bin")));
    assert!(captures.contains_key(&format!("{row}-{operation}-atelier.bin")));
    if (n02 && resource_reply != ResourceReply::Replay) || !disconnect {
        assert!(captures.contains_key(&format!("{row}-query-resources.bin")));
    }
    assert!(!captures.contains_key(&format!("{row}-{operation}-resources.bin")));
    assert_eq!(
        captures.contains_key(&format!("{row}-expected.txt")),
        resource_reply != ResourceReply::Timeout
    );
    Ok(())
}

#[test]
fn restores_n02_after_save_and_restore_resource_refusals() -> TestResult {
    exercise(true, ResourceReply::Normal)
}

#[test]
fn captures_p06_stale_receipt_despite_resource_refusal() -> TestResult {
    exercise(false, ResourceReply::Normal)
}

#[test]
fn restores_n02_after_save_resource_disconnect() -> TestResult {
    exercise(true, ResourceReply::Disconnect)
}

#[test]
fn captures_p06_initial_wheel_despite_resource_disconnect() -> TestResult {
    exercise(false, ResourceReply::Disconnect)
}

#[test]
fn n02_restores_after_wrong_generation_resource_reply_and_fails() -> TestResult {
    exercise(true, ResourceReply::WrongGeneration)
}

#[test]
fn p06_fails_when_resource_reply_times_out() -> TestResult {
    exercise(false, ResourceReply::Timeout)
}

#[test]
fn n02_restores_after_atelier_refresh_disconnect() -> TestResult {
    exercise(true, ResourceReply::AtelierDisconnect)
}

#[test]
fn n02_capture_and_readmission_use_atelier_v1() -> TestResult {
    exercise(true, ResourceReply::Replay)
}

#[test]
fn p06_capture_and_readmission_use_atelier_v1() -> TestResult {
    exercise(false, ResourceReply::Replay)
}

#[test]
fn p06_rejects_wrong_resource_command_id_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::WrongCommand)
}

#[test]
fn p06_rejects_truncated_resource_body_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::TruncatedBody)
}

#[test]
fn p06_rejects_truncated_resource_prefix_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::TruncatedPrefix)
}

#[test]
fn p07_rejects_wrong_stale_resource_command_id_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::P07WrongCommand)
}

#[test]
fn p06_rejects_tls_eof_on_stale_save_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::TlsEof)
}

#[test]
fn p07_rejects_tls_eof_on_stale_reveal_and_preserves_wheel_evidence() -> TestResult {
    exercise(false, ResourceReply::P07TlsEof)
}

#[test]
fn n02_rejects_tls_eof_during_restore_after_verifying_allocation() -> TestResult {
    exercise(true, ResourceReply::TlsEof)
}

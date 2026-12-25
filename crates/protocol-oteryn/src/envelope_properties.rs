//! Properties for the player envelope registry. Payload-specific properties
//! live with the codec, since the envelope deliberately treats them as opaque.
use super::*;
use proptest::prelude::*;

#[derive(Debug)]
struct Values {
    id: [u8; 16],
    counter: u64,
    number: u32,
    text: String,
    payload: Vec<u8>,
    selected_capabilities: Vec<u32>,
}

fn values() -> impl Strategy<Value = Values> {
    (
        any::<[u8; 16]>(),
        prop_oneof![1..=u64::MAX, Just(1), Just(u64::MAX)],
        prop_oneof![1..=u32::MAX, Just(1), Just(u32::MAX)],
        "[a-zé]{1,64}",
        prop::collection::vec(any::<u8>(), 1..257),
        any::<bool>(),
    )
        .prop_map(|(mut id, counter, number, text, payload, trace)| {
            id[6] = id[6] & 15 | 0x70;
            id[8] = id[8] & 63 | 0x80;
            let selected_capabilities = if trace {
                vec![connection_trace::CAPABILITY_CONNECTION_TRACE_V1]
            } else {
                Vec::new()
            };
            Values {
                id,
                counter,
                number,
                text,
                payload,
                selected_capabilities,
            }
        })
}

type Result<T> = std::result::Result<T, FoundationProtocolError>;

fn resync_payload(sequence: u64, revisions: &[(u32, u64)]) -> Vec<u8> {
    let mut payload = Vec::new();
    push_scalar(&mut payload, 1, sequence);
    for &(domain, revision) in revisions {
        let mut entry = Vec::new();
        push_scalar(&mut entry, 1, u64::from(domain));
        push_scalar(&mut entry, 2, revision);
        push_bytes(&mut payload, 2, &entry);
    }
    payload
}

fn decode_resync(bytes: &[u8]) -> Result<(u64, Vec<(u32, u64)>)> {
    validate_resync_request_ingress(bytes)?;
    let mut cursor = 0;
    let mut sequence = 0;
    let mut revisions = Vec::new();
    while cursor < bytes.len() {
        match read_varint(bytes, &mut cursor)? {
            8 => sequence = read_varint(bytes, &mut cursor)?,
            18 => {
                let entry = unbounded_length_delimited(bytes, &mut cursor)?;
                let mut at = 0;
                let mut domain = 0;
                let mut revision = 0;
                while at < entry.len() {
                    match read_varint(entry, &mut at)? {
                        8 => {
                            domain = u32::try_from(read_varint(entry, &mut at)?)
                                .map_err(|_| FoundationProtocolError::MalformedEnvelope)?
                        }
                        16 => revision = read_varint(entry, &mut at)?,
                        _ => return Err(FoundationProtocolError::MalformedEnvelope),
                    }
                }
                revisions.push((domain, revision));
            }
            _ => return Err(FoundationProtocolError::MalformedEnvelope),
        }
    }
    Ok((sequence, revisions))
}

fn frame_strategy(kind: MessageType, v: &Values) -> Result<Vec<Vec<u8>>> {
    use MessageType::*;
    let session = GameSessionId::decode(&v.id)?;
    let generation = v.counter;
    let sequence = v.counter;
    let capabilities = &v.selected_capabilities;
    let trace = (!capabilities.is_empty()).then_some(&v.id);
    let material = Some(v.payload.as_slice());
    let bytes = match kind {
        ClientBootstrap => encode_client_bootstrap(&ClientBootstrapValue {
            schema_revision: v.number,
            character_id: CharacterId::decode(&v.id)?,
            admission_material: &v.payload,
            client_build_id: &v.text,
            supported_capabilities: capabilities,
        })?,
        ClientResume => recovery::encode_client_resume(&recovery::ClientResumeValue {
            game_session_id: session,
            reconnect_material: &v.payload,
            last_applied_server_sequence: sequence,
            schema_revision: v.number,
            client_build_id: &v.text,
            supported_capabilities: capabilities,
        })?,
        ServerAccepted => encode_server_accepted_with_reconnect_material(
            &ServerAcceptedValue {
                game_session_id: session,
                world_id: WorldId::decode(&v.id)?,
                channel_id: ChannelId::decode(&v.id)?,
                connection_generation: generation,
                current_server_sequence: sequence,
                next_command_id: v.counter,
                schema_revision: v.number,
                selected_capabilities: capabilities,
            },
            trace,
            material,
        )?,
        ServerResumeAccepted => encode_server_resume_accepted_inner(
            &ServerResumeAcceptedValue {
                game_session_id: session,
                connection_generation: generation,
                current_server_sequence: sequence,
                next_command_id: v.counter,
                schema_revision: v.number,
                selected_capabilities: capabilities,
            },
            trace,
            material,
        )?,
        ServerResumePrepared => {
            recovery::encode_resume_prepared(&recovery::ServerResumePrepared {
                game_session_id: session,
                reconnect_attempt_ref: v.counter,
                candidate_generation: generation.max(2),
                reconnect_material: &v.payload,
            })?
        }
        LivenessProbe => encode_liveness_probe(generation, v.counter)?,
        LivenessAck => encode_liveness_ack(generation, v.counter, sequence)?,
        ClientCommand => encode_client_command_for_session(
            generation,
            &ClientCommandValue {
                command_id: v.counter,
                command_type: v.number,
                payload: &v.payload,
            },
            &v.id,
        )?,
        CommandResult => encode_command_result(
            generation,
            sequence,
            v.counter,
            CommandStatus::Accepted,
            &v.payload,
        )?,
        StateDelta => encode_state_delta(
            generation,
            sequence,
            v.number,
            v.counter - 1,
            v.counter,
            v.number,
            &v.payload,
        )?,
        ResyncRequest => server_frame(
            kind,
            generation,
            0,
            &resync_payload(sequence, &[(v.number, v.counter)]),
        ),
        SnapshotBegin | SnapshotChunk | SnapshotCommit => {
            return encode_snapshot(
                generation,
                v.counter,
                sequence,
                &[DomainSnapshot {
                    domain_id: v.number,
                    revision: v.counter,
                    snapshot_type: v.number,
                    payload: &v.payload,
                }],
            );
        }
        ProtocolError => encode_command_protocol_error_inner(
            FoundationProtocolError::CommandSequenceGap,
            generation,
            v.counter,
            sequence,
            trace,
        )?,
    };
    Ok(vec![bytes])
}

fn reencode(frame: &WireEnvelopeView<'_>) -> Result<Vec<u8>> {
    use MessageType::*;
    let generation = frame.connection_generation();
    let sequence = frame.server_sequence();
    let payload = frame.payload();
    match frame.message_type() {
        ClientBootstrap => {
            let v = frame.client_bootstrap()?;
            encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: v.schema_revision,
                character_id: v.character_id,
                admission_material: v.admission_material,
                client_build_id: v.client_build_id,
                supported_capabilities: v.supported_capabilities,
            })
        }
        ClientResume => {
            let v = frame.client_resume()?;
            recovery::encode_client_resume(&recovery::ClientResumeValue {
                game_session_id: v.game_session_id,
                reconnect_material: v.reconnect_material,
                last_applied_server_sequence: v.last_applied_server_sequence,
                schema_revision: v.schema_revision,
                client_build_id: v.client_build_id,
                supported_capabilities: v.supported_capabilities,
            })
        }
        ServerAccepted => {
            let v = decode_server_accepted(payload)?;
            encode_server_accepted_with_reconnect_material(
                &ServerAcceptedValue {
                    game_session_id: v.game_session_id,
                    world_id: v.world_id,
                    channel_id: v.channel_id,
                    connection_generation: v.connection_generation,
                    current_server_sequence: v.current_server_sequence,
                    next_command_id: v.next_command_id,
                    schema_revision: v.schema_revision,
                    selected_capabilities: &v.selected_capabilities,
                },
                v.connection_trace.as_ref(),
                read_acceptance_reconnect_material(ServerAccepted, payload)?,
            )
        }
        ServerResumeAccepted => {
            let v = recovery::decode_server_resume_accepted(payload)?;
            encode_server_resume_accepted_inner(
                &ServerResumeAcceptedValue {
                    game_session_id: v.game_session_id,
                    connection_generation: v.connection_generation,
                    current_server_sequence: v.current_server_sequence,
                    next_command_id: v.next_command_id,
                    schema_revision: v.schema_revision,
                    selected_capabilities: &v.selected_capabilities,
                },
                v.connection_trace.as_ref(),
                read_acceptance_reconnect_material(ServerResumeAccepted, payload)?,
            )
        }
        ServerResumePrepared => {
            recovery::encode_resume_prepared(&recovery::decode_resume_prepared(payload)?)
        }
        LivenessProbe => encode_liveness_probe(generation, decode_liveness_probe(payload)?),
        LivenessAck => {
            let v = frame.liveness_ack(generation)?;
            encode_liveness_ack(
                generation,
                v.probe_id,
                v.last_applied_server_sequence
                    .ok_or(FoundationProtocolError::MalformedEnvelope)?,
            )
        }
        ClientCommand => {
            let v = frame.client_command(generation)?;
            let command = ClientCommandValue {
                command_id: v.command_id,
                command_type: v.command_type,
                payload: v.payload,
            };
            encode_client_command_with_session(
                generation,
                &command,
                frame
                    .client_command_session_id()?
                    .and_then(|id| id.try_into().ok()),
            )
        }
        CommandResult => {
            let v = decode_command_result(payload)?;
            encode_command_result(generation, sequence, v.command_id, v.status, v.payload)
        }
        StateDelta => encode_state_delta_body(generation, sequence, decode_state_delta(payload)?),
        ResyncRequest => {
            let (sequence, revisions) = decode_resync(payload)?;
            Ok(server_frame(
                ResyncRequest,
                generation,
                0,
                &resync_payload(sequence, &revisions),
            ))
        }
        ProtocolError => {
            let v = decode_protocol_error(payload)?;
            let error = FoundationProtocolError::CommandSequenceGap;
            if v.error_code != error.code() || v.disposition != error.disposition() {
                return Err(FoundationProtocolError::MalformedEnvelope);
            }
            encode_command_protocol_error_inner(
                error,
                generation,
                v.related_command_id,
                v.expected_command_id,
                v.connection_trace.as_ref(),
            )
        }
        SnapshotBegin | SnapshotChunk | SnapshotCommit => {
            Err(FoundationProtocolError::UnknownMessageType)
        }
    }
}

fn reencode_snapshot(frames: &[WireEnvelopeView<'_>]) -> Result<Vec<Vec<u8>>> {
    let [begin, chunks @ .., commit] = frames else {
        return Err(FoundationProtocolError::MalformedEnvelope);
    };
    let v = decode_snapshot_begin(begin.payload())?;
    if decode_snapshot_id(commit.payload())? != v.snapshot_id
        || chunks.len() != v.chunk_count as usize
    {
        return Err(FoundationProtocolError::SnapshotLimitExceeded);
    }
    let mut body = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let (decoded_index, data) = decode_snapshot_chunk_framing(chunk.payload())?;
        if index != decoded_index as usize || decode_snapshot_id(chunk.payload())? != v.snapshot_id
        {
            return Err(FoundationProtocolError::MalformedEnvelope);
        }
        body.extend(data);
    }
    if body.len() as u64 != v.total_encoded_bytes {
        return Err(FoundationProtocolError::SnapshotLimitExceeded);
    }
    encode_snapshot(
        begin.connection_generation(),
        v.snapshot_id,
        v.target_server_sequence,
        &decode_snapshot_body(&body)?,
    )
}

fn case<T, E: std::fmt::Debug>(
    value: std::result::Result<T, E>,
) -> std::result::Result<T, TestCaseError> {
    value.map_err(|error| TestCaseError::fail(format!("{error:?}")))
}

proptest! {
    #[test]
    fn every_player_message_round_trips(v in values()) {
        let registry: serde_json::Value = case(serde_json::from_str(PROTOCOL_OTERYN_V1_REGISTRY_JSON))?;
        let messages = registry["message_types"].as_array().ok_or_else(|| TestCaseError::fail("message_types registry"))?;
        for entry in messages {
            if entry["name"] == "ObserverEnvelopeV1" {
                observer_round_trip(&v)?;
                continue;
            }
            let id = entry["id"].as_u64().and_then(|id| u32::try_from(id).ok())
                .ok_or_else(|| TestCaseError::fail("message id"))?;
            let kind = case(MessageType::try_from(id))?;
            let bytes = case(frame_strategy(kind, &v))?;
            let decoded = case(bytes.iter().map(|wire| decode_wire_envelope(wire)).collect::<Result<Vec<_>>>())?;
            prop_assert!(decoded.iter().any(|frame| frame.message_type() == kind));
            for frame in &decoded {
                let direction = match entry["direction"].as_str() {
                    Some("CLIENT_TO_SERVER") => Direction::ClientToServer,
                    Some("SERVER_TO_CLIENT") => Direction::ServerToClient,
                    _ => return Err(TestCaseError::fail("message direction")),
                };
                case(frame.validate(direction, kind.phase() != Phase::Bootstrap))?;
            }
            let reencoded = if decoded.len() == 1 {
                vec![case(reencode(&decoded[0]))?]
            } else {
                case(reencode_snapshot(&decoded))?
            };
            prop_assert_eq!(reencoded, bytes, "{:?}", kind);
        }
    }
}

fn observer_round_trip(v: &Values) -> std::result::Result<(), TestCaseError> {
    use spectate::{Audience, EndReason, ObserverEnvelope, SpectateMessage};
    for message in [
        SpectateMessage::GrantSet(Audience::Code),
        SpectateMessage::GrantSet(Audience::Contacts),
        SpectateMessage::GrantRevoke,
        SpectateMessage::TargetState {
            active: v.counter.is_multiple_of(2),
            count: if v.counter.is_multiple_of(2) {
                (v.number % 51) as u8
            } else {
                0
            },
        },
        SpectateMessage::Stop,
        SpectateMessage::Frame {
            domain: 12,
            payload_type: 1,
            snapshot: false,
            payload: v.payload.clone(),
        },
        SpectateMessage::End(EndReason::Overload),
        SpectateMessage::NotAvailable,
        SpectateMessage::NotAllowed,
        SpectateMessage::Keepalive,
    ] {
        let value = ObserverEnvelope {
            generation: v.counter,
            message,
        };
        let encoded = case(Vec::<u8>::try_from(&value))?;
        let decoded = case(ObserverEnvelope::try_from(encoded.as_slice()))?;
        prop_assert_eq!(case(Vec::<u8>::try_from(&decoded))?, encoded);
        prop_assert_eq!(decoded, value);
    }
    Ok(())
}

fn add_unknown_field(payload: &[u8], size: usize) -> Result<Vec<u8>> {
    let remaining = size
        .checked_sub(payload.len())
        .ok_or(FoundationProtocolError::PayloadLimitExceeded)?;
    for count in remaining.saturating_sub(12)..remaining {
        let mut field = Vec::new();
        push_varint(&mut field, (99 << 3) | 2);
        push_varint(&mut field, count as u64);
        if field.len() + count == remaining {
            let mut result = payload.to_vec();
            result.extend(field);
            result.resize(size, 0);
            return Ok(result);
        }
    }
    Err(FoundationProtocolError::PayloadLimitExceeded)
}

#[test]
fn bootstrap_messages_fit_with_maximum_fields() -> Result<()> {
    use MessageType::*;
    let mut id = [1; 16];
    id[6] = 0x71;
    id[8] = 0x81;
    // Clients may advertise unregistered numbers. Use five-byte varints throughout.
    let capabilities: Vec<u32> =
        (u32::MAX - (MAX_CAPABILITY_COUNT as u32 - 1)..=u32::MAX).collect();
    let build = "é".repeat(MAX_CLIENT_BUILD_ID_BYTES / 2);
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: u32::MAX,
        character_id: CharacterId::decode(&id)?,
        admission_material: &vec![1; MAX_ADMISSION_MATERIAL_BYTES],
        client_build_id: &build,
        supported_capabilities: &capabilities,
    })?;
    let resume = recovery::encode_client_resume(&recovery::ClientResumeValue {
        game_session_id: GameSessionId::decode(&id)?,
        reconnect_material: &vec![1; MAX_RECONNECT_MATERIAL_BYTES],
        last_applied_server_sequence: u64::MAX,
        schema_revision: u32::MAX,
        client_build_id: &build,
        supported_capabilities: &capabilities,
    })?;
    for bytes in [bootstrap, resume] {
        let frame = decode_wire_envelope(&bytes)?;
        assert!(frame.payload().len() <= MAX_BOOTSTRAP_PAYLOAD_BYTES);
        assert_eq!(reencode(&frame)?, bytes);
        let exact = add_unknown_field(frame.payload(), MAX_BOOTSTRAP_PAYLOAD_BYTES)?;
        let oversized = add_unknown_field(frame.payload(), MAX_BOOTSTRAP_PAYLOAD_BYTES + 1)?;
        assert!(decode_wire_envelope(&server_frame(frame.message_type(), 0, 0, &exact)).is_ok());
        assert_eq!(
            decode_wire_envelope(&server_frame(frame.message_type(), 0, 0, &oversized)),
            Err(FoundationProtocolError::BootstrapLimitExceeded)
        );
    }

    let proof = vec![1; MAX_GAME_RECONNECT_MATERIAL_BYTES];
    let prepared = recovery::encode_resume_prepared(&recovery::ServerResumePrepared {
        game_session_id: GameSessionId::decode(&id)?,
        reconnect_attempt_ref: u64::MAX,
        candidate_generation: u64::MAX,
        reconnect_material: &proof,
    })?;
    let frame = decode_wire_envelope(&prepared)?;
    assert_eq!(frame.message_type(), ServerResumePrepared);
    assert_eq!(reencode(&frame)?, prepared);
    let mut oversized = Vec::new();
    push_bytes(&mut oversized, 1, &id);
    push_scalar(&mut oversized, 2, u64::MAX);
    push_scalar(&mut oversized, 3, u64::MAX);
    push_bytes(&mut oversized, 4, &vec![1; proof.len() + 1]);
    assert_eq!(
        decode_wire_envelope(&server_frame(ServerResumePrepared, 0, 0, &oversized)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );
    Ok(())
}

#[test]
fn sequenced_messages_fit_with_maximum_payloads() -> Result<()> {
    use MessageType::*;
    let max = u64::MAX;
    let data = vec![0; MAX_COMMAND_PAYLOAD_BYTES];
    let command = encode_client_command(
        max,
        &ClientCommandValue {
            command_id: max,
            command_type: u32::MAX,
            payload: &data,
        },
    )?;
    let data = vec![0; MAX_COMMAND_RESULT_PAYLOAD_BYTES];
    let result =
        encode_command_result(max, max, max, CommandStatus::DuplicateOutcomeExpired, &data)?;
    let data = vec![0; MAX_STATE_DELTA_PAYLOAD_BYTES];
    let delta = encode_state_delta(max, max, u32::MAX, max - 1, max, u32::MAX, &data)?;
    for (wire, kind, field, limit) in [
        (command, ClientCommand, 4, MAX_COMMAND_PAYLOAD_BYTES),
        (result, CommandResult, 5, MAX_COMMAND_RESULT_PAYLOAD_BYTES),
        (delta, StateDelta, 5, MAX_STATE_DELTA_PAYLOAD_BYTES),
    ] {
        assert!(wire.len() <= MAX_WIRE_FRAME_BYTES as usize);
        let view = decode_wire_envelope(&wire)?;
        assert_eq!(view.message_type(), kind);
        assert_eq!(reencode(&view)?, wire);
        let mut cursor = 0;
        let mut oversized = Vec::new();
        while cursor < view.payload().len() {
            let start = cursor;
            let key = read_varint(view.payload(), &mut cursor)?;
            skip_field(view.payload(), &mut cursor, (key & 7) as u8)?;
            if decode_field_number(key)? == field {
                push_bytes(&mut oversized, field, &vec![0; limit + 1]);
            } else {
                oversized.extend_from_slice(&view.payload()[start..cursor]);
            }
        }
        assert_eq!(
            decode_wire_envelope(&server_frame(kind, max, view.server_sequence(), &oversized)),
            Err(FoundationProtocolError::PayloadLimitExceeded)
        );
    }
    Ok(())
}

#[test]
fn frame_and_snapshot_fit_at_declared_sizes() -> Result<()> {
    use MessageType::*;
    let max = u64::MAX;
    let frame_limit = MAX_WIRE_FRAME_BYTES as usize;
    let protocol_error = encode_protocol_error(FoundationProtocolError::CommandSequenceGap, max)?;
    let base = decode_wire_envelope(&protocol_error)?;
    // Solve the length of the embedded message, including the envelope's varint prefix.
    let mut maximum = None;
    for length in frame_limit - 32..frame_limit {
        let wire = server_frame(
            ProtocolError,
            max,
            0,
            &add_unknown_field(base.payload(), length)?,
        );
        if wire.len() == frame_limit {
            maximum = Some(wire);
            break;
        }
    }
    let bytes = maximum.ok_or(FoundationProtocolError::MalformedFrame)?;
    let mut framed = MAX_WIRE_FRAME_BYTES.to_be_bytes().to_vec();
    framed.extend_from_slice(&bytes);
    assert!(decode_framed_envelope(&framed).is_ok());
    framed[..4].copy_from_slice(&(MAX_WIRE_FRAME_BYTES + 1).to_be_bytes());
    framed.push(0);
    assert_eq!(
        decode_framed_envelope(&framed),
        Err(FoundationProtocolError::FrameTooLarge)
    );

    let bytes = vec![0; MAX_SNAPSHOT_CHUNK_BYTES];
    let frames = encode_snapshot(
        max,
        max,
        max,
        &[DomainSnapshot {
            domain_id: u32::MAX,
            revision: max,
            snapshot_type: u32::MAX,
            payload: &bytes,
        }],
    )?;
    let views = frames
        .iter()
        .map(|wire| decode_wire_envelope(wire))
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(
        decode_snapshot_chunk_framing(views[1].payload())?.1.len(),
        MAX_SNAPSHOT_CHUNK_BYTES
    );
    assert_eq!(reencode_snapshot(&views)?, frames);

    let mut oversized = Vec::new();
    push_scalar(&mut oversized, 1, max);
    push_bytes(&mut oversized, 3, &vec![0; MAX_SNAPSHOT_CHUNK_BYTES + 1]);
    assert_eq!(
        decode_snapshot_chunk_framing(&oversized),
        Err(FoundationProtocolError::SnapshotLimitExceeded)
    );

    let valid = &views[0].payload();
    for (field, limit) in [
        (2, u64::from(MAX_SNAPSHOT_CHUNKS)),
        (3, MAX_SNAPSHOT_ASSEMBLED_BYTES),
    ] {
        for extra in [0, 1] {
            let mut payload = Vec::new();
            let mut cursor = 0;
            while cursor < valid.len() {
                let start = cursor;
                let key = read_varint(valid, &mut cursor)?;
                skip_field(valid, &mut cursor, (key & 7) as u8)?;
                if decode_field_number(key)? == field {
                    push_scalar(&mut payload, field, limit + extra);
                } else {
                    payload.extend_from_slice(&valid[start..cursor]);
                }
            }
            assert_eq!(decode_snapshot_begin(&payload).is_ok(), extra == 0);
        }
    }
    Ok(())
}

#[test]
fn client_handshakes_require_v1_protocol_profile_and_schema_semantics() {
    let id = test_uuid_v7(1);
    for (message_type, payload, expected) in [
        (
            1,
            test_client_bootstrap_payload(2, 1, 1, &id, &[]),
            FoundationProtocolError::ProtocolMajorMismatch,
        ),
        (
            1,
            test_client_bootstrap_payload(1, 2, 1, &id, &[]),
            FoundationProtocolError::TransportProfileMismatch,
        ),
        (
            1,
            test_client_bootstrap_payload(1, 1, 0, &id, &[]),
            FoundationProtocolError::MalformedEnvelope,
        ),
        (
            3,
            test_client_resume_payload(2, 1, 1, &id, &[]),
            FoundationProtocolError::ProtocolMajorMismatch,
        ),
        (
            3,
            test_client_resume_payload(1, 2, 1, &id, &[]),
            FoundationProtocolError::TransportProfileMismatch,
        ),
        (
            3,
            test_client_resume_payload(1, 1, 0, &id, &[]),
            FoundationProtocolError::MalformedEnvelope,
        ),
    ] {
        assert_eq!(
            decode_wire_envelope(&test_envelope(message_type, &payload)),
            Err(expected)
        );
    }
}

#[test]
fn handshake_ingress_requires_exact_non_nil_uuidv7_identities() {
    let valid = test_uuid_v7(1);
    let nil = [0u8; 16];
    let short = [0u8; 15];
    let world = test_uuid_v7(2);
    let channel = test_uuid_v7(3);
    for (message_type, payload) in [
        (1, test_client_bootstrap_payload(1, 1, 1, &short, &[])),
        (3, test_client_resume_payload(1, 1, 1, &nil, &[])),
        (
            2,
            test_server_accepted_payload(1, 1, 1, [&nil, &world, &channel], &[]),
        ),
        (4, test_server_resume_accepted_payload(2, 1, 1, &short, &[])),
    ] {
        assert_eq!(
            decode_wire_envelope(&test_envelope(message_type, &payload)),
            Err(FoundationProtocolError::InvalidWireIdentifier)
        );
    }
    assert!(
        decode_wire_envelope(&test_envelope(
            2,
            &test_server_accepted_payload(1, 1, 1, [&valid, &world, &channel], &[])
        ))
        .is_ok()
    );
}

#[test]
fn accepted_messages_require_nonzero_authority_counters_and_schema() {
    let session = test_uuid_v7(1);
    let world = test_uuid_v7(2);
    let channel = test_uuid_v7(3);
    for (message_type, payload) in [
        (
            2,
            test_server_accepted_payload(0, 1, 1, [&session, &world, &channel], &[]),
        ),
        (
            2,
            test_server_accepted_payload(1, 0, 1, [&session, &world, &channel], &[]),
        ),
        (
            2,
            test_server_accepted_payload(1, 1, 0, [&session, &world, &channel], &[]),
        ),
        (
            4,
            test_server_resume_accepted_payload(0, 1, 1, &session, &[]),
        ),
        (
            4,
            test_server_resume_accepted_payload(2, 0, 1, &session, &[]),
        ),
        (
            4,
            test_server_resume_accepted_payload(2, 1, 0, &session, &[]),
        ),
    ] {
        assert_eq!(
            decode_wire_envelope(&test_envelope(message_type, &payload)),
            Err(FoundationProtocolError::MalformedEnvelope)
        );
    }
}

#[test]
fn semantic_handshakes_preserve_same_major_and_additive_unknown_field_compatibility()
-> Result<(), FoundationProtocolError> {
    let session = test_uuid_v7(1);
    let world = test_uuid_v7(2);
    let channel = test_uuid_v7(3);
    let mut payloads = [
        test_client_bootstrap_payload(1, 1, 2, &session, &[]),
        test_client_resume_payload(1, 1, 2, &session, &[]),
        test_server_accepted_payload(1, 1, 2, [&session, &world, &channel], &[]),
        test_server_resume_accepted_payload(2, 1, 2, &session, &[]),
    ];
    for (index, payload) in payloads.iter_mut().enumerate() {
        push_test_bytes_field(payload, 16, b"future-addition");
        let message_type = [1u8, 3, 2, 4][index];
        assert_eq!(
            decode_wire_envelope(&test_envelope(message_type, payload))?.payload(),
            payload
        );
    }
    Ok(())
}

#[test]
fn duplicate_singular_handshake_fields_fail_closed() {
    let session = test_uuid_v7(1);
    let world = test_uuid_v7(2);
    let channel = test_uuid_v7(3);
    let mut bootstrap = test_client_bootstrap_payload(1, 1, 1, &session, &[]);
    push_test_varint_field(&mut bootstrap, 1, 1);
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &bootstrap)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );

    let mut accepted = test_server_accepted_payload(1, 1, 1, [&session, &world, &channel], &[]);
    push_test_varint_field(&mut accepted, 4, 1);
    assert_eq!(
        decode_wire_envelope(&test_envelope(2, &accepted)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );
}

#[test]
fn protobuf_field_numbers_cannot_wrap_into_known_fields() -> Result<(), FoundationProtocolError> {
    let oversized_message_field = (1u64 << 32) + 1;
    let oversized_payload_field = (1u64 << 32) + 4;
    let mut raw = test_varint((oversized_message_field << 3) as usize);
    raw.push(0x01);
    raw.extend(test_varint(((oversized_payload_field << 3) | 2) as usize));
    raw.push(0x00);
    assert_eq!(
        decode_wire_envelope(&raw),
        Err(FoundationProtocolError::MalformedEnvelope)
    );

    let oversized_nested_field = (1u64 << 32) + 5;
    let mut payload = test_varint(((oversized_nested_field << 3) | 2) as usize);
    payload.push(0x00);
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &payload)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );
    Ok(())
}

#[test]
fn bootstrap_metadata_limits_cover_build_id_and_capabilities() -> Result<(), FoundationProtocolError>
{
    let build_128 = vec![b'a'; 128];
    let id = test_uuid_v7(1);
    let payload = test_client_bootstrap_payload_with_material_and_build(
        1,
        1,
        1,
        &id,
        &[],
        &[0xaa],
        &build_128,
    );
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &payload))?.payload(),
        payload
    );

    let build_129 = vec![b'a'; 129];
    let mut payload = vec![0x3a];
    payload.extend(test_varint(build_129.len()));
    payload.extend_from_slice(&build_129);
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &payload)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );

    let invalid_utf8 = [0x3a, 0x01, 0xff];
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &invalid_utf8)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );

    let resume_build_129 = vec![b'a'; 129];
    let mut resume_payload = vec![0x42];
    resume_payload.extend(test_varint(resume_build_129.len()));
    resume_payload.extend_from_slice(&resume_build_129);
    assert_eq!(
        decode_wire_envelope(&test_envelope(3, &resume_payload)),
        Err(FoundationProtocolError::MalformedEnvelope)
    );

    let mut packed = Vec::new();
    for capability in 1..=crate::MAX_CAPABILITY_COUNT {
        packed.extend(test_varint(capability));
    }
    let mut payload = test_client_bootstrap_payload(1, 1, 1, &id, &[]);
    payload.push(0x22);
    payload.extend(test_varint(packed.len()));
    payload.extend_from_slice(&packed);
    assert!(decode_wire_envelope(&test_envelope(1, &payload)).is_ok());

    packed.extend(test_varint(crate::MAX_CAPABILITY_COUNT + 1));
    let mut payload = vec![0x22];
    payload.extend(test_varint(packed.len()));
    payload.extend_from_slice(&packed);
    assert_eq!(
        decode_wire_envelope(&test_envelope(1, &payload)),
        Err(FoundationProtocolError::BootstrapLimitExceeded)
    );
    let mut resume_payload = vec![0x3a];
    resume_payload.extend(test_varint(packed.len()));
    resume_payload.extend_from_slice(&packed);
    assert_eq!(
        decode_wire_envelope(&test_envelope(3, &resume_payload)),
        Err(FoundationProtocolError::BootstrapLimitExceeded)
    );

    for invalid_caps in [[1usize, 1usize], [2usize, 1usize]] {
        let mut packed = Vec::new();
        for capability in invalid_caps {
            packed.extend(test_varint(capability));
        }
        let mut payload = vec![0x22];
        payload.extend(test_varint(packed.len()));
        payload.extend_from_slice(&packed);
        assert_eq!(
            decode_wire_envelope(&test_envelope(1, &payload)),
            Err(FoundationProtocolError::InvalidCapabilitySet)
        );
    }
    Ok(())
}

#[test]
fn preadm_bootstrap_value_debug_redacts_grant() -> Result<(), FoundationProtocolError> {
    let value = ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&test_uuid_v7(4))?,
        admission_material: b"private-admission-grant",
        client_build_id: "debug-redaction-test",
        supported_capabilities: &[],
    };
    let debug = format!("{value:?}");
    assert!(debug.contains("[REDACTED]"));
    assert!(!debug.contains("private-admission-grant"));
    assert!(!debug.contains(&format!("{:?}", value.admission_material)));
    Ok(())
}

#[test]
fn bootstrap_language_is_optional_bounded_and_singular() -> Result<(), FoundationProtocolError> {
    let value = ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&test_uuid_v7(4))?,
        admission_material: b"test",
        client_build_id: "fixture",
        supported_capabilities: &[],
    };
    let legacy = encode_client_bootstrap(&value)?;
    assert_eq!(
        decode_wire_envelope(&legacy)?.client_bootstrap()?.language,
        None
    );
    for code in ["en", "de", "es", "pl", "pt", "sv"] {
        let wire = encode_client_bootstrap_with_language(&value, Some(code))?;
        let envelope = decode_wire_envelope(&wire)?;
        assert_eq!(envelope.client_bootstrap()?.language, Some(code));
        let mut duplicate = envelope.payload().to_vec();
        push_bytes(&mut duplicate, 18, code.as_bytes());
        assert!(decode_wire_envelope(&test_envelope(1, &duplicate)).is_err());
    }
    for invalid in ["", "p", "POL", "PL", "p1"] {
        assert!(encode_client_bootstrap_with_language(&value, Some(invalid)).is_err());
    }
    Ok(())
}

#[test]
fn preadm_bootstrap_view_debug_redacts_grant() -> Result<(), FoundationProtocolError> {
    let view = ClientBootstrapView {
        language: None,
        protocol_major: 1,
        transport_profile: 1,
        schema_revision: 1,
        character_id: CharacterId::decode(&test_uuid_v7(4))?,
        admission_material: b"private-admission-grant",
        client_build_id: "debug-redaction-test",
        supported_capabilities: &[],
    };
    let debug = format!("{view:?}");
    assert!(debug.contains("[REDACTED]"));
    assert!(!debug.contains("private-admission-grant"));
    assert!(!debug.contains(&format!("{:?}", view.admission_material)));
    Ok(())
}

fn reconnect_acceptances(material: Option<&[u8]>) -> Result<[Vec<u8>; 2], FoundationProtocolError> {
    let session = GameSessionId::decode(&test_uuid_v7(1))?;
    let admission = ServerAcceptedValue {
        game_session_id: session,
        world_id: WorldId::decode(&test_uuid_v7(2))?,
        channel_id: ChannelId::decode(&test_uuid_v7(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: &[],
    };
    let resume = ServerResumeAcceptedValue {
        game_session_id: session,
        connection_generation: 2,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: &[],
    };
    Ok([
        encode_server_accepted_with_reconnect_material(&admission, None, material)?,
        encode_server_resume_accepted_with_reconnect_material(&resume, material)?,
    ])
}

#[test]
fn new_acceptance_decoder_accepts_old_messages_without_reconnect_material()
-> Result<(), FoundationProtocolError> {
    for wire in reconnect_acceptances(None)? {
        let envelope = decode_wire_envelope(&wire)?;
        assert_eq!(envelope.reconnect_material()?, None);
    }
    Ok(())
}

#[test]
fn old_acceptance_decoder_skips_reconnect_material() -> Result<(), FoundationProtocolError> {
    let material = b"opaque reconnect credential";
    for (old, new) in reconnect_acceptances(None)?
        .iter()
        .zip(reconnect_acceptances(Some(material))?.iter())
    {
        let old = decode_wire_envelope(old)?;
        let new = decode_wire_envelope(new)?;
        assert_eq!(new.reconnect_material()?, Some(material.as_slice()));
        // Exercise the pre-extension ingress validator with both payloads.
        validate_server_acceptance_ingress(old.message_type(), old.payload())?;
        validate_server_acceptance_ingress(new.message_type(), new.payload())?;
        assert_eq!(old.message_type(), new.message_type());
        assert!(new.payload().starts_with(old.payload()));
    }
    Ok(())
}

#[test]
fn acceptance_ingress_rejects_empty_oversize_and_duplicate_reconnect_material()
-> Result<(), FoundationProtocolError> {
    let session = test_uuid_v7(1);
    let world = test_uuid_v7(2);
    let channel = test_uuid_v7(3);
    let oversized = [1; 2049];
    for (message, field, payload) in [
        (
            2,
            12,
            test_server_accepted_payload(1, 1, 1, [&session, &world, &channel], &[]),
        ),
        (
            4,
            8,
            test_server_resume_accepted_payload(2, 1, 1, &session, &[]),
        ),
    ] {
        for material in [&[][..], oversized.as_slice()] {
            let mut invalid = payload.clone();
            push_bytes(&mut invalid, field, material);
            assert!(decode_wire_envelope(&test_envelope(message, &invalid)).is_err());
        }
        let mut duplicate = payload;
        push_bytes(&mut duplicate, field, &[1]);
        push_bytes(&mut duplicate, field, &[2]);
        assert!(decode_wire_envelope(&test_envelope(message, &duplicate)).is_err());
    }
    Ok(())
}

#[test]
fn reconnect_frames_redact_material_from_debug_output() -> Result<(), FoundationProtocolError> {
    let material = [173, 182, 193, 204, 215, 226, 237];
    let unredacted = format!("{material:?}");
    let sequence = unredacted.trim_matches(['[', ']']);
    let session = GameSessionId::decode(&test_uuid_v7(1))?;
    let resume = recovery::ClientResumeValue {
        game_session_id: session,
        reconnect_material: &material,
        last_applied_server_sequence: 0,
        schema_revision: 1,
        client_build_id: "test-client",
        supported_capabilities: &[],
    };
    let frame = recovery::encode_client_resume(&resume)?;
    let request = decode_wire_envelope(&frame)?;
    for diagnostic in [
        format!("{resume:?}"),
        format!("{request:?}"),
        format!("{:?}", request.client_resume()?),
    ] {
        assert!(!diagnostic.contains(sequence));
    }
    for frame in reconnect_acceptances(Some(&material))? {
        let acceptance = decode_wire_envelope(&frame)?;
        assert!(!format!("{acceptance:?}").contains(sequence));
    }
    Ok(())
}

#[test]
fn fast_reconnect_prepared_is_a_bounded_bootstrap_response() -> Result<(), FoundationProtocolError>
{
    let mut payload = Vec::new();
    push_bytes(&mut payload, 1, &test_uuid_v7(1));
    push_scalar(&mut payload, 2, 79);
    push_scalar(&mut payload, 3, 2);
    push_bytes(&mut payload, 4, b"inactive successor");
    let mut wire = Vec::new();
    push_scalar(&mut wire, 1, 6440);
    push_bytes(&mut wire, 4, &payload);
    let frame = decode_wire_envelope(&wire)?;
    assert_eq!(frame.message_type() as u32, 6440);
    assert_eq!(frame.message_type().direction(), Direction::ServerToClient);
    assert_eq!(frame.message_type().phase(), Phase::Bootstrap);
    let prepared = recovery::decode_resume_prepared(frame.payload())?;
    assert_eq!(
        prepared.game_session_id,
        GameSessionId::decode(&test_uuid_v7(1))?
    );
    assert_eq!(prepared.reconnect_attempt_ref, 79);
    assert_eq!(prepared.candidate_generation, 2);
    assert_eq!(prepared.reconnect_material, b"inactive successor");
    assert_eq!(recovery::encode_resume_prepared(&prepared)?, wire);
    let mut malformed = Vec::new();
    push_scalar(&mut malformed, 1, 6440);
    push_bytes(&mut malformed, 4, &[]);
    assert!(decode_wire_envelope(&malformed).is_err());
    Ok(())
}

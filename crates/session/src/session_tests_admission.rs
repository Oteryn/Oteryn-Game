#[test]
fn admission_retains_the_server_connection_trace() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1;

    const CAPS: &[u32] = &[CAPABILITY_CONNECTION_TRACE_V1];
    block_on(async {
        let trace = uuid_v7(9);
        let (client, mut server) = tokio::io::duplex(4096);
        let peer = tokio::spawn(async move {
            read_frame(&mut server).await?;
            let accepted = ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&uuid_v7(1))?,
                world_id: WorldId::decode(&uuid_v7(2))?,
                channel_id: ChannelId::decode(&uuid_v7(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: CAPS,
            };
            let frame = oteryn_protocol_oteryn::encode_server_accepted_with_trace(&accepted, &trace)?;
            write_frame(&mut server, &frame).await?;
            send_join_domains(&mut server, CAPS, &[], (1, spatial(0)), &[], (5, 40)).await
        });
        let session = Session::admit(client, admission_with(CAPS)?).await?;
        peer.await??;
        assert_eq!(session.admission_connection_trace(), Some(trace));
        Ok(())
    })?
}

/// A peer that closes before `ServerAccepted` fails admission closed: no session.
#[test]
fn a_stream_closed_before_admission_fails_closed() -> Result<(), BoxError> {
    block_on(async {
        let (client, server) = tokio::io::duplex(1024);
        drop(server);
        let result = Session::admit(client, admission()?).await;
        assert!(matches!(result, Err(SessionError::Io(_))));
        Ok(())
    })?
}
/// Reads the bootstrap, answers with one `ProtocolError` at generation 0, then closes.
async fn refuse_admission(
    error: FoundationProtocolError,
) -> Result<Result<Session<DuplexStream>, SessionError>, BoxError> {
    let (client, mut server) = tokio::io::duplex(1024);
    let peer = tokio::spawn(async move {
        read_frame(&mut server).await?;
        write_frame(
            &mut server,
            &oteryn_protocol_oteryn::encode_protocol_error(error, 0)?,
        )
        .await?;
        Ok::<_, BoxError>(())
    });
    let result = Session::admit(client, admission()?).await;
    peer.await??;
    Ok(result)
}

/// N8: a refusal frame with a code in 1100..=1199 surfaces the code, and the code maps to
/// its FND-04A class; any other `ProtocolError` stays `NotAdmitted`.
#[test]
fn an_admission_refusal_frame_surfaces_its_code() -> Result<(), BoxError> {
    block_on(async {
        for (error, class) in [
            (
                FoundationProtocolError::AdmissionGrantExpired,
                (
                    AdmissionProgression::Terminal,
                    AdmissionPublicClass::RetryLogin,
                ),
            ),
            (
                FoundationProtocolError::AdmissionGrantSecurityEvidenceStale,
                (
                    AdmissionProgression::Retryable,
                    AdmissionPublicClass::TemporarilyUnavailable,
                ),
            ),
            (
                FoundationProtocolError::AdmissionIncumbentProtected,
                (
                    AdmissionProgression::Terminal,
                    AdmissionPublicClass::CharacterAlreadyActive,
                ),
            ),
        ] {
            let result = refuse_admission(error).await?;
            let Err(SessionError::AdmissionRefused { code }) = result else {
                return Err(format!("{error:?}: {:?}", result.err()).into());
            };
            assert_eq!(code, error.code());
            assert_eq!(admission_refusal_class(code), Some(class));
        }
        let result = refuse_admission(FoundationProtocolError::ProtocolMajorMismatch).await?;
        assert!(matches!(
            result,
            Err(SessionError::NotAdmitted(MessageType::ProtocolError))
        ));
        Ok(())
    })?
}

/// A join the server cannot serve now keeps its retryable code.
#[test]
fn an_unavailable_join_keeps_its_code() -> Result<(), BoxError> {
    block_on(async {
        let result = refuse_admission(FoundationProtocolError::SessionJoinUnavailable).await?;
        let Err(SessionError::ServerProtocolError { code, .. }) = result else {
            return Err(format!("{:?}", result.err()).into());
        };
        assert_eq!(code, FoundationProtocolError::SessionJoinUnavailable.code());
        Ok(())
    })?
}

/// An unassigned code in the admission range is still a refusal; the client reads it as
/// generic `TEMPORARILY_UNAVAILABLE` with no retry.
#[test]
fn an_unknown_admission_code_is_generic_and_terminal() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(1024);
        let peer = tokio::spawn(async move {
            read_frame(&mut server).await?;
            // Type 14, generation 0; payload: code 1150 (varint fe 08), TRANSPORT_FATAL.
            let frame = [0x08, 0x0e, 0x22, 0x05, 0x08, 0xfe, 0x08, 0x10, 0x04];
            write_frame(&mut server, &frame).await?;
            Ok::<_, BoxError>(())
        });
        let result = Session::admit(client, admission()?).await;
        peer.await??;
        let Err(SessionError::AdmissionRefused { code }) = result else {
            return Err(format!("{:?}", result.err()).into());
        };
        assert_eq!(code, 1150);
        assert_eq!(
            admission_refusal_class(code),
            Some((
                AdmissionProgression::Terminal,
                AdmissionPublicClass::TemporarilyUnavailable
            ))
        );
        Ok(())
    })?
}

/// N8 fixes the refusal shape: a refusal-range code with any other disposition or with a
/// correlation field is not an admission refusal and fails closed as `NotAdmitted`.
#[test]
fn a_misshapen_admission_refusal_fails_closed() -> Result<(), BoxError> {
    block_on(async {
        // Type 14, generation 0; code 1103 (varint cf 08) plus the listed fields.
        for payload in [
            &[0x08, 0xcf, 0x08, 0x10, 0x01][..],
            &[0x08, 0xcf, 0x08, 0x10, 0x04, 0x18, 0x01],
            &[0x08, 0xcf, 0x08, 0x10, 0x04, 0x20, 0x01],
            &[0x08, 0xcf, 0x08, 0x10, 0x04, 0x28, 0x01],
        ] {
            let mut frame = vec![0x08, 0x0e, 0x22, u8::try_from(payload.len())?];
            frame.extend_from_slice(payload);
            let (client, mut server) = tokio::io::duplex(1024);
            let peer = tokio::spawn(async move {
                read_frame(&mut server).await?;
                write_frame(&mut server, &frame).await?;
                Ok::<_, BoxError>(())
            });
            let result = Session::admit(client, admission()?).await;
            peer.await??;
            assert!(
                matches!(
                    result,
                    Err(SessionError::NotAdmitted(MessageType::ProtocolError))
                ),
                "{payload:02x?}: {:?}",
                result.err()
            );
        }
        Ok(())
    })?
}

const GATED_DOMAIN: u32 = STATE_DOMAIN_CHARACTER_CHARMS;
const GATED_COMMAND: u32 = COMMAND_TYPE_CHARM_ASSIGN_INTENT;
const GATED_CAPABILITY: u32 = CAPABILITY_BESTIARY_CHARMS_V1;

/// Reads the bootstrap (asserting the advertised set), admits with `selected`, and sends a
/// join snapshot carrying the two core domains plus `extra` (domain, revision) payload `b"snap"`.
async fn join_peer(
    stream: &mut DuplexStream,
    advertised: &[u32],
    selected: &[u32],
    extra: &[(u32, u64)],
) -> Result<(), BoxError> {
    join_peer_with(
        stream,
        advertised,
        selected,
        extra,
        (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)),
        &[],
    )
    .await
}

/// `join_peer` with the domain-1 snapshot `(type, payload)` the test chooses.
pub(super) async fn join_peer_with(
    stream: &mut DuplexStream,
    advertised: &[u32],
    selected: &[u32],
    extra: &[(u32, u64)],
    spatial_snapshot: (u32, Vec<u8>),
    raw: &[(u32, u64, u32, Vec<u8>)],
) -> Result<(), BoxError> {
    join_peer_with_spatial_baseline(stream, advertised, selected, extra, spatial_snapshot, raw, (5, 40)).await
}

pub(super) async fn join_peer_with_spatial_baseline(
    stream: &mut DuplexStream,
    advertised: &[u32],
    selected: &[u32],
    extra: &[(u32, u64)],
    spatial_snapshot: (u32, Vec<u8>),
    raw: &[(u32, u64, u32, Vec<u8>)],
    (spatial_revision, snapshot_sequence): (u64, u64),
) -> Result<(), BoxError> {
    let bootstrap = read_frame(stream).await?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        advertised
    );
    write_frame(
        stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&uuid_v7(1))?,
            world_id: WorldId::decode(&uuid_v7(2))?,
            channel_id: ChannelId::decode(&uuid_v7(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: selected,
        })?,
    )
    .await?;
    send_join_domains(
        stream,
        selected,
        extra,
        spatial_snapshot,
        raw,
        (spatial_revision, snapshot_sequence),
    )
    .await
}

async fn send_join_domains(
    stream: &mut DuplexStream,
    selected: &[u32],
    extra: &[(u32, u64)],
    spatial_snapshot: (u32, Vec<u8>),
    raw: &[(u32, u64, u32, Vec<u8>)],
    (spatial_revision, snapshot_sequence): (u64, u64),
) -> Result<(), BoxError> {
    let (spatial_type, spatial_payload) = spatial_snapshot;
    let overlay_payload = encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay snapshot: {error:?}"))?;
    let mut domains = vec![DomainSnapshot {
        domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        revision: spatial_revision,
        snapshot_type: spatial_type,
        payload: &spatial_payload,
    }];
    // Bundle Worlds replace the legacy overlay with capability 18's map snapshot.
    if !selected.contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1) {
        domains.push(DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 2,
            snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay_payload,
        });
    }
    for &(domain_id, revision) in extra {
        domains.push(DomainSnapshot {
            domain_id,
            revision,
            snapshot_type: 1,
            payload: b"snap",
        });
    }
    for (domain_id, revision, snapshot_type, payload) in raw {
        domains.push(DomainSnapshot {
            domain_id: *domain_id,
            revision: *revision,
            snapshot_type: *snapshot_type,
            payload,
        });
    }
    for frame in encode_single_chunk_snapshot(1, 1, snapshot_sequence, &domains)? {
        write_frame(stream, &frame).await?;
    }
    Ok(())
}

pub(super) fn admission_with(supported: &'static [u32]) -> Result<Admission<'static>, BoxError> {
    Ok(Admission {
        appearance_items: None,
        supported_capabilities: supported,
        ..admission()?
    })
}

#[test]
fn gap_cl1_advertises_existing_character_tab_capability() {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&199));
    assert!(gated_routes().any(|(id, commands, _)| id == 199 && commands.contains(&388)));
}

#[test]
fn proficiency_state_is_advertised_and_uses_the_real_gated_command_route()
-> Result<(), &'static str> {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&448));
    let route = gated_routes()
        .find(|(capability, _, _)| *capability == 448)
        .ok_or("missing proficiency state route")?;
    assert_eq!(route.1, &[732]);
    assert!(route.2.is_empty());
    Ok(())
}

#[test]
fn admission_rejects_each_missing_extension_prerequisite() -> Result<(), BoxError> {
    block_on(async {
        for (extension, complete, required) in [
            (502, &[6, 13, 25][..], &[6, 13, 25][..]),
            (503, &[199][..], &[199][..]),
            (504, &[31][..], &[31][..]),
            (505, &[92, 450][..], &[450][..]),
            (506, &[199][..], &[199][..]),
            (507, &[9][..], &[9][..]),
            (508, &[4, 6][..], &[4, 6][..]),
            (509, &[6][..], &[6][..]),
            (510, &[4, 6, 12, 14][..], &[14][..]),
            (511, &[4, 6, 115][..], &[4, 115][..]),
        ] {
            let mut advertised = complete.to_vec();
            advertised.push(extension);
            for missing in required {
                let (client, mut server) = tokio::io::duplex(1024);
                let selected = advertised.iter().copied().filter(|id| id != missing).collect::<Vec<_>>();
                let peer = tokio::spawn(async move {
                    read_frame(&mut server).await?;
                    // Encode the common header and construct field 10 independently.
                    // The regular encoder itself refuses a non-closed selection.
                    let mut accepted = encode_server_accepted(&ServerAcceptedValue {
                        game_session_id: GameSessionId::decode(&uuid_v7(1))?,
                        world_id: WorldId::decode(&uuid_v7(2))?,
                        channel_id: ChannelId::decode(&uuid_v7(3))?,
                        connection_generation: 1,
                        current_server_sequence: 0,
                        next_command_id: 7,
                        schema_revision: 1,
                        selected_capabilities: &[],
                    })?;
                    for id in selected {
                        accepted.push(80);
                        if id < 128 {
                            accepted.push(id as u8);
                        } else {
                            accepted.extend([(id & 127) as u8 | 128, (id >> 7) as u8]);
                        }
                    }
                    accepted[3] = u8::try_from(accepted.len() - 4)?;
                    write_frame(&mut server, &accepted).await?;
                    Ok::<_, BoxError>(())
                });
                let admission = Admission {
                    supported_capabilities: &advertised,
                    ..admission()?
                };
                let result = Session::admit(client, admission).await;
                peer.await??;
                assert!(
                    matches!(
                        result,
                        Err(SessionError::Protocol(
                            FoundationProtocolError::InvalidCapabilitySet
                        ))
                    ),
                    "capability {extension}, missing {missing}"
                );
            }
        }
        Ok(())
    })?
}

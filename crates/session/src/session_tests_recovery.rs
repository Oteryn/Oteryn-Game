#[test]
fn recovery_preserves_identity_sequences_and_selection() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                for fault in 0..7 {
                    let (client, mut server) = tokio::io::duplex(16384);
                    let previous = RecoveryState {
                        reconnect_proof: None,
                        game_session_id: GameSessionId::decode(&uuid_v7(1))?,
                        world_id: uuid_v7(2),
                        activity_scope: None,
                        connection_generation: 1,
                        next_command_id: 7,
                        last_server_sequence: 40,
                        selected_capabilities: vec![],
                    };
                    let peer = tokio::spawn(async move {
                        let request = read_frame(&mut server).await?;
                        let envelope = decode_wire_envelope(&request)?;
                        let resume = envelope.client_resume()?;
                        assert_eq!(resume.game_session_id, GameSessionId::decode(&uuid_v7(1))?);
                        assert_eq!(resume.last_applied_server_sequence, 40);
                        assert_eq!(resume.reconnect_material, b"recovery");
                        let accepted =
                            oteryn_protocol_oteryn::encode_server_resume_accepted(
                                &oteryn_protocol_oteryn::ServerResumeAcceptedValue {
                                    game_session_id: GameSessionId::decode(&uuid_v7(
                                        if fault == 1 { 2 } else { 1 },
                                    ))?,
                                    connection_generation: if fault == 2 { 1 } else { 2 },
                                    current_server_sequence: if fault == 3 { 39 } else { 42 },
                                    next_command_id: if fault == 4 { 6 } else { 8 },
                                    schema_revision: 1,
                                    selected_capabilities: if fault == 5 { &[21] } else { &[] },
                                },
                            )?;
                        write_frame(&mut server, &accepted).await?;
                        if (1..=5).contains(&fault) {
                            return Ok::<_, BoxError>(());
                        }
                        let spatial = spatial(1);
                        let overlay = encode_world_object_overlay_snapshot(&[])
                            .map_err(|e| format!("{e:?}"))?;
                        for frame in encode_single_chunk_snapshot(
                            2,
                            2,
                            if fault == 6 { 41 } else { 42 },
                            &[
                                DomainSnapshot {
                                    domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                                    revision: 6,
                                    snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                                    payload: &spatial,
                                },
                                DomainSnapshot {
                                    domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                                    revision: 3,
                                    snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                                    payload: &overlay,
                                },
                            ],
                        )? {
                            write_frame(&mut server, &frame).await?;
                            if fault == 6 {
                                // The peer rejects SnapshotBegin; do not race its close with chunks.
                                return Ok(());
                            }
                        }
                        if fault == 0 {
                            let frame = read_frame(&mut server).await?;
                            assert_eq!(
                                decode_wire_envelope(&frame)?.client_command(2)?.command_id,
                                8
                            );
                            write_frame(
                                &mut server,
                                &encode_command_result(
                                    2,
                                    43,
                                    8,
                                    CommandStatus::Accepted,
                                    &encode_step_result(StepDisposition::Blocked),
                                )?,
                            )
                            .await?;
                        }
                        Ok(())
                    });
                    let result = Session::resume(
                        client,
                        previous,
                        Recovery {
                            reconnect_material: b"recovery",
                            schema_revision: 1,
                            client_build_id: "recovery-test",
                            deadline: DEADLINE,
                            appearance_items: None,
                        },
                    )
                    .await;
                    if fault == 0 {
                        let mut resumed = result?;
                        assert_eq!(resumed.next_command_id(), 8);
                        assert_eq!(resumed.last_server_sequence(), 42);
                        assert_eq!(resumed.world_spatial().actor_position.x, 1);
                        assert_eq!(
                            resumed.admission_snapshot(STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY),
                            Some(&GatedSnapshot {
                                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                                revision: 6,
                                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                                payload: spatial(1),
                            })
                        );
                        assert_eq!(
                            resumed.step(StepDirection::East).await?.disposition,
                            StepDisposition::Blocked
                        );
                    } else {
                        assert!(result.is_err(), "recovery accepted fault {fault}");
                    }
                    peer.await??;
                }
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "recovery test thread failed")?
}

#[test]
fn recovery_retains_unacknowledged_step_id_after_flushing_command() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let (client, mut server) = tokio::io::duplex(16384);
                let peer = tokio::spawn(async move {
                    join_peer_with(&mut server, &[13], &[], &[], (1, spatial(0)), &[]).await?;
                    let frame = read_frame(&mut server).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_id, 7);
                    assert_eq!(
                        command.command_type,
                        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    );
                    assert_eq!(
                        world_spatial::decode_step_intent(command.payload)
                            .map_err(|error| format!("step payload: {error:?}"))?,
                        StepDirection::East
                    );
                    Ok::<_, BoxError>(())
                });
                let session = Session::admit(client, admission()?).await?;
                let pending = session.disconnect_after_step(StepDirection::East).await?;
                assert_eq!(pending.next_command_id, 7);
                assert_eq!(pending.last_server_sequence, 40);
                peer.await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "pending recovery thread failed")?
}

/// A server that takes the resume but cannot join it sends `SESSION_JOIN_UNAVAILABLE` where
/// `ServerResumeAccepted` belongs; the client surfaces the code, not an unexpected message.
#[test]
fn resume_protocol_error_preserves_session_join_unavailable() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(16384);
        let peer = tokio::spawn(async move {
            read_frame(&mut server).await?;
            write_frame(
                &mut server,
                &oteryn_protocol_oteryn::encode_protocol_error(
                    FoundationProtocolError::SessionJoinUnavailable,
                    0,
                )?,
            )
            .await?;
            Ok::<(), BoxError>(())
        });
        let result = Session::resume(
            client,
            RecoveryState {
                        reconnect_proof: None,
                game_session_id: GameSessionId::decode(&uuid_v7(1))?,
                world_id: uuid_v7(2),
                activity_scope: None,
                connection_generation: 1,
                next_command_id: 7,
                last_server_sequence: 40,
                selected_capabilities: vec![],
            },
            Recovery {
                reconnect_material: b"recovery",
                schema_revision: 1,
                client_build_id: "recovery-test",
                deadline: DEADLINE,
                appearance_items: None,
            },
        )
        .await;
        assert!(
            matches!(
                &result,
                Err(SessionError::ServerProtocolError {
                    code: 1051,
                    connection_trace: None,
                })
            ),
            "{:?}",
            result.err()
        );
        peer.await??;
        Ok(())
    })?
}

#[test]
fn reconnect_uses_committed_proof() -> Result<(), BoxError> {
    exercise_fast_reconnect(false, FastAcceptance::Normal)
}

#[test]
fn reconnect_adopts_successor_proof() -> Result<(), BoxError> {
    exercise_fast_reconnect(true, FastAcceptance::Normal)
}

#[test]
fn reconnect_accepts_replayed_commit_once() -> Result<(), BoxError> {
    exercise_fast_reconnect(false, FastAcceptance::Replay)
}

#[test]
fn reconnect_acceptance_without_proof_keeps_session() -> Result<(), BoxError> {
    exercise_fast_reconnect(false, FastAcceptance::OmitProof)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FastAcceptance {
    Normal,
    Replay,
    OmitProof,
}

fn exercise_fast_reconnect(rotate_again: bool, acceptance: FastAcceptance) -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::{
        ServerResumeAcceptedValue, encode_server_resume_accepted_with_reconnect_material,
        recovery::{ServerResumePrepared, encode_resume_prepared},
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            block_on(async move {
                let session_id = GameSessionId::decode(&uuid_v7(1))?;
                let (initial, initial_peer) = logout_session(vec![]).await?;
                let mut previous = initial.disconnect();
                initial_peer.await??;
                for (generation, current, successor) in [
                    (2, b"current".as_slice(), b"second".as_slice()),
                    (3, b"second".as_slice(), b"third".as_slice()),
                ]
                .into_iter()
                .take(if rotate_again { 2 } else { 1 })
                {
                    let (client, mut server) = tokio::io::duplex(16384);
                    let peer = tokio::spawn(async move {
                        let prepare = read_frame(&mut server).await?;
                        let prepare_envelope = decode_wire_envelope(&prepare)?;
                        let prepare = prepare_envelope.client_resume()?;
                        assert_eq!(prepare.game_session_id, session_id);
                        assert_eq!(prepare.reconnect_material, current);
                        assert_eq!(prepare.last_applied_server_sequence, 38 + generation);
                        write_frame(
                            &mut server,
                            &encode_resume_prepared(&ServerResumePrepared {
                                game_session_id: session_id,
                                reconnect_attempt_ref: generation,
                                candidate_generation: generation,
                                reconnect_material: successor,
                            })?,
                        )
                        .await?;
                        let commit = read_frame(&mut server).await?;
                        let commit_envelope = decode_wire_envelope(&commit)?;
                        let commit = commit_envelope.client_resume()?;
                        assert_eq!(commit.game_session_id, prepare.game_session_id);
                        assert_eq!(commit.last_applied_server_sequence, prepare.last_applied_server_sequence);
                        assert_eq!(commit.supported_capabilities, prepare.supported_capabilities);
                        assert_eq!(commit.client_build_id, prepare.client_build_id);
                        assert_eq!(commit.schema_revision, prepare.schema_revision);
                        assert_eq!(commit.reconnect_material, successor);
                        let sequence = prepare.last_applied_server_sequence + 1;
                        let accepted = encode_server_resume_accepted_with_reconnect_material(
                            &ServerResumeAcceptedValue {
                                game_session_id: session_id,
                                connection_generation: generation,
                                current_server_sequence: sequence,
                                next_command_id: 7,
                                schema_revision: 1,
                                selected_capabilities: &[logout::CAPABILITY_LOGOUT_V1],
                            },
                            (acceptance != FastAcceptance::OmitProof).then_some(successor),
                        )?;
                        write_frame(&mut server, &accepted).await?;
                        if acceptance == FastAcceptance::Replay {
                            write_frame(&mut server, &accepted).await?;
                        }
                        for frame in encode_single_chunk_snapshot(
                            generation,
                            generation,
                            sequence,
                            &[
                                DomainSnapshot {
                                    domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                                    revision: 6,
                                    snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                                    payload: &spatial(1),
                                },
                                DomainSnapshot {
                                    domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                                    revision: 3,
                                    snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                                    payload: &encode_world_object_overlay_snapshot(&[])
                                        .map_err(|e| format!("{e:?}"))?,
                                },
                            ],
                        )? {
                            write_frame(&mut server, &frame).await?;
                        }
                        if acceptance == FastAcceptance::Replay {
                            write_frame(&mut server, &accepted).await?;
                        }
                        if acceptance != FastAcceptance::Normal {
                            let command = read_frame(&mut server).await?;
                            let envelope = decode_wire_envelope(&command)?;
                            assert_eq!(envelope.client_command(generation)?.command_id, 7);
                            write_frame(
                                &mut server,
                                &encode_command_result(
                                    generation,
                                    sequence + 1,
                                    7,
                                    CommandStatus::Accepted,
                                    &encode_step_result(StepDisposition::Blocked),
                                )?,
                            ).await?;
                        }
                        Ok::<_, BoxError>(())
                    });
                    let resume = Session::reconnect(
                        client,
                        previous,
                        Reconnect {
                            schema_revision: 1,
                            client_build_id: "reconnect-test",
                            deadline: DEADLINE,
                            appearance_items: None,
                        },
                    );
                    let mut resumed = resume.await?;
                    if acceptance != FastAcceptance::Normal {
                        assert_eq!(resumed.last_server_sequence(), 38 + generation + 1);
                        assert_eq!(resumed.step(StepDirection::East).await?.disposition, StepDisposition::Blocked);
                    }
                    previous = resumed.disconnect();
                    assert_eq!(previous.has_reconnect_proof(), acceptance != FastAcceptance::OmitProof);
                    peer.await??;
                }
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "reconnect test thread failed")?
}

#[test]
fn proof_not_in_debug_output() -> Result<(), BoxError> {
    let proof = b"secret-reconnect-proof";
    let recovery = Recovery {
        reconnect_material: proof,
        schema_revision: 1,
        client_build_id: "test",
        deadline: DEADLINE,
        appearance_items: None,
    };
    let debug = format!("{recovery:?}");
    assert!(!debug.contains(&format!("{:?}", proof.as_slice())));
    assert!(!debug.contains("secret-reconnect-proof"));
    assert_eq!(format!("{:?}", recovery::ReconnectProof::new(proof)), "[REDACTED]");
    block_on(async {
        let (session, peer) = logout_session(vec![]).await?;
        let debug = format!("{session:?}");
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("current"));
        assert!(!debug.contains("stream"));
        let debug = format!("{:?}", session.disconnect());
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("current"));
        peer.await??;
        Ok(())
    })?

}

#[test]
fn pending_spell_repair_keeps_liveness_and_promotes_on_the_same_connection()
-> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                struct RepairAuthority(tokio::sync::Notify);
                impl FreshAdmissionAuthority for RepairAuthority {
                    async fn admit(
                        &self,
                        _: FreshAdmissionAttempt<'_>,
                    ) -> Result<AdmittedSession, AdmissionRefusal> {
                        Err(AdmissionRefusal::Rejected)
                    }
                    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
                        Some(at(0))
                    }
                    async fn repair_pending_spells(&self, _: AdmittedSession) -> bool {
                        self.0.notified().await;
                        true
                    }
                }
                tokio::time::pause();
                let authority = RepairAuthority(tokio::sync::Notify::new());
                let mut admitted = positioned()?;
                admitted.first_entry = FirstEntryOutcome::AwaitingSpellRepair;
                let (mut server, mut client) = tokio::io::duplex(1 << 16);
                let serving = serve_admitted(&mut server, admitted, &authority, FAST);
                let reading = async {
                    let mut probes = 0;
                    loop {
                        let length = client.read_u32().await? as usize;
                        let mut frame = vec![0; length];
                        client.read_exact(&mut frame).await?;
                        let envelope = decode_wire_envelope(&frame)?;
                        match envelope.message_type() {
                            MessageType::LivenessProbe => {
                                probes += 1;
                                let id = oteryn_protocol_oteryn::decode_liveness_probe(
                                    envelope.payload(),
                                )?;
                                client
                                    .write_all(&framed(&ack(ADMITTED_GENERATION, id)))
                                    .await?;
                                if probes == 2 {
                                    authority.0.notify_one();
                                }
                            }
                            MessageType::SnapshotBegin => assert!(probes >= 2),
                            MessageType::SnapshotCommit => break,
                            MessageType::SnapshotChunk => {}
                            kind => return Err(format!("unexpected repair frame: {kind:?}").into()),
                        }
                    }
                    // An ACK already in flight when repair completes remains valid after setup.
                    client
                        .write_all(&framed(&ack(ADMITTED_GENERATION, 2)))
                        .await?;
                    client.shutdown().await?;
                    Ok::<(), Box<dyn Error>>(())
                };
                let (end, read) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    tokio::join!(serving, reading)
                })
                .await
                .map_err(|_| "pending spell repair did not complete its connection")?;
                read?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(session)
            if session.first_entry == FirstEntryOutcome::Reconciled)
                );
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "spell repair connection thread panicked")?
        .map_err(Into::into)
}

#[test]
fn refused_entry_participants_never_invoke_spell_repair() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                struct RepairAuthority(Cell<usize>);
                impl FreshAdmissionAuthority for RepairAuthority {
                    async fn admit(
                        &self,
                        _: FreshAdmissionAttempt<'_>,
                    ) -> Result<AdmittedSession, AdmissionRefusal> {
                        Err(AdmissionRefusal::Rejected)
                    }
                    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
                        Some(at(0))
                    }
                    async fn repair_pending_spells(&self, _: AdmittedSession) -> bool {
                        self.0.set(self.0.get() + 1);
                        true
                    }
                }
                let authority = RepairAuthority(Cell::new(0));
                for outcome in [
                    FirstEntryOutcome::NotApplicable,
                    FirstEntryOutcome::RefusedByChannel,
                    FirstEntryOutcome::RefusedStaleAuthority,
                    FirstEntryOutcome::RefusedUnavailable,
                ] {
                    let mut admitted = positioned()?;
                    admitted.first_entry = outcome;
                    let (_, frames) = drive_session(&authority, admitted, &[]).await?;
                    if outcome == FirstEntryOutcome::RefusedUnavailable {
                        assert_eq!(frames, [error_frame(FoundationProtocolError::SessionJoinUnavailable, 1)]);
                    } else {
                        assert!(frames.is_empty());
                    }
                }
                assert_eq!(authority.0.get(), 0);
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "spell repair connection thread panicked")?
        .map_err(Into::into)
}

#[test]
fn admitted_session_closes_on_gap_foreign_message_and_stale_generation()
-> Result<(), Box<dyn Error>> {
    run(async {
        let step = u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
        for (frame, error, expected) in [
            (
                command(1, 3, step, StepDirection::East),
                FoundationProtocolError::CommandSequenceGap,
                encode_command_protocol_error(
                    FoundationProtocolError::CommandSequenceGap,
                    1,
                    3,
                    1,
                )?,
            ),
            (
                envelope(99, 1, &[]),
                FoundationProtocolError::UnknownMessageType,
                error_frame(FoundationProtocolError::UnknownMessageType, 1),
            ),
            (
                command(2, 1, step, StepDirection::East),
                FoundationProtocolError::StaleConnectionGeneration,
                error_frame(FoundationProtocolError::StaleConnectionGeneration, 1),
            ),
        ] {
            let authority = StepAuthority {
                steps: RefCell::new(Vec::new()),
                tutorial_notices: Default::default(),
            };
            let (end, frames) = drive_admitted(&authority, &[frame]).await?;
            let mut all = baseline();
            all.push(expected);
            assert_eq!(frames, all);
            assert!(matches!(end, ConnectionEnd::AdmittedThenClosed(_, e) if e == error));
            assert!(authority.steps.borrow().is_empty());
        }
        Ok(())
    })
}

#[test]
fn admission_accepts_only_after_the_owning_authority_commits() -> Result<(), Box<dyn Error>> {
    run(async {
        let authority = Authority::new(Ok(()));
        let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
        let admitted = AdmittedSession {
            game_session_id: GameSessionId::decode(&SESSION)?,
            world_id: WorldId::decode(&WORLD)?,
            channel_id: ChannelId::decode(&CHANNEL)?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        assert_eq!(end, ConnectionEnd::AdmittedThenDisconnected(admitted));
        assert_eq!(authority.calls.get(), 1);
        assert_eq!(
            authority.seen.borrow().as_slice(),
            &[(CharacterId::decode(&CHARACTER)?, b"grant".to_vec())]
        );
        let accepted = decode_wire_envelope(&frames[0])?;
        assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
        assert_eq!(accepted.connection_generation(), 0);
        assert_eq!(frames.len(), 1);
        Ok(())
    })
}

#[test]
fn admission_refusal_writes_no_acceptance() -> Result<(), Box<dyn Error>> {
    run(async {
        for refusal in [
            AdmissionRefusal::Rejected,
            AdmissionRefusal::Unavailable,
            AdmissionRefusal::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel),
        ] {
            let authority = Authority::new(Err(refusal));
            let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
            assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
            assert_eq!(authority.calls.get(), 1);
            assert!(frames.is_empty());
        }
        Ok(())
    })
}

#[test]
fn join_progress_distinguishes_refused_baseline_and_flushed_snapshot()
-> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            struct JoinAuthority(bool);
            impl FreshAdmissionAuthority for JoinAuthority {
                async fn admit(
                    &self,
                    _: FreshAdmissionAttempt<'_>,
                ) -> Result<AdmittedSession, AdmissionRefusal> {
                    Err(AdmissionRefusal::Rejected)
                }

                async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
                    self.0.then(|| at(0))
                }
            }
            for (entry, observed, expected) in [
                (FirstEntryOutcome::AwaitingSpellRepair,true,"spell_repair_returned_false"),
                (
                    FirstEntryOutcome::RefusedUnavailable,
                    true,
                    "held_unplayable",
                ),
                (FirstEntryOutcome::RefusedByChannel, true, "held_unplayable"),
                (FirstEntryOutcome::Positioned, false, "held_no_baseline"),
                (FirstEntryOutcome::Positioned, true, "snapshot_flushed"),
            ] {
                let refused = matches!(
                    entry,
                    FirstEntryOutcome::RefusedUnavailable | FirstEntryOutcome::RefusedByChannel
                );
                let mut result = Ok(());
                let lines = oteryn_error_codes::capture(|| {
                    result = run(async {
                        let mut admitted = positioned()?;
                        admitted.first_entry = entry;
                        let (_, frames) = join_recovery::JOIN_RECOVERY
                            .scope(join_recovery::JoinRecovery::default(), async {
                                if refused {
                                    join_recovery::retain_entry_refusal(
                                        "resolve_session",
                                        format_args!(
                                            "{:?}",
                                            crate::durability::DurabilityError::RootNotReady
                                        ),
                                    );
                                }
                                drive_session(&JoinAuthority(observed), admitted, &[]).await
                            })
                            .await?;
                        if entry == FirstEntryOutcome::RefusedUnavailable {
                            assert_eq!(frames, [error_frame(FoundationProtocolError::SessionJoinUnavailable, 1)]);
                        } else if entry == FirstEntryOutcome::RefusedByChannel {
                            // A Channel refusal without a join deadline is held in silence.
                            assert!(frames.is_empty());
                        } else if entry==FirstEntryOutcome::AwaitingSpellRepair {
                            assert_eq!(frames,[error_frame(FoundationProtocolError::NotSupported,1)]);
                        } else {
                            assert_eq!(frames.is_empty(), expected != "snapshot_flushed");
                        }
                        if expected == "snapshot_flushed" {
                            assert_eq!(
                                decode_wire_envelope(frames.last().ok_or("snapshot commit")?)?
                                    .message_type(),
                                MessageType::SnapshotCommit,
                            );
                        }
                        Ok(())
                    })
                    .map_err(|error| error.to_string());
                });
                result?;
                assert!(
                    lines.iter().any(|line| {
                        line.contains("level=info module=gameplay_transport event=join_progress")
                            && line.contains(&format!("phase={expected}"))
                            && line.contains(&format!("first_entry={entry:?}"))
                            && (!refused
                                || (line.contains("entry_stage=resolve_session")
                                    && line.contains("cause=RootNotReady")))
                    }),
                    "missing {expected}: {lines:?}"
                );
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "join progress test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn idle_tls_drop_reports_frame_read_failure() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = run(async {
                    use crate::gameplay_transport::tcp_tls;
                    use rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
                    use std::sync::Arc;
                    use tokio_rustls::{TlsAcceptor, TlsConnector};

                    let material = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
                    let cert = material.cert.der().clone();
                    let key = PrivatePkcs8KeyDer::from(material.signing_key.serialize_der());
                    let accept = TlsAcceptor::from(tcp_tls::tls_config(vec![cert.clone()], key.into())?);
                    let mut roots = rustls::RootCertStore::empty();
                    roots.add(cert)?;
                    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
                        rustls::crypto::aws_lc_rs::default_provider(),
                    ))
                    .with_protocol_versions(&[&rustls::version::TLS13])?
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                    config.alpn_protocols = vec![crate::foundation::ALPN_OTERYN_GAME_V1.as_bytes().to_vec()];
                    let connect = TlsConnector::from(Arc::new(config));
                    let (server, client) = tokio::io::duplex(1 << 21);
                    let (server, client) = tokio::join!(
                        accept.accept(server),
                        connect.connect(ServerName::try_from("localhost")?, client),
                    );
                    let (mut server, mut client) = (server?, client?);
                    let authority = StepAuthority {
                        steps: RefCell::default(),
                        tutorial_notices: Default::default(),
                    };
                    tokio::time::pause();
                    let serving = serve_admitted(&mut server, positioned()?, &authority, IDLE_LIVENESS);
                    let disconnect = async move {
                        loop {
                            let frame = tcp_tls::read_frame(&mut client).await?;
                            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                                break;
                            }
                        }
                        // S15b recover_idle drops the client at a frame boundary.
                        drop(client);
                        Ok::<(), Box<dyn Error>>(())
                    };
                    let (end, client) = tokio::time::timeout(
                        std::time::Duration::from_secs(2),
                        async { tokio::join!(serving, disconnect) },
                    )
                    .await?;
                    client?;
                    assert!(!matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "{end:?}");
                    Ok(())
                })
                .map_err(|error| error.to_string());
            });
            result?;
            assert!(lines.iter().any(|line| {
                line.contains("event=serve_end reason=frame_read_failed phase=frame_error")
            }), "{lines:?}");
            assert!(lines.iter().any(|line| {
                line.contains("event=frame_error")
                    && line.contains("command_type=unavailable")
                    && line.contains("frame_length=unavailable")
                    && line.contains("decode_error=peer_closed_connection_without_sending_TLS_close_notify")
            }), "{lines:?}");
            Ok(())
        })?
        .join()
        .map_err(|_| "idle TLS drop test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn truncated_frame_returns_typed_close_with_frame_metadata() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let command_type = COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
            let body = command(ADMITTED_GENERATION, 1, u64::from(command_type), StepDirection::West);
            // The command envelope is readable, but the framed record is one byte short.
            let length = u32::try_from(body.len()).map_err(|error| error.to_string())? + 1;
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = run(async {
                    let authority = StepAuthority {
                        steps: RefCell::default(),
                        tutorial_notices: Default::default(),
                    };
                    let (mut server, mut client) = tokio::io::duplex(1 << 21);
                    client.write_u32(length).await?;
                    client.write_all(&body).await?;
                    client.shutdown().await?;
                    let end = serve_admitted(&mut server, positioned()?, &authority, IDLE_LIVENESS).await;
                    assert!(matches!(
                        end,
                        ConnectionEnd::AdmittedThenClosed(_, FoundationProtocolError::MalformedFrame)
                    ), "{end:?}");
                    assert!(authority.steps.borrow().is_empty());
                    Ok(())
                })
                .map_err(|error| error.to_string());
            });
            result?;
            assert!(lines.iter().any(|line| {
                line.contains("event=frame_error")
                    && line.contains(&format!("command_type={command_type}"))
                    && line.contains(&format!("frame_length={length}"))
                    && line.contains("decode_error=unexpected_end_of_file")
            }), "{lines:?}");
            Ok(())
        })?
        .join()
        .map_err(|_| "truncated frame test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn post_snapshot_wait_reports_phase_before_socket_polling()
-> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            struct SlowLiveSetup;
            impl FreshAdmissionAuthority for SlowLiveSetup {
                async fn admit(
                    &self,
                    _: FreshAdmissionAttempt<'_>,
                ) -> Result<AdmittedSession, AdmissionRefusal> {
                    Err(AdmissionRefusal::Rejected)
                }
                async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
                    Some(at(0))
                }
                async fn gameplay_idle_exemptions(
                    &self,
                    _: AdmittedSession,
                ) -> Option<(bool, bool)> {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    Some((false, false))
                }
            }
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = run(async {
                    tokio::time::pause();
                    let (end, frames) = drive_session(&SlowLiveSetup, positioned()?, &[]).await?;
                    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
                    assert_eq!(
                        decode_wire_envelope(frames.last().ok_or("snapshot commit")?)?
                            .message_type(),
                        MessageType::SnapshotCommit
                    );
                    Ok(())
                })
                .map_err(|error| error.to_string());
            });
            result?;
            let flushed = lines
                .iter()
                .position(|line| line.contains("phase=snapshot_flushed"))
                .ok_or("flushed")?;
            let waiting = lines
                .iter()
                .position(|line| {
                    line.contains("event=connection_phase_wait")
                        && line.contains("phase=idle_exemptions")
                        && line.contains("state=pending")
                })
                .ok_or("missing pending idle_exemptions diagnostic")?;
            let completed = lines
                .iter()
                .position(|line| {
                    line.contains("event=connection_phase_wait")
                        && line.contains("phase=idle_exemptions")
                        && line.contains("state=completed")
                })
                .ok_or("completed")?;
            let ready = lines
                .iter()
                .position(|line| line.contains("phase=live_ready"))
                .ok_or("live ready")?;
            assert!(flushed < waiting && waiting < completed && completed < ready);
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("event=connection_live_started")
                        && line.contains("phase=frame_error"))
            );
            Ok(())
        })?
        .join()
        .map_err(|_| "post snapshot diagnostic thread panicked")?
        .map_err(Into::into)
}

#[test]
fn premchan_served_channel_list_is_capability_gated_and_keeps_the_flag()
-> Result<(), Box<dyn Error>> {
    struct ChannelAuthority(bool);
    impl FreshAdmissionAuthority for ChannelAuthority {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(at(0))
        }
        fn channel_list(&self) -> Option<Vec<u8>> {
            Some(oteryn_protocol_oteryn::channel_list::encode_channel_list(
                &WORLD, &CHANNEL, self.0,
            ))
        }
    }
    run(async {
        for premium in [false, true] {
            for selected in [false, true] {
                let mut admitted = positioned()?;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    PRODUCTION_OFFERED_CAPABILITIES,
                    if selected { &[83] } else { &[] },
                )
                .ok_or("selection")?;
                let (end, frames) =
                    drive_session(&ChannelAuthority(premium), admitted, &[]).await?;
                assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
                let mut lists = Vec::new();
                for frame in frames {
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::SnapshotChunk {
                        for domain in
                            oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?.1
                        {
                            if domain.domain_id == 48 {
                                assert_eq!((domain.revision, domain.snapshot_type), (1, 1));
                                lists.push(domain.payload.to_vec());
                            }
                        }
                    }
                }
                if selected {
                    let mut expected = vec![0x0a, 38, 0x0a, 16];
                    expected.extend_from_slice(&WORLD);
                    expected.extend_from_slice(&[0x12, 16]);
                    expected.extend_from_slice(&CHANNEL);
                    expected.extend_from_slice(&[0x18, u8::from(premium)]);
                    assert_eq!(lists, vec![expected]);
                } else {
                    assert!(lists.is_empty());
                }
            }
        }
        Ok(())
    })
}

/// N8: a classified refusal writes exactly one `ProtocolError` (generation 0,
/// `TRANSPORT_FATAL`, the code, nothing else) and no acceptance.
#[test]
fn classified_admission_refusal_writes_one_protocol_error() -> Result<(), Box<dyn Error>> {
    run(async {
        use FoundationProtocolError as E;
        for error in [
            E::AdmissionGrantMalformed,
            E::AdmissionGrantAuthenticationFailed,
            E::AdmissionGrantBindingMismatch,
            E::AdmissionGrantNotYetValid,
            E::AdmissionGrantExpired,
            E::AdmissionGrantReplayed,
            E::AdmissionAttemptReconciliationRequired,
            E::AdmissionGrantSecurityStateRevoked,
            E::AdmissionCharacterNameLocked,
            E::AdmissionGrantSecurityEvidenceStale,
            E::AdmissionGrantRouteStale,
            E::AdmissionGrantRuntimeGenerationStale,
            E::AdmissionGrantWorldStale,
            E::AdmissionGrantRevisionUnsupported,
            E::AdmissionAccountCharacterConflict,
            E::AdmissionIncumbentProtected,
            E::AdmissionCapacityExceeded,
            E::AdmissionCapabilityRequired,
        ] {
            let code = error.code();
            let refusal = AdmissionRefusal::Classified(error);
            let authority = Authority::new(Err(refusal));
            let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
            assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
            assert_eq!(authority.calls.get(), 1);
            assert_eq!(frames, vec![error_frame(error, 0)]);
            let envelope = decode_wire_envelope(&frames[0])?;
            assert_eq!(envelope.message_type(), MessageType::ProtocolError);
            assert_eq!(envelope.connection_generation(), 0);
            let view = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())?;
            assert_eq!(view.error_code, code);
            assert_eq!(
                view.disposition,
                crate::foundation::ProtocolDisposition::TransportFatal
            );
            assert_eq!(
                (
                    view.related_command_id,
                    view.expected_command_id,
                    view.expected_server_sequence
                ),
                (0, 0, 0)
            );
        }
        Ok(())
    })
}

#[test]
fn admission_version_and_profile_rejected_before_authority() -> Result<(), Box<dyn Error>> {
    run(async {
        for (frame, error) in [
            (
                bootstrap(2, 1, b"grant"),
                FoundationProtocolError::ProtocolMajorMismatch,
            ),
            (
                bootstrap(1, 2, b"grant"),
                FoundationProtocolError::TransportProfileMismatch,
            ),
        ] {
            let authority = Authority::new(Ok(()));
            let (end, frames) = drive(&authority, &[frame]).await?;
            assert_eq!(end, ConnectionEnd::ProtocolViolation(error));
            assert_eq!(authority.calls.get(), 0);
            assert_eq!(frames, vec![error_frame(error, 0)]);
        }
        Ok(())
    })
}

#[test]
fn admission_phase_direction_and_malformed_input_rejected_before_authority()
-> Result<(), Box<dyn Error>> {
    run(async {
        let command = envelope(7, 0, &[]);
        let server_direction = envelope(2, 0, &[]);
        let unknown = envelope(99, 0, &[]);
        let generation = {
            let mut payload = Vec::new();
            scalar(&mut payload, 1, 1);
            scalar(&mut payload, 2, 1);
            scalar(&mut payload, 3, 1);
            bytes(&mut payload, 5, b"grant");
            bytes(&mut payload, 6, &CHARACTER);
            bytes(&mut payload, 7, b"seam-test");
            envelope(1, 3, &payload)
        };
        for frame in [command, server_direction, unknown, generation, vec![0xff]] {
            let authority = Authority::new(Ok(()));
            let (end, frames) = drive(&authority, &[frame]).await?;
            assert!(
                matches!(end, ConnectionEnd::ProtocolViolation(_)),
                "{end:?}"
            );
            assert_eq!(authority.calls.get(), 0);
            assert_eq!(frames.len(), 1);
            assert_eq!(
                decode_wire_envelope(&frames[0])?.message_type(),
                MessageType::ProtocolError
            );
        }
        Ok(())
    })
}

#[test]
fn admission_resume_is_not_served_and_admits_nothing() -> Result<(), Box<dyn Error>> {
    run(async {
        let authority = Authority::new(Ok(()));
        let (end, frames) = drive(&authority, &[resume()]).await?;
        assert_eq!(end, ConnectionEnd::ResumeUnavailable);
        assert_eq!(authority.calls.get(), 0);
        assert!(frames.is_empty());
        Ok(())
    })
}

#[test]
fn admission_post_admission_input_closes_without_gameplay() -> Result<(), Box<dyn Error>> {
    run(async {
        for (frame, error) in [
            (
                envelope(7, 1, &[]),
                FoundationProtocolError::UnknownMessageType,
            ),
            (
                envelope(7, 2, &[]),
                FoundationProtocolError::StaleConnectionGeneration,
            ),
        ] {
            let authority = Authority::new(Ok(()));
            let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant"), frame]).await?;
            let ConnectionEnd::AdmittedThenClosed(_, reported) = end else {
                return Err(format!("{end:?}").into());
            };
            assert_eq!(reported, error);
            assert_eq!(authority.calls.get(), 1);
            assert_eq!(frames.len(), 2);
            assert_eq!(frames[1], error_frame(error, ADMITTED_GENERATION));
        }
        Ok(())
    })
}

#[test]
fn authenticated_queue_refusal_crosses_the_real_connection_driver() -> Result<(), Box<dyn Error>> {
    run(async {
        use oteryn_protocol_oteryn::admission_queue::{AdmissionQueue, decode_queue, encode_queue_refusal};
        let queue = AdmissionQueue { position: 3, retry_after_ms: 2_000 };
        let refusal = AdmissionRefusal::Queued(queue);
        let authority = Authority::new(Err(refusal));
        let (end, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
        assert_eq!(end, ConnectionEnd::AdmissionRefused(refusal));
        assert_eq!(authority.calls.get(), 1);
        assert_eq!(frames, vec![encode_queue_refusal(queue)?]);
        let envelope = decode_wire_envelope(&frames[0])?;
        assert_eq!(decode_queue(envelope.payload())?, Some(queue));
        Ok(())
    })
}

#[test]
fn operator_publication_reloads_through_the_authenticated_connection_writer()
-> Result<(), Box<dyn Error>> {
    run(async {
        use crate::gameplay_transport::bulletin::BulletinSource;
        use crate::gameplay_transport::tests::BulletinFixture;
        struct Published {
            inner: Authority,
            source: std::sync::Arc<BulletinSource>,
            reads: Cell<u32>,
        }
        impl FreshAdmissionAuthority for Published {
            async fn admit(
                &self,
                attempt: FreshAdmissionAttempt<'_>,
            ) -> Result<AdmittedSession, AdmissionRefusal> {
                self.inner.admit(attempt).await
            }
            async fn client_bulletin(&self) -> Option<String> {
                self.reads.set(self.reads.get() + 1);
                self.source.load().await
            }
        }
        let fixture = BulletinFixture::new()?;
        let path = fixture.path().join("bulletin.json");
        let source = std::sync::Arc::new(
            BulletinSource::new(path.clone())
                .map_err(|error| std::io::Error::other(format!("{error:?}")))?,
        );
        let authority = Published {
            inner: Authority::new(Ok(())),
            source: source.clone(),
            reads: Cell::new(0),
        };
        for title in ["First publication", "Operator replacement"] {
            let document = format!(
                r#"{{"news":[{{"title":"{title}","body":"Live notice"}}],"events":[{{"year":2027,"month":1,"day":12,"title":"Gathering","body":"Town square"}}]}}"#
            );
            BulletinFixture::write(&path, &document)?;
            let (_, frames) = drive(&authority, &[bootstrap(1, 1, b"grant")]).await?;
            let envelope = decode_wire_envelope(frames.first().ok_or("missing acceptance")?)?;
            assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
            assert_eq!(
                oteryn_protocol_oteryn::bulletin::document_from_acceptance(envelope.payload())?,
                Some(document.as_str())
            );
        }
        assert_eq!(authority.reads.get(), 2);
        let refused = Published {
            inner: Authority::new(Err(AdmissionRefusal::Rejected)),
            source,
            reads: Cell::new(0),
        };
        let (_, frames) = drive(&refused, &[bootstrap(1, 1, b"invalid")]).await?;
        assert!(frames.is_empty());
        assert_eq!(refused.reads.get(), 0);
        Ok(())
    })
}

#[derive(Default)]
struct JoinRetryAuthority {
    inventory_reads: Cell<usize>,
    trade_opens: Cell<usize>,
}

impl FreshAdmissionAuthority for JoinRetryAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        let reads = self.inventory_reads.replace(self.inventory_reads.get() + 1);
        (reads > 0).then(InventoryItems::default)
    }

    async fn player_trade_open(&self, _: AdmittedSession) -> Option<()> {
        let opens = self.trade_opens.replace(self.trade_opens.get() + 1);
        (opens > 0).then_some(())
    }

    async fn player_trade_observation(
        &self,
        _: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
        Some((1, Default::default(), false))
    }
}

#[test]
fn join_prepare_retries_transient_holder() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                tokio::time::pause();
                let authority = JoinRetryAuthority::default();
                let mut admitted = positioned()?;
                use crate::gameplay_transport::capabilities::OfferedCapability;
                use oteryn_protocol_oteryn::{
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1, player_trade::CAPABILITY_PLAYER_TRADE_V1,
                };
                let wanted = [CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_PLAYER_TRADE_V1];
                let offers = wanted.map(|id| OfferedCapability { id, requires: &[] });
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offers, &wanted).ok_or("item and trade capabilities")?;
                let (end, frames) = drive_session(&authority, admitted, &[]).await?;
                let kinds = frames
                    .iter()
                    .map(|frame| decode_wire_envelope(frame).map(|env| env.message_type()))
                    .collect::<Result<Vec<_>, _>>()?;
                assert!(kinds.contains(&MessageType::SnapshotCommit), "{end:?}, frames={kinds:?}");
                assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
                assert_eq!(authority.inventory_reads.get(), 2);
                assert_eq!(authority.trade_opens.get(), 2);
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "join retry connection thread panicked")?
        .map_err(Into::into)
}

#[test]
fn fast_reconnect_refuses_after_listener_caps_prepare_deadline() -> Result<(), Box<dyn Error>> {
    run_capped_fast_reconnect(Some(false), 1120)
}

#[test]
fn fast_reconnect_reports_unresolved_commit_at_listener_deadline() -> Result<(), Box<dyn Error>> {
    run_capped_fast_reconnect(Some(true), 1124)
}

#[test]
fn fast_reconnect_reports_lookup_timeout_at_listener_deadline() -> Result<(), Box<dyn Error>> {
    run_capped_fast_reconnect(None, 1124)
}

fn run_capped_fast_reconnect(confirm: Option<bool>, expected: u32) -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::recovery::{
        ClientResumeValue, decode_resume_prepared, encode_client_resume,
    };

    struct CappedResume {
        deadline: tokio::time::Instant,
        prepare: bool,
    }
    impl FreshAdmissionAuthority for CappedResume {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn resume(&self, _: ResumeAttempt<'_>) -> Result<AdmittedSession, AdmissionRefusal> {
            if self.prepare {
                let _ = fast_reconnect_exchange::prepare(
                    1,
                    2,
                    b"test successor".to_vec(),
                    self.deadline,
                )
                .await;
            }
            // The authority is still waiting on durability when the listener's deadline expires;
            // like the real owner, its leaf wait ends at the pass floor as `Unavailable`.
            let _ = crate::gameplay_transport::connection::join_leaf_wait(
                crate::durability::DB_PASS_DEADLINE,
                std::future::pending::<()>(),
            )
            .await;
            Err(AdmissionRefusal::Unavailable)
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move {
                tokio::time::pause();
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(50);
                let authority = CappedResume {
                    deadline,
                    prepare: confirm.is_some(),
                };
                let request = ClientResumeValue {
                    game_session_id: Identifiers.game_session_id().ok_or("fixture session")?,
                    reconnect_material: b"eyJ0eXAiOiJvdGVyeW4tZ2FtZS1yZWNvbm5lY3Qrand0In0.e30.AA",
                    last_applied_server_sequence: 0,
                    schema_revision: 1,
                    client_build_id: "deadline-fixture",
                    supported_capabilities: &[],
                };
                let frame = encode_client_resume(&request)?;
                let (mut server, mut client) = tokio::io::duplex(4096);
                let serve = async move {
                    admit_frame_by(&mut server, &frame, &authority, &Identifiers, deadline).await
                };
                let peer = async {
                    if let Some(confirm) = confirm {
                        let candidate = read_frame(&mut client).await?;
                        let candidate = decode_wire_envelope(&candidate)?;
                        assert_eq!(candidate.message_type(), MessageType::ServerResumePrepared);
                        if confirm {
                            let prepared = decode_resume_prepared(candidate.payload())?;
                            let echo = encode_client_resume(&ClientResumeValue {
                                reconnect_material: prepared.reconnect_material,
                                ..request
                            })?;
                            write_frame(&mut client, &echo).await?;
                        }
                    }
                    let refusal = read_frame(&mut client).await?;
                    let message = decode_wire_envelope(&refusal)?;
                    assert_eq!(message.message_type(), MessageType::ProtocolError);
                    let refusal = oteryn_protocol_oteryn::decode_protocol_error(message.payload())?;
                    assert_eq!(refusal.error_code, expected);
                    Ok::<_, Box<dyn Error>>(())
                };
                let (result, peer) = tokio::join!(serve, peer);
                peer?;
                assert!(matches!(result, Err(ConnectionEnd::AdmissionRefused(
                AdmissionRefusal::Classified(code)
            )) if code.code() == expected));
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "capped PREPARE test thread panicked")?
        .map_err(Into::into)
}

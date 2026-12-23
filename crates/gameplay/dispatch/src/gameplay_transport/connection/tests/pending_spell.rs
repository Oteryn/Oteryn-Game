#[test]
fn vitals_publication_coalesces_real_changes_from_last_transmitted_revision()
-> Result<(), Box<dyn Error>> {
    let (sequence, wire) = vitals_delta(2, 11, 40, 43, &SERENE_VITALS, false).ok_or("delta")?;
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&wire)?;
    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
    assert_eq!(
        (sequence, delta.base_revision, delta.new_revision),
        (12, 40, 43)
    );
    assert_eq!(
        delta.payload,
        encode_actor_vitals(&SERENE_VITALS).map_err(|_| "vitals")?
    );
    assert!(vitals_delta(2, 11, 0, 43, &SERENE_VITALS, false).is_none());
    assert!(vitals_delta(2, 11, 43, 43, &SERENE_VITALS, false).is_none());
    assert!(vitals_delta(2, 11, 44, 43, &SERENE_VITALS, false).is_none());
    Ok(())
}

struct PendingSpellAuthority;
impl FreshAdmissionAuthority for PendingSpellAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }
    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }
    async fn observe_vitals(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        Some((1, SERENE_VITALS))
    }
    async fn cast_spell_completion(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        None
    }

    async fn chat_intent_completion(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: oteryn_protocol_oteryn::chat::ChatIntent,
    ) -> Option<(ChatIntentResult, Option<SpellCastOutcome>)> {
        None
    }
}

#[test]
fn unknown_spoken_spell_commit_keeps_command_and_requires_chat_capability()
-> Result<(), Box<dyn Error>> {
    run(async {
        for selected in [false, true] {
            let (_, actor, session) = super::super::actor_spell::tests::runtime_with_player(0x74);
            let mut continuity = SessionContinuity::FRESH;
            if selected {
                continuity.selected_capabilities = SelectedCapabilities::select(
                    super::super::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
                    &[7],
                )
                .ok_or("chat selection")?;
            }
            let admitted = AdmittedSession {
                game_session_id: session,
                world_id: WorldId::decode(&uuid_v7(0x60))?,
                channel_id: ChannelId::decode(&uuid_v7(0x61))?,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: None,
                continuity,
                item_fence: None,
            };
            let payload = oteryn_protocol_oteryn::chat::encode_chat_intent(
                &oteryn_protocol_oteryn::chat::ChatIntent::Say {
                    mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                    text: "exiva Bob".into(),
                },
            )
            .map_err(|error| format!("{error:?}"))?;
            let command = oteryn_protocol_oteryn::encode_client_command(
                1,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: 1,
                    command_type: 13,
                    payload: &payload,
                },
            )?;
            let (mut server, mut client) = tokio::io::duplex(1 << 16);
            write_frame(&mut client, &command).await?;
            client.shutdown().await?;
            let end =
                serve_admitted(&mut server, admitted, &PendingSpellAuthority, IDLE_LIVENESS).await;
            let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
                return Err("unexpected end".into());
            };
            assert_eq!(
                retained.continuity.next_command_id,
                if selected { 1 } else { 2 }
            );
            drop(server);
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).await?;
            let mut remaining = bytes.as_slice();
            let mut results = 0;
            while !remaining.is_empty() {
                let prefix: [u8; 4] = remaining.get(..4).ok_or("prefix")?.try_into()?;
                let length = usize::try_from(u32::from_be_bytes(prefix))?;
                let wire = remaining.get(4..4 + length).ok_or("frame")?;
                let envelope = oteryn_protocol_oteryn::decode_wire_envelope(wire)?;
                if envelope.message_type() == MessageType::CommandResult {
                    results += 1;
                }
                remaining = remaining.get(4 + length..).ok_or("tail")?;
            }
            assert_eq!(results, usize::from(!selected));
        }
        Ok(())
    })
}

#[test]
fn unknown_spell_commit_preserves_original_command_and_emits_no_terminal_result()
-> Result<(), Box<dyn Error>> {
    use super::super::actor_spell::tests as spell;
    run(async {
        let (_, actor, session) = spell::runtime_with_player(0x73);
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: WorldId::decode(&uuid_v7(0x60))?,
            channel_id: ChannelId::decode(&uuid_v7(0x61))?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let intent = SpellCastIntent {
            spell: std::num::NonZeroU32::new(1).ok_or("index")?,
            target: oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
            aim_at_target: false,
        };
        let payload = super::super::actor_spell::encode_spell_cast_intent(&intent);
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        write_frame(&mut client, &cast_command(1, &payload)).await?;
        let end =
            serve_admitted(&mut server, admitted, &PendingSpellAuthority, IDLE_LIVENESS).await;
        let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
            return Err("unexpected end".into());
        };
        assert_eq!(retained.continuity.next_command_id, 1);
        assert_eq!(retained.continuity.server_sequence, 0);
        assert_eq!(retained.continuity.vitals_revision, 1);
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
            let prefix: [u8; 4] = remaining.get(..4).ok_or("prefix")?.try_into()?;
            let length = usize::try_from(u32::from_be_bytes(prefix))?;
            let wire = remaining.get(4..4 + length).ok_or("frame")?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(wire)?;
            assert_ne!(
                envelope.message_type(),
                oteryn_protocol_oteryn::MessageType::CommandResult
            );
            remaining = remaining.get(4 + length..).ok_or("tail")?;
        }
        Ok(())
    })
}

struct RescuedCastAuthority {
    receipt: crate::gameplay_transport::spell_cooldowns::TestReceipt,
}

impl FreshAdmissionAuthority for RescuedCastAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn observe_join_vitals(
        &self,
        _: ExactActorRef,
        admitted: AdmittedSession,
        _: bool,
    ) -> crate::gameplay_transport::spell_cooldowns::JoinVitals {
        (Some((1, SERENE_VITALS)), Some(self.receipt.feed(admitted)))
    }

    fn cooldown_clock_us(&self) -> u64 {
        7_000_000
    }

    async fn observe_vitals(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        self.receipt.rescued()
    }

    async fn cast_spell_completion(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        let vitals = ActorVitals {
            health: 30,
            mana: 1,
            ..SERENE_VITALS
        };
        self.receipt.rescue((3, vitals))?;
        Some(SpellCastOutcome {
            refusal_detail: None,
            disposition: oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Cast,
            vitals: Some((2, SERENE_VITALS)),
        })
    }
}

#[test]
fn accepted_cast_result_precedes_the_rescue_pair() -> Result<(), Box<dyn Error>> {
    assert_rescue_cast_frames(true)
}

#[test]
fn accepted_cast_result_precedes_legacy_cooldowns_and_rescued_vitals() -> Result<(), Box<dyn Error>>
{
    assert_rescue_cast_frames(false)
}

fn assert_rescue_cast_frames(sparse: bool) -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{
        MessageType, decode_state_delta, decode_wire_envelope, presentation,
    };
    run(async move {
        let (_, actor, game_session_id) =
            super::super::actor_spell::tests::runtime_with_player(0x73);
        let mut continuity = SessionContinuity::FRESH;
        let offered = super::super::native_cue_offer::offered(
            super::super::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        let mut supported = vec![6, presentation::CAPABILITY_PRESENTATION_V1];
        if sparse {
            supported.push(presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1);
        }
        continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &supported).ok_or("presentation selection")?;
        let admitted = AdmittedSession {
            game_session_id,
            world_id: WorldId::decode(&uuid_v7(0x60))?,
            channel_id: ChannelId::decode(&uuid_v7(0x61))?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity,
            item_fence: None,
        };
        let authority = RescuedCastAuthority {
            receipt: Default::default(),
        };
        let payload = super::super::actor_spell::encode_spell_cast_intent(&SpellCastIntent {
            spell: std::num::NonZeroU32::MIN,
            target: oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
            aim_at_target: false,
        });
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        write_frame(&mut client, &cast_command(1, &payload)).await?;
        client.shutdown().await?;
        serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await;
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let mut frames = Vec::new();
        let mut bytes = bytes.as_slice();
        while !bytes.is_empty() {
            let prefix: [u8; 4] = bytes.get(..4).ok_or("prefix")?.try_into()?;
            let length = usize::try_from(u32::from_be_bytes(prefix))?;
            let envelope = decode_wire_envelope(bytes.get(4..4 + length).ok_or("frame")?)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                    assert_eq!(
                        result.status,
                        oteryn_protocol_oteryn::CommandStatus::Accepted
                    );
                    frames.push((0, 0));
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                        assert_eq!(
                            delta.delta_type,
                            if sparse {
                                presentation::DELTA_TYPE_ACTOR_COOLDOWNS_WITH_VITALS_V1
                            } else {
                                presentation::DELTA_TYPE_ACTOR_COOLDOWNS_V1
                            },
                        );
                        let update = presentation::decode_actor_cooldowns(delta.payload)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!(update.server_now_ms, if sparse { 0 } else { 7_000 });
                        assert_eq!(
                            update.entries,
                            [presentation::ActorCooldown {
                                kind: presentation::ActorCooldownKind::Spell,
                                id: 1,
                                expires_at_ms: if sparse { 23_000 } else { 30_000 },
                            }],
                        );
                    }
                    frames.push((delta.domain_id, delta.new_revision));
                }
                _ => {}
            }
            bytes = bytes.get(4 + length..).ok_or("tail")?;
        }
        assert_eq!(
            frames,
            [
                (0, 0),
                (presentation::STATE_DOMAIN_ACTOR_COOLDOWNS, 1),
                (
                    oteryn_protocol_oteryn::actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    3
                ),
            ]
        );
        Ok(())
    })
}

#[test]
fn channel_bootstrap_waits_for_refused_house_recovery() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope, presentation};
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
        let (_, actor, game_session_id) =
            super::super::actor_spell::tests::runtime_with_player(0x73);
        let mut continuity = SessionContinuity::FRESH;
        let offered = super::super::native_cue_offer::offered(
            super::super::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        let supported = vec![6, presentation::CAPABILITY_PRESENTATION_V1];
        continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &supported).ok_or("presentation selection")?;
        let admitted = AdmittedSession {
            game_session_id,
            world_id: WorldId::decode(&uuid_v7(0x60))?,
            channel_id: ChannelId::decode(&uuid_v7(0x61))?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity,
            item_fence: None,
        };
        let authority = RescuedCastAuthority {
            receipt: Default::default(),
        };
        let generation = admitted.continuity.connection_generation;
        authority.receipt.set_paused(generation, true);
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let mut serving = std::pin::pin!(serve_admitted(
            &mut server, admitted, &authority, IDLE_LIVENESS,
        ));
        assert!(std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(serving.as_mut(), cx).is_pending())
        }).await, "a temporary recovery pause disconnected the destination");
        assert!(
            tokio::time::timeout(std::time::Duration::ZERO, client.read(&mut [0])).await.is_err(),
            "the paused transport must not write any snapshot bytes",
        );
        authority.receipt.set_paused(generation, false);
        let client = async {
            let mut snapshot = false;
            while !snapshot {
                let frame = super::super::tcp_tls::read_frame(&mut client).await?;
                snapshot = decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit;
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn Error>>(())
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::select! {
                biased;
                result = client => result,
                end = serving => Err(format!("bootstrap ended before its snapshot: {end:?}").into()),
            }
        })
        .await?
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "channel bootstrap test thread failed")??;
    Ok(())
}

/// Commits every cast and keeps its kill settlement open until `release`.
struct SettlingCastAuthority {
    settlements: Cell<usize>,
    release: tokio::sync::Notify,
    /// Dropped by the cast, so the write of its result fails.
    client: RefCell<Option<tokio::io::DuplexStream>>,
}

impl FreshAdmissionAuthority for SettlingCastAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn observe_vitals(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        Some((1, SERENE_VITALS))
    }

    async fn cast_spell_completion(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: SpellCastIntent,
    ) -> Option<SpellCastOutcome> {
        drop(self.client.take());
        Some(SpellCastOutcome {
            refusal_detail: None,
            disposition: oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Cast,
            vitals: Some((1, SERENE_VITALS)),
        })
    }

    async fn settle_cast_rewards(&self, _: GameSessionId) {
        self.settlements.set(self.settlements.get() + 1);
        self.release.notified().await;
    }
}

#[test]
fn cast_result_leaves_before_its_kill_settlement() -> Result<(), Box<dyn Error>> {
    assert_cast_settlement(false)
}

#[test]
fn cast_kills_settle_when_the_result_cannot_be_written() -> Result<(), Box<dyn Error>> {
    assert_cast_settlement(true)
}

fn assert_cast_settlement(hang_up: bool) -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    run(async move {
        let (_, actor, game_session_id) =
            super::super::actor_spell::tests::runtime_with_player(0x73);
        let admitted = AdmittedSession {
            game_session_id,
            world_id: WorldId::decode(&uuid_v7(0x60))?,
            channel_id: ChannelId::decode(&uuid_v7(0x61))?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let payload = super::super::actor_spell::encode_spell_cast_intent(&SpellCastIntent {
            spell: std::num::NonZeroU32::MIN,
            target: oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
            aim_at_target: false,
        });
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        write_frame(&mut client, &cast_command(1, &payload)).await?;
        let authority = SettlingCastAuthority {
            settlements: Cell::new(0),
            release: tokio::sync::Notify::new(),
            client: RefCell::new(None),
        };
        let mut client = Some(client);
        if hang_up {
            *authority.client.borrow_mut() = client.take();
        }
        let serving = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS);
        let driving = async {
            if let Some(client) = client.as_mut() {
                // The settlement is still open, so a result behind it never arrives.
                loop {
                    let frame = super::super::tcp_tls::read_frame(client).await?;
                    if decode_wire_envelope(&frame)?.message_type() == MessageType::CommandResult {
                        break;
                    }
                }
            }
            while authority.settlements.get() == 0 {
                tokio::task::yield_now().await;
            }
            authority.release.notify_one();
            if let Some(client) = client.as_mut() {
                client.shutdown().await?;
            }
            Ok::<_, Box<dyn Error>>(())
        };
        let (end, driven) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|_| "the cast result waited for its kill settlement")?;
        driven?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "unexpected end: {end:?}"
        );
        assert_eq!(authority.settlements.get(), 1);
        Ok(())
    })
}

struct HandoffBootstrap {
    destination: AdmittedSession,
    reached: tokio::sync::Notify,
    spells: tokio::sync::Mutex<super::super::actor_spell::ChannelSpellStates>,
}

impl FreshAdmissionAuthority for HandoffBootstrap {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn house_transfer(
        &self,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
    ) -> crate::gameplay_transport::house_transfer::TransferResult {
        crate::gameplay_transport::ReceiptOutcome::Committed((Some(self.destination), vec![1]))
    }

    async fn observe_join_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        _: bool,
    ) -> crate::gameplay_transport::spell_cooldowns::JoinVitals {
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        let decision = self
            .spells
            .lock()
            .await
            .transport_view_pause(actor, session, generation);
        if let Some(decision) = decision {
            self.reached.notify_one();
            if join_leaf_wait(crate::durability::ROOT_RECOVERY_WINDOW, decision)
                .await
                .is_none()
            {
                return (None, None);
            }
        }
        let current = self
            .spells
            .lock()
            .await
            .current_cooldown_transport(actor, session, generation);
        (current.then_some((1, SERENE_VITALS)), None)
    }

    async fn join_snapshot_fence(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence> {
        let mut states = self.spells.lock().await;
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        states
            .current_cooldown_transport(actor, session, generation)
            .then(|| states.join_snapshot_fence(actor, session, generation))
    }
}

#[test]
fn in_band_house_handoff_bootstrap_times_out_in_both_directions() -> Result<(), String> {
    check_handoff_bootstrap(HandoffBootstrapCase::Timeout)
}

#[test]
fn replaced_house_handoff_cannot_publish_without_presentation() -> Result<(), String> {
    check_handoff_bootstrap(HandoffBootstrapCase::ReplaceBeforeWrite)
}

#[test]
fn replaced_house_handoff_cannot_finish_writing_snapshot_commit() -> Result<(), String> {
    check_handoff_bootstrap(HandoffBootstrapCase::ReplaceDuringWrite)
}

#[derive(Clone, Copy)]
enum HandoffBootstrapCase {
    Timeout,
    ReplaceBeforeWrite,
    ReplaceDuringWrite,
}

fn check_handoff_bootstrap(case: HandoffBootstrapCase) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move {
                use crate::durability::{
                    ROOT_RECOVERY_WINDOW, item_transfer::CurrentCharacterItemFence,
                };
                use crate::foundation::{
                    ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
                };
                use oteryn_protocol_oteryn::hireling::CAPABILITY_HIRELING_V1;
                use oteryn_protocol_oteryn::house_transfer::{
                    CAPABILITY_HOUSE_TRANSFER_V1, COMMAND_TYPE_HOUSE_TRANSFER,
                };

                tokio::time::pause();
                let selection = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[3, 51, CAPABILITY_HOUSE_TRANSFER_V1, CAPABILITY_HIRELING_V1],
                )
                .ok_or("House hireling selection")?;
                assert!(selection.contains(CAPABILITY_HIRELING_V1));
                for exit in [false, true] {
                    let mut source = positioned()?;
                    let actor = source.runtime_actor.ok_or("source actor")?;
                    source.continuity.selected_capabilities = selection;
                    let house_scope = RuntimeScopeRefV1::instance(source.world_id, uuid_v7(0x64))
                        .map_err(|err| format!("{err:?}"))?;
                    let fence = |session, generation, runtime_scope| -> Result<_, Box<dyn Error>> {
                        Ok(CurrentCharacterItemFence {
                            character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x65))?,
                            game_session_id: session,
                            connection_generation: ConnectionGeneration::new(generation)
                                .map_err(|err| format!("{err:?}"))?,
                            character_lease_generation: generation,
                            runtime_scope,
                            scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                                .map_err(|err| format!("{err:?}"))?,
                        })
                    };
                    let mut destination = source;
                    destination.game_session_id = GameSessionId::decode(&uuid_v7(0x63))?;
                    destination.continuity.connection_generation = 2;
                    if exit {
                        source.item_fence = Some(fence(source.game_session_id, 1, house_scope)?);
                    } else {
                        destination.item_fence =
                            Some(fence(destination.game_session_id, 2, house_scope)?);
                    }
                    let authority = HandoffBootstrap {
                        destination,
                        reached: Default::default(),
                        spells: Default::default(),
                    };
                    let destination = authority.destination.game_session_id;
                    let bootstrap_started = tokio::time::Instant::now();
                    let during_write = matches!(case, HandoffBootstrapCase::ReplaceDuringWrite);
                    let pause = {
                        let mut states = authority.spells.lock().await;
                        states.replace_cooldown_transport(actor, destination, 2);
                        (!during_write).then(|| states.pause_transport_views(actor, destination))
                    };
                    let (mut server, mut client) =
                        tokio::io::duplex(if during_write { 1 } else { 1 << 16 });
                    let serving = async {
                        let deadline =
                            tokio::time::Instant::now() + std::time::Duration::from_millis(1);
                        let end = join_recovery::JOIN_RECOVERY
                            .scope(
                                join_recovery::JoinRecovery::by(deadline),
                                serve_admitted_by(
                                    &mut server,
                                    source,
                                    &authority,
                                    IDLE_LIVENESS,
                                    Some(deadline),
                                ),
                            )
                            .await;
                        drop(server);
                        end
                    };
                    let drive = async {
                        loop {
                            let frame = super::super::tcp_tls::read_frame(&mut client).await?;
                            if decode_wire_envelope(&frame)?.message_type()
                                == MessageType::SnapshotCommit
                            {
                                break;
                            }
                        }
                        tokio::time::advance(std::time::Duration::from_millis(2)).await;
                        let command = oteryn_protocol_oteryn::encode_client_command(
                            1,
                            &oteryn_protocol_oteryn::ClientCommandValue {
                                command_id: 1,
                                command_type: COMMAND_TYPE_HOUSE_TRANSFER,
                                payload: &[8, if exit { 2 } else { 1 }, 18, 1, b'h'],
                            },
                        )?;
                        write_frame(&mut client, &command).await?;
                        let frame = super::super::tcp_tls::read_frame(&mut client).await?;
                        let result = decode_wire_envelope(&frame)?;
                        assert_eq!(result.message_type(), MessageType::CommandResult);
                        assert_eq!(
                            oteryn_protocol_oteryn::decode_command_result(result.payload())?.status,
                            CommandStatus::Accepted
                        );
                        if during_write {
                            let frame = super::super::tcp_tls::read_frame(&mut client).await?;
                            let begin = decode_wire_envelope(&frame)?;
                            assert_eq!(begin.connection_generation(), 2);
                            assert_eq!(begin.message_type(), MessageType::SnapshotBegin);
                            let begin =
                                oteryn_protocol_oteryn::decode_snapshot_begin(begin.payload())?;
                            for _ in 0..begin.chunk_count {
                                let frame = super::super::tcp_tls::read_frame(&mut client).await?;
                                let chunk = decode_wire_envelope(&frame)?;
                                assert_eq!(chunk.connection_generation(), 2);
                                assert_eq!(chunk.message_type(), MessageType::SnapshotChunk);
                            }
                            // Only one byte fits in the socket. The writer has passed its
                            // generation check and started SnapshotCommit, but it cannot finish.
                            let mut first_byte = [0];
                            client.read_exact(&mut first_byte).await?;
                            let replaced_at = tokio::time::Instant::now();
                            {
                                let mut states = authority.spells.lock().await;
                                let pause = states.pause_transport_views(actor, destination);
                                states.resolve_transport_views(actor, destination, &pause, Some(3));
                            }
                            let mut commit = first_byte.as_slice().chain(&mut client);
                            let frame = super::super::tcp_tls::read_frame(&mut commit).await;
                            assert_eq!(
                                frame.err().map(|error| error.kind()),
                                Some(std::io::ErrorKind::UnexpectedEof),
                                "superseded destination finished SnapshotCommit: exit={exit}",
                            );
                            assert_eq!(tokio::time::Instant::now(), replaced_at);
                            return Ok(());
                        }
                        authority.reached.notified().await;

                        if matches!(case, HandoffBootstrapCase::ReplaceBeforeWrite) {
                            let pause = pause.as_ref().ok_or("missing recovery pause")?;
                            authority.spells.lock().await.resolve_transport_views(
                                actor,
                                destination,
                                pause,
                                Some(3),
                            );
                        }
                        let refusal = super::super::tcp_tls::read_frame(&mut client).await?;
                        let refusal = decode_wire_envelope(&refusal)?;
                        assert_eq!(refusal.connection_generation(), 2);
                        assert_eq!(refusal.message_type(), MessageType::ProtocolError);
                        assert_eq!(
                            oteryn_protocol_oteryn::decode_protocol_error(refusal.payload())?
                                .error_code,
                            FoundationProtocolError::SessionJoinUnavailable.code(),
                        );
                        assert_eq!(
                            client.read(&mut [0]).await?,
                            0,
                            "destination wrote a snapshot"
                        );
                        Ok::<_, Box<dyn Error>>(())
                    };
                    let (end, ()) = tokio::time::timeout(ROOT_RECOVERY_WINDOW * 2, async {
                        tokio::try_join!(async { Ok(serving.await) }, drive)
                    })
                    .await
                    .map_err(|_| format!("destination bootstrap stayed paused: exit={exit}"))??;
                    assert!(matches!(
                        end,
                        ConnectionEnd::AdmittedThenDisconnected(retained)
                            if retained.game_session_id == authority.destination.game_session_id
                    ));
                    if matches!(case, HandoffBootstrapCase::Timeout) {
                        // The bound starts after the explicit 2 ms advance; paused timers
                        // also round up to the next millisecond.
                        let elapsed = bootstrap_started.elapsed();
                        assert!(
                            elapsed >= ROOT_RECOVERY_WINDOW
                                && elapsed <= ROOT_RECOVERY_WINDOW + std::time::Duration::from_millis(3),
                            "stalled bootstrap ended at {elapsed:?}"
                        );
                    }
                }
                Ok(())
            })
            .map_err(|err| err.to_string())
        })
        .map_err(|err| err.to_string())?
        .join()
        .map_err(|_| "House handoff test panicked".to_owned())?
}

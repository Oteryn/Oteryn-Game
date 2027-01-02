//! Adopt only a server-committed HOUSE-TRANSFER-1 destination and its first snapshot.
use super::house_transfer as wire;
use crate::*;
use oteryn_protocol_oteryn::presentation::STATE_DOMAIN_AMBIENT_SOUND;

impl<S: SessionStream> Session<S> {
    pub(crate) async fn house_handoff(
        &mut self,
        request: &[u8],
        result: &GatedCommandResult,
        progress: Option<&ExchangeProgress>,
    ) -> Result<(), SessionError> {
        if !matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            return Ok(());
        }
        let request = wire::decode_house_transfer_intent(request)
            .map_err(|_| SessionError::SessionUnusable)?;
        let ack = wire::decode_house_transfer_ack(&result.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        if ack.selection != self.selected_capabilities
            || ack.house.as_deref()
                != if request.exit {
                    None
                } else {
                    Some(request.house.as_str())
                }
        {
            return Err(SessionError::SessionUnusable);
        }
        if let Some(progress) = progress {
            progress.record_house_ack(result);
        }
        match self.read_house_destination(&request, &ack).await {
            Err(error) if progress.is_some() => Err(SessionError::HouseDestination {
                acknowledgement: result.clone(),
                error: Box::new(error),
            }),
            outcome => outcome,
        }
    }

    async fn read_house_destination(
        &mut self,
        request: &wire::HouseTransferIntent,
        ack: &wire::HouseTransferAck,
    ) -> Result<(), SessionError> {
        let mut frame = self.read_house_handoff_frame().await?;
        let envelope = decode_wire_envelope(&frame)?;
        let mut snapshot_sequence = if request.exit { 0 } else { 1 };
        let mut ambient_stop = None;
        if !request.exit && envelope.message_type() == MessageType::StateDelta {
            // Channel serve sends the stop on the source generation and revision
            // after the result, then carries its sequence into the House bootstrap.
            envelope.validate(Direction::ServerToClient, true)?;
            self.check_generation(&envelope)?;
            let payload = envelope.payload();
            if decode_state_delta(payload)?.domain_id != STATE_DOMAIN_AMBIENT_SOUND {
                return Err(SessionError::UnexpectedMessage {
                    expected: MessageType::SnapshotBegin,
                    actual: MessageType::StateDelta,
                });
            }
            let sequence = self.next_sequence(&envelope)?;
            let event = self.apply_state_delta(sequence, payload)?;
            if !matches!(
                &event,
                SessionEvent::Presentation(delta)
                    if matches!(delta.value.as_slice(), [PresentationEvent {
                        kind: PresentationEventKind::AmbientSound { cue_id: 0 },
                        ..
                    }])
            ) {
                return Err(SessionError::SessionUnusable);
            }
            ambient_stop = Some(event);
            snapshot_sequence = sequence
                .checked_add(1)
                .ok_or(FoundationProtocolError::ServerSequenceGap)?;
            frame = self.read_house_handoff_frame().await?;
        }
        // The committed destination has its own command and sequence namespace.
        // Never retry the source command against it; a failed snapshot poisons the session.
        self.connection_generation = ack.connection_generation;
        self.last_server_sequence = 0;
        self.next_command_id = 1;
        self.first_command_id = 1;
        self.last_probe_id = 0;
        self.duplicates.clear();
        self.unanswered.clear();
        self.delivered_npc_purchases.clear();
        // Deltas received while waiting for the ACK belong to the source.
        self.events.clear();
        self.replay = Default::default();
        self.admission_snapshots = None;
        self.join_snapshot.game_session_id = GameSessionId::decode(&ack.session)?;
        // Each destination starts its stash view, its spell catalogue and their revisions in a
        // new namespace.
        let source_domain = |domain| {
            matches!(
                domain,
                wire::STATE_DOMAIN_HOUSE_SCOPE
                    | oteryn_protocol_oteryn::stash::DOMAIN_STASH
                    | oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG
            )
        };
        self.gated_snapshots
            .retain(|domain| !source_domain(domain.domain_id));
        self.gated_revisions
            .retain(|(domain, _)| !source_domain(*domain));
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ServerToClient, true)?;
        self.check_generation(&envelope)?;
        if let Some(error) = session_exchange::terminal_protocol_error(&envelope, &ack.selection)? {
            return Err(error);
        }
        if envelope.message_type() != MessageType::SnapshotBegin {
            return Err(SessionError::UnexpectedMessage {
                expected: MessageType::SnapshotBegin,
                actual: envelope.message_type(),
            });
        }
        self.replace_snapshot_at(envelope.payload(), snapshot_sequence)
            .await?;
        if !request.exit {
            let snapshot = self
                .gated_snapshot(wire::STATE_DOMAIN_HOUSE_SCOPE)
                .ok_or(SessionError::MissingDomain(wire::STATE_DOMAIN_HOUSE_SCOPE))?;
            let scope = wire::decode_house_transfer_ack(&snapshot.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            if &scope != ack {
                return Err(SessionError::SessionUnusable);
            }
        }
        if let Some(stop) = ambient_stop {
            self.queue_event(stop)?;
        }
        self.last_received = tokio::time::Instant::now();
        Ok(())
    }

    async fn read_house_handoff_frame(&mut self) -> Result<Vec<u8>, SessionError> {
        bounded(
            self.deadline,
            "house handoff snapshot",
            read_frame(&mut self.stream),
        )
        .await
    }
}

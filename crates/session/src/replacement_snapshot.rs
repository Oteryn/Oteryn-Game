//! Mid-session atomic replacements use the same transfer and domain validators as admission.
use super::*;
use snapshot_state::SnapshotState;

impl<S: SessionStream> Session<S> {
    pub(super) async fn replace_snapshot(&mut self, payload: &[u8]) -> Result<(), SessionError> {
        self.replace_snapshot_with_scope_change(payload)
            .await
            .map(|_| ())
    }

    pub(super) async fn replace_snapshot_with_scope_change(
        &mut self,
        payload: &[u8],
    ) -> Result<Option<SessionError>, SessionError> {
        let expected = self
            .last_server_sequence
            .checked_add(1)
            .ok_or(FoundationProtocolError::ServerSequenceGap)?;
        self.replace_snapshot_at_with_scope_change(payload, expected, None)
            .await
    }

    pub(super) async fn replace_snapshot_at(
        &mut self,
        payload: &[u8],
        expected: u64,
    ) -> Result<(), SessionError> {
        self.replace_snapshot_at_with_scope_change(payload, expected, None)
            .await
            .map(|_| ())
    }

    /// A correlated map resync replaces only domain 17 and advances its revision.
    pub(super) async fn replace_resynced_map(
        &mut self,
        payload: &[u8],
        expected: u64,
        revision: u64,
    ) -> Result<(), SessionError> {
        self.replace_snapshot_at_with_scope_change(payload, expected, Some(revision))
            .await
            .map(|_| ())
    }

    async fn replace_snapshot_at_with_scope_change(
        &mut self,
        payload: &[u8],
        expected: u64,
        resync_map_revision: Option<u64>,
    ) -> Result<Option<SessionError>, SessionError> {
        let begin = decode_snapshot_begin(payload)?;
        if begin.target_server_sequence != expected {
            return Err(SessionError::ServerSequenceMismatch {
                expected,
                actual: begin.target_server_sequence,
            });
        }
        let body = snapshot_transfer::read_body(
            &mut self.stream,
            self.deadline,
            self.connection_generation,
            &begin,
            &self.selected_capabilities,
        )
        .await?;
        if let Some(revision) = resync_map_revision {
            let domains = decode_snapshot_body(&body)?;
            if !matches!(domains.as_slice(), [map]
                if map.domain_id == oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW
                    && map.revision > revision)
            {
                return Err(FoundationProtocolError::StateRevisionMismatch.into());
            }
        }
        if let Some(changed) = self.adopt_activity_snapshot(&body).await? {
            return Ok(Some(changed));
        }
        if decode_snapshot_body(&body)?
            .iter()
            .any(|domain| domain.domain_id == 99)
        {
            self.replace_activity_scope(&body, expected).await?;
            return Ok(Some(SessionError::ScopeChanged));
        }
        let old = SnapshotState::capture(self);
        let next = SnapshotState::decode(
            &body,
            expected,
            &self.selected_capabilities,
            None,
            Some(&old),
        )?;
        let events = replacement_events(&body, expected, &old, &next)?;
        if self.bounded_event_count().saturating_add(events.len()) > MAX_QUEUED_EVENTS {
            return Err(SessionError::EventQueueOverflow {
                limit: MAX_QUEUED_EVENTS,
            });
        }
        next.install(self);
        self.last_server_sequence = expected;
        self.last_received = tokio::time::Instant::now();
        self.events.extend(events);
        Ok(None)
    }
}

fn applied<T>(
    server_sequence: u64,
    base_revision: u64,
    new_revision: u64,
    value: T,
) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence,
        base_revision,
        new_revision,
        value,
    }
}

pub(super) fn replacement_events(
    body: &[u8],
    expected: u64,
    old: &SnapshotState,
    next: &SnapshotState,
) -> Result<Vec<SessionEvent>, SessionError> {
    let mut events = next.events.clone();
    for domain in decode_snapshot_body(body)? {
        let base = match domain.domain_id {
            1 => old.spatial_revision,
            2 => old.overlay_revision,
            3 => old.vitals_revision,
            9 => old.inventory_revision,
            10 => old.combat_revision,
            11 => old.container_revision,
            12 => old.chat_revision,
            id => old
                .gated_revisions
                .iter()
                .find(|(domain, _)| *domain == id)
                .map_or(0, |(_, revision)| *revision),
        };
        events.push(SessionEvent::GatedSnapshotReplaced(applied(
            expected,
            base,
            domain.revision,
            GatedSnapshot {
                domain_id: domain.domain_id,
                snapshot_type: domain.snapshot_type,
                revision: domain.revision,
                payload: domain.payload.to_vec(),
            },
        )));
        let event = match domain.domain_id {
            oteryn_protocol_oteryn::presentation::STATE_DOMAIN_ACTOR_COOLDOWNS => {
                next.actor_cooldown_snapshot.clone().map(|value| {
                    SessionEvent::ActorCooldowns(applied(expected, base, domain.revision, value))
                })
            }
            17 => {
                let base = old
                    .gated_revisions
                    .iter()
                    .find(|(id, _)| *id == 17)
                    .map_or(0, |(_, revision)| *revision);
                Some(map_transport::replacement_event(
                    expected,
                    base,
                    domain.revision,
                    domain.payload,
                )?)
            }
            1 => next.world_spatial_observation.map(|value| {
                SessionEvent::WorldSpatial(applied(
                    expected,
                    old.spatial_revision,
                    domain.revision,
                    value,
                ))
            }),
            2 => next.world_object_overlay.clone().map(|value| {
                SessionEvent::WorldObjectOverlaySnapshot(applied(
                    expected,
                    old.overlay_revision,
                    domain.revision,
                    value,
                ))
            }),
            14 => next.container_views.clone().map(|value| {
                SessionEvent::ContainerViews(applied(expected, base, domain.revision, value))
            }),
            12 => next.chat.clone().map(|value| {
                SessionEvent::ChatSnapshot(applied(
                    expected,
                    old.chat_revision,
                    domain.revision,
                    value,
                ))
            }),
            3 => next.actor_vitals.map(|value| {
                SessionEvent::ActorVitals(applied(
                    expected,
                    old.vitals_revision,
                    domain.revision,
                    value,
                ))
            }),
            9 => next.inventory.clone().map(|value| {
                SessionEvent::Inventory(applied(
                    expected,
                    old.inventory_revision,
                    domain.revision,
                    value,
                ))
            }),
            10 => next.combat_state.map(|value| {
                SessionEvent::ActorCombatState(applied(
                    expected,
                    old.combat_revision,
                    domain.revision,
                    value,
                ))
            }),
            11 => next.open_container.clone().map(|value| {
                SessionEvent::OpenContainer(applied(
                    expected,
                    old.container_revision,
                    domain.revision,
                    value,
                ))
            }),
            _ => None,
        };
        if let Some(event) = event {
            events.push(event);
        }
    }
    Ok(events)
}

impl<S: SessionStream> Session<S> {
    /// A correlated map `StateRevisionMismatch` recovers domain 17; any other post-admission
    /// `ProtocolError` stays terminal.
    pub(super) async fn resolve_protocol_control(
        &mut self,
        envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
    ) -> Result<Option<u64>, SessionError> {
        let Some(terminal) = terminal_protocol_error(envelope, &self.selected_capabilities)? else {
            return Ok(None);
        };
        let control = decode_protocol_error(envelope.payload())?;
        let domain = oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW;
        let Some(revision) = self.gated_snapshot(domain).map(|map| map.revision) else {
            return Err(terminal);
        };
        if control.error_code != FoundationProtocolError::StateRevisionMismatch.code()
            || control.disposition != ProtocolDisposition::ResyncRequired
            || control.related_command_id < self.first_command_id
            || control.related_command_id >= self.next_command_id
            || control.expected_command_id != 0
            || control.expected_server_sequence != 0
        {
            return Err(terminal);
        }
        let request = oteryn_protocol_oteryn::encode_resync_request(
            self.connection_generation,
            self.last_server_sequence,
            &[(domain, revision)],
        )?;
        bounded(
            self.deadline,
            "map resync",
            self.start_map_recovery(&request, revision),
        )
        .await?;
        Ok(Some(control.related_command_id))
    }

    // Every post-admission read polls the protocol-control check. Build the map recovery,
    // with its replacement snapshot, on the heap and off that poll frame so the read
    // futures keep their size.
    #[inline(never)]
    pub(super) fn start_map_recovery<'a>(
        &'a mut self,
        request: &'a [u8],
        revision: u64,
    ) -> std::pin::Pin<Box<impl Future<Output = Result<(), SessionError>> + 'a>> {
        Box::pin(self.recover_map(request, revision))
    }

    async fn recover_map(&mut self, request: &[u8], revision: u64) -> Result<(), SessionError> {
        write_frame(&mut self.stream, request).await?;
        loop {
            let frame = read_frame(&mut self.stream).await?;
            self.last_received = tokio::time::Instant::now();
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            self.check_generation(&envelope)?;
            if let Some(error) = self.terminal_protocol_error(&envelope)? {
                return Err(error);
            }
            match envelope.message_type() {
                MessageType::LivenessProbe => self.answer_probe(envelope.payload()).await?,
                MessageType::StateDelta => {
                    let sequence = self.next_sequence(&envelope)?;
                    let event = self
                        .apply_pushed_delta(sequence, envelope.payload())
                        .await?;
                    self.queue_event(event)?;
                }
                MessageType::CommandResult if self.take_unanswered(envelope.payload())? => {
                    self.next_sequence(&envelope)?;
                }
                MessageType::SnapshotBegin => {
                    // ID 1 is reserved for admission. Ordinary map snapshots use the
                    // same sequence boundary, including the first replacement at 2.
                    let expected = self
                        .last_server_sequence
                        .checked_add(1)
                        .ok_or(FoundationProtocolError::ServerSequenceGap)?
                        .max(2);
                    self.replace_resynced_map(envelope.payload(), expected, revision)
                        .await?;
                    return Ok(());
                }
                actual => {
                    return Err(SessionError::UnexpectedMessage {
                        expected: MessageType::SnapshotBegin,
                        actual,
                    });
                }
            }
        }
    }
}

/// A post-admission `ProtocolError` as the terminal `ServerProtocolError`; `None` for any other
/// message. A trace without the selected trace capability fails closed.
pub(super) fn terminal_protocol_error(
    envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
    selected_capabilities: &[u32],
) -> Result<Option<SessionError>, SessionError> {
    if envelope.message_type() != MessageType::ProtocolError {
        return Ok(None);
    }
    let error = decode_protocol_error(envelope.payload())?;
    if error.connection_trace.is_some()
        && !selected_capabilities
            .contains(&oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1)
    {
        return Err(FoundationProtocolError::MalformedEnvelope.into());
    }
    Ok(Some(SessionError::ServerProtocolError {
        code: error.error_code,
        connection_trace: error.connection_trace,
    }))
}

//! Client continuity and recovery over a replacement transport.
use super::*;

/// CAP-NEG-1: a resume keeps the original selected set and never widens it. The client calls
/// this with the set it holds and the set a `ServerResumeAccepted` carries; a mismatch means the
/// resume must be abandoned for a fresh admission.
pub fn check_resume_selection(original: &[u32], resumed: &[u32]) -> Result<(), SessionError> {
    let same = original.len() == resumed.len() && resumed.iter().all(|id| original.contains(id));
    if same {
        Ok(())
    } else {
        Err(SessionError::ResumeSelectionChanged)
    }
}

/// Retained client continuity after closing a transport. This grants no server authority.
#[derive(Debug, Clone)]
pub struct RecoveryState {
    pub(super) reconnect_proof: Option<ReconnectProof>,
    pub(super) game_session_id: GameSessionId,
    pub(super) world_id: [u8; 16],
    pub(super) activity_scope: Option<activity_scope::ActivityScopeSnapshot>,
    pub(super) connection_generation: u64,
    pub(super) next_command_id: u64,
    pub(super) last_server_sequence: u64,
    pub(super) selected_capabilities: Vec<u32>,
}

#[derive(Clone, Copy)]
pub struct Recovery<'a> {
    pub reconnect_material: &'a [u8],
    pub schema_revision: u32,
    pub client_build_id: &'a str,
    pub deadline: Duration,
    pub appearance_items: Option<AppearanceItemDictionary<'a>>,
}

impl std::fmt::Debug for Recovery<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Recovery")
            .field("reconnect_material", &"[REDACTED]")
            .field("schema_revision", &self.schema_revision)
            .field("client_build_id", &self.client_build_id)
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

/// Inputs for Game fast reconnect. The credential is transferred with the disconnected session.
#[derive(Debug, Clone, Copy)]
pub struct Reconnect<'a> {
    pub schema_revision: u32,
    pub client_build_id: &'a str,
    pub deadline: Duration,
    pub appearance_items: Option<AppearanceItemDictionary<'a>>,
}

#[derive(Clone)]
pub(super) struct ReconnectProof {
    material: Arc<[u8]>,
    received: tokio::time::Instant,
}

impl ReconnectProof {
    pub(super) fn new(material: &[u8]) -> Self {
        Self {
            material: Arc::from(material),
            received: tokio::time::Instant::now(),
        }
    }

    pub(super) fn usable(&self) -> bool {
        // The proof is opaque. This bounds local retention for reentry; Game checks
        // its signed expiry (which can be earlier) on both PREPARE and COMMIT.
        self.received.elapsed() < Duration::from_secs(24 * 60 * 60)
    }
}

impl std::fmt::Debug for ReconnectProof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

/// Game can replay at most two identical acceptances on the winning transport.
pub(super) struct ResumeAcceptanceReplay {
    frame: Vec<u8>,
    remaining: u8,
}

impl ResumeAcceptanceReplay {
    pub(super) fn consume(replay: &mut Option<Self>, frame: &[u8]) -> bool {
        let Some(expected) = replay.as_mut().filter(|expected| expected.frame == frame) else {
            return false;
        };
        expected.remaining -= 1;
        if expected.remaining == 0 {
            *replay = None;
        }
        true
    }
}

impl RecoveryState {
    /// Whether this continuity state holds a locally usable Game proof.
    pub fn has_reconnect_proof(&self) -> bool {
        self.reconnect_proof
            .as_ref()
            .is_some_and(ReconnectProof::usable)
    }
}

/// Validate the bootstrap reply before consuming its payload, preserving server refusals.
fn resume_reply<'a>(
    frame: &'a [u8],
    capabilities: &[u32],
) -> Result<oteryn_protocol_oteryn::WireEnvelopeView<'a>, SessionError> {
    let envelope = decode_wire_envelope(frame)?;
    envelope.validate(Direction::ServerToClient, false)?;
    if let Some(error) = session_exchange::terminal_protocol_error(&envelope, capabilities)? {
        return Err(error);
    }
    Ok(envelope)
}

impl<S: SessionStream> Session<S> {
    /// Close the transport, retaining the last applied sequence and the command ID lower bound.
    pub fn disconnect(self) -> RecoveryState {
        RecoveryState {
            reconnect_proof: self.reconnect_proof.filter(ReconnectProof::usable),
            game_session_id: self.join_snapshot.game_session_id,
            world_id: self.world_id,
            activity_scope: self.activity_scope,
            connection_generation: self.connection_generation,
            next_command_id: self.next_command_id,
            last_server_sequence: self.last_server_sequence,
            selected_capabilities: self.selected_capabilities,
        }
    }

    /// Write a real step and close without reading its outcome. Recovery's next-command
    /// lower bound remains this unacknowledged id; the server snapshot decides whether it ran.
    pub async fn disconnect_after_step(
        mut self,
        direction: StepDirection,
    ) -> Result<RecoveryState, SessionError> {
        self.ensure_usable()?;
        if direction.is_diagonal()
            && !self.is_selected(world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1)
        {
            return Err(SessionError::CapabilityNotSelected {
                capability: world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            });
        }
        self.next_command_id
            .checked_add(1)
            .ok_or(SessionError::CommandIdExhausted)?;
        let frame = self.encode_current_command(&ClientCommandValue {
            command_id: self.next_command_id,
            command_type: world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &world_spatial::encode_step_intent(direction),
        })?;
        bounded(
            self.deadline,
            "pending step write",
            write_frame(&mut self.stream, &frame),
        )
        .await?;
        Ok(self.disconnect())
    }

    /// Recover the same logical session over a new transport using an existing server credential.
    pub async fn resume(
        stream: S,
        previous: RecoveryState,
        recovery: Recovery<'_>,
    ) -> Result<Self, SessionError> {
        Self::resume_inner(stream, previous, recovery, false).await
    }

    /// Reconnect on a replacement authenticated transport using the last committed Game proof.
    pub async fn reconnect(
        stream: S,
        mut previous: RecoveryState,
        options: Reconnect<'_>,
    ) -> Result<Self, SessionError> {
        let proof = previous
            .reconnect_proof
            .take()
            .filter(ReconnectProof::usable)
            .ok_or(FoundationProtocolError::MalformedEnvelope)?;
        Self::resume_inner(
            stream,
            previous,
            Recovery {
                reconnect_material: &proof.material,
                schema_revision: options.schema_revision,
                client_build_id: options.client_build_id,
                deadline: options.deadline,
                appearance_items: options.appearance_items,
            },
            true,
        )
        .await
    }

    async fn resume_inner(
        mut stream: S,
        previous: RecoveryState,
        recovery: Recovery<'_>,
        fast: bool,
    ) -> Result<Self, SessionError> {
        use oteryn_protocol_oteryn::recovery::{
            ClientResumeValue, decode_resume_prepared, decode_server_resume_accepted,
            encode_client_resume,
        };
        let request = ClientResumeValue {
            game_session_id: previous.game_session_id,
            reconnect_material: recovery.reconnect_material,
            last_applied_server_sequence: previous.last_server_sequence,
            schema_revision: recovery.schema_revision,
            client_build_id: recovery.client_build_id,
            supported_capabilities: &previous.selected_capabilities,
        };
        bounded(
            recovery.deadline,
            "ClientResume",
            write_frame(&mut stream, &encode_client_resume(&request)?),
        )
        .await?;
        let first = bounded(
            recovery.deadline,
            "ServerResumeAccepted",
            read_frame(&mut stream),
        )
        .await?;
        let reply = resume_reply(&first, &previous.selected_capabilities)?;
        let mut prepared = None;
        let final_frame;
        let envelope = if fast {
            if reply.message_type() != MessageType::ServerResumePrepared {
                return Err(SessionError::UnexpectedMessage {
                    expected: MessageType::ServerResumePrepared,
                    actual: reply.message_type(),
                });
            }
            let candidate = decode_resume_prepared(reply.payload())?;
            if candidate.game_session_id != previous.game_session_id
                || candidate.candidate_generation <= previous.connection_generation
                || candidate.reconnect_material == recovery.reconnect_material
            {
                return Err(FoundationProtocolError::MalformedEnvelope.into());
            }
            bounded(
                recovery.deadline,
                "ClientResume commit",
                write_frame(
                    &mut stream,
                    &encode_client_resume(&ClientResumeValue {
                        reconnect_material: candidate.reconnect_material,
                        ..request
                    })?,
                ),
            )
            .await?;
            prepared = Some(candidate);
            final_frame = bounded(
                recovery.deadline,
                "ServerResumeAccepted",
                read_frame(&mut stream),
            )
            .await?;
            resume_reply(&final_frame, &previous.selected_capabilities)?
        } else {
            final_frame = Vec::new();
            reply
        };
        if envelope.message_type() != MessageType::ServerResumeAccepted {
            return Err(SessionError::UnexpectedMessage {
                expected: MessageType::ServerResumeAccepted,
                actual: envelope.message_type(),
            });
        }
        let accepted = decode_server_resume_accepted(envelope.payload())?;
        let material = envelope.reconnect_material()?;
        if let Some(prepared) = prepared
            && (accepted.game_session_id != prepared.game_session_id
                || accepted.connection_generation != prepared.candidate_generation
                || material.is_some_and(|proof| proof != prepared.reconnect_material))
        {
            return Err(FoundationProtocolError::MalformedEnvelope.into());
        }
        let reconnect_proof = material.map(ReconnectProof::new);
        check_resume_selection(
            &previous.selected_capabilities,
            &accepted.selected_capabilities,
        )?;
        let successor = accepted.game_session_id != previous.game_session_id;
        if accepted.schema_revision != recovery.schema_revision
            || if successor {
                !previous.selected_capabilities.contains(&117)
                    || accepted.connection_generation != 1
                    || accepted.current_server_sequence != 1
                    || accepted.next_command_id != 1
            } else {
                accepted.connection_generation <= previous.connection_generation
                    || accepted.current_server_sequence < previous.last_server_sequence
                    || accepted.next_command_id < previous.next_command_id
            }
        {
            return Err(FoundationProtocolError::MalformedEnvelope.into());
        }
        // Decode a private temporary session. A changed UUID is never exposed before
        // its complete first snapshot proves the exact committed source lineage.
        let resume_replay = if fast {
            Some(ResumeAcceptanceReplay {
                frame: final_frame,
                remaining: 2,
            })
        } else {
            None
        };
        let mut resumed = Self::read_join(
            stream,
            recovery.deadline,
            recovery.appearance_items,
            JoinAcceptance {
                game_session_id: accepted.game_session_id,
                world_id: previous.world_id,
                activity_scope: if successor {
                    None
                } else {
                    previous.activity_scope
                },
                connection_generation: accepted.connection_generation,
                next_command_id: accepted.next_command_id,
                selected_capabilities: accepted.selected_capabilities,
                recovery_sequence: Some(accepted.current_server_sequence),
            },
            resume_replay,
        )
        .await?;
        if successor
            && !resumed.activity_scope.as_ref().is_some_and(|scope| {
                scope.source_session == *previous.game_session_id.as_bytes()
                    && scope.session == *accepted.game_session_id.as_bytes()
            })
        {
            return Err(FoundationProtocolError::MalformedEnvelope.into());
        }
        resumed.reconnect_proof = reconnect_proof;
        Ok(resumed)
    }
}

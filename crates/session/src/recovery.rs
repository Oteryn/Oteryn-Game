//! Client continuity and recovery over a replacement transport.
use super::*;
use std::{future::Future, pin::Pin};
use tokio::io::AsyncWriteExt;

pub(super) struct ReconnectMaterial(Vec<u8>);

impl ReconnectMaterial {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

impl std::fmt::Debug for ReconnectMaterial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Debug)]
pub(super) struct ReconnectProof {
    material: ReconnectMaterial,
    session: GameSessionId,
    generation: u64,
}

impl ReconnectProof {
    pub(super) fn new(bytes: &[u8], session: GameSessionId, generation: u64) -> Self {
        Self {
            material: ReconnectMaterial::new(bytes),
            session,
            generation,
        }
    }
}

type Dial<S> = Box<dyn Fn() -> Pin<Box<dyn Future<Output = io::Result<S>> + Send>> + Send + Sync>;

pub(super) struct ReceiptReconnect<S> {
    dial: Dial<S>,
    build: String,
    schema: u32,
}

impl<S> std::fmt::Debug for ReceiptReconnect<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReceiptReconnect")
    }
}

/// Mutations whose authenticated resume path can supply the original terminal result.
#[derive(Debug, Clone, Copy)]
pub enum ResumeReceipt {
    Market,
    PartyHuntReset,
}

impl ResumeReceipt {
    fn route(self) -> (u32, u32, &'static [u8]) {
        // Ingress classifies the retired ordinal before it reads command parameters.
        // Each placeholder is invalid for that mutation's live decoder.
        match self {
            Self::Market => (
                market::CAPABILITY_MARKET_V1,
                market::COMMAND_TYPE_MARKET,
                &[],
            ),
            Self::PartyHuntReset => (
                analyser_party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
                analyser_party::COMMAND_TYPE_ANALYSER_PARTY_RESET,
                &[0],
            ),
        }
    }
}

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
    pub(super) game_session_id: GameSessionId,
    pub(super) world_id: [u8; 16],
    pub(super) activity_scope: Option<activity_scope::ActivityScopeSnapshot>,
    pub(super) connection_generation: u64,
    pub(super) next_command_id: u64,
    pub(super) last_server_sequence: u64,
    pub(super) selected_capabilities: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct Recovery<'a> {
    pub reconnect_material: &'a [u8],
    pub schema_revision: u32,
    pub client_build_id: &'a str,
    pub deadline: Duration,
    pub appearance_items: Option<AppearanceItemDictionary<'a>>,
}

impl<S: SessionStream> Session<S> {
    /// Close between completed commands, retaining the continuity the server must prove on recovery.
    pub fn disconnect(self) -> RecoveryState {
        self.continuity()
    }

    fn continuity(&self) -> RecoveryState {
        RecoveryState {
            game_session_id: self.join_snapshot.game_session_id,
            world_id: self.world_id,
            activity_scope: self.activity_scope.clone(),
            connection_generation: self.connection_generation,
            next_command_id: self.next_command_id,
            last_server_sequence: self.last_server_sequence,
            selected_capabilities: self.selected_capabilities.clone(),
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
        // Dropping with unread inbound resets the connection, which can discard the step before
        // the peer reads it: half-close and drain, best effort within the session deadline.
        let _drained = tokio::time::timeout(self.deadline, async {
            self.stream.shutdown().await?;
            tokio::io::copy(&mut self.stream, &mut tokio::io::sink()).await
        })
        .await;
        Ok(self.disconnect())
    }

    /// Recover the same logical session over a new transport using an existing server credential.
    pub async fn resume(
        mut stream: S,
        previous: RecoveryState,
        recovery: Recovery<'_>,
    ) -> Result<Self, SessionError> {
        use oteryn_protocol_oteryn::recovery::{
            ClientResumeValue, decode_server_resume_accepted, encode_client_resume,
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
        let mut frame = bounded(
            recovery.deadline,
            "ServerResumeAccepted",
            read_frame(&mut stream),
        )
        .await?;
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ServerToClient, false)?;
        let prepared = if envelope.message_type() == MessageType::ServerResumePrepared {
            let prepared =
                oteryn_protocol_oteryn::recovery::decode_resume_prepared(envelope.payload())?;
            if prepared.game_session_id != previous.game_session_id
                || previous.connection_generation.checked_add(1)
                    != Some(prepared.candidate_generation)
            {
                return Err(FoundationProtocolError::MalformedEnvelope.into());
            }
            let material = ReconnectMaterial::new(prepared.reconnect_material);
            let confirmation = encode_client_resume(&ClientResumeValue {
                reconnect_material: material.0.as_slice(),
                ..request
            })?;
            bounded(
                recovery.deadline,
                "ClientResume confirmation",
                write_frame(&mut stream, &confirmation),
            )
            .await?;
            let expected = (prepared.candidate_generation, material);
            frame = bounded(
                recovery.deadline,
                "ServerResumeAccepted",
                read_frame(&mut stream),
            )
            .await?;
            Some(expected)
        } else {
            None
        };
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ServerToClient, false)?;
        // A resume the server took but cannot join (`SESSION_JOIN_UNAVAILABLE`) ends with its
        // `ProtocolError`: keep its code and trace.
        if let Some(error) =
            session_exchange::terminal_protocol_error(&envelope, &previous.selected_capabilities)?
        {
            return Err(error);
        }
        if envelope.message_type() != MessageType::ServerResumeAccepted {
            return Err(SessionError::UnexpectedMessage {
                expected: MessageType::ServerResumeAccepted,
                actual: envelope.message_type(),
            });
        }
        let accepted = decode_server_resume_accepted(envelope.payload())?;
        check_resume_selection(
            &previous.selected_capabilities,
            &accepted.selected_capabilities,
        )?;
        let accepted_material = envelope.reconnect_material()?;
        if let Some((generation, material)) = prepared
            && (accepted.game_session_id != previous.game_session_id
                || accepted.connection_generation != generation
                || accepted_material != Some(material.0.as_slice()))
        {
            return Err(FoundationProtocolError::MalformedEnvelope.into());
        }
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
        resumed.reconnect_material = accepted_material.map(|bytes| {
            ReconnectProof::new(
                bytes,
                accepted.game_session_id,
                accepted.connection_generation,
            )
        });
        Ok(resumed)
    }

    /// Supplies the original authenticated endpoint for a one-shot receipt read.
    pub fn configure_receipt_resume<F>(
        &mut self,
        schema: u32,
        build: String,
        dial: impl Fn() -> F + Send + Sync + 'static,
    ) where
        F: Future<Output = io::Result<S>> + Send + 'static,
    {
        if self.reconnect_material.is_some()
            && [ResumeReceipt::Market, ResumeReceipt::PartyHuntReset]
                .into_iter()
                .any(|kind| self.is_selected(kind.route().0))
        {
            self.receipt_reconnect = Some(ReceiptReconnect {
                dial: Box::new(move || Box::pin(dial())),
                build,
                schema,
            });
        }
    }

    pub fn receipt_resume_available(&self, kind: ResumeReceipt) -> bool {
        self.receipt_reconnect.is_some() && self.is_selected(kind.route().0)
    }

    /// Fetches the retired command's result on an authenticated successor connection.
    /// The replacement request carries no valid mutation, even if a peer misroutes it.
    pub async fn recover_receipt(
        &mut self,
        kind: ResumeReceipt,
        key: command_receipt::ReceiptKey,
    ) -> Result<Option<GatedCommandResult>, SessionError> {
        let ordinal = key.original_command_id.get();
        if !self.receipt_resume_available(kind)
            || self.join_snapshot.game_session_id != key.original_session
            || self.next_command_id != ordinal.saturating_add(1)
            || self.reconnect_material.as_ref().is_none_or(|proof| {
                proof.session != key.original_session
                    || proof.generation != self.connection_generation
            })
        {
            return Ok(None);
        }
        let Some(reconnect) = self.receipt_reconnect.take() else {
            return Ok(None);
        };
        let Some(material) = self.reconnect_material.take() else {
            return Ok(None);
        };
        self.unusable = true;
        let previous = self.continuity();
        let deadline = self.deadline;
        let recovered = async {
            // Ask the old stream to close before the node checks the control-loss record.
            let _ = bounded(deadline / 4, "receipt source close", self.stream.shutdown()).await;
            let mut resumed = loop {
                let replacement = (reconnect.dial)().await?;
                match Self::resume(
                    replacement,
                    previous.clone(),
                    Recovery {
                        reconnect_material: &material.material.0,
                        schema_revision: reconnect.schema,
                        client_build_id: &reconnect.build,
                        deadline,
                        appearance_items: None,
                    },
                )
                .await
                {
                    Err(SessionError::ServerProtocolError { code, .. })
                        if code
                            == FoundationProtocolError::ReconnectHealthyBindingPresent.code() =>
                    {
                        // A healthy-binding refusal precedes preparation and leaves this proof valid.
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    outcome => break outcome?,
                }
            };
            if resumed.join_snapshot.game_session_id != key.original_session
                || resumed.next_command_id <= ordinal
            {
                return Ok(None);
            }
            resumed.read_receipt_replay(kind, ordinal).await
        };
        tokio::time::timeout(deadline, recovered)
            .await
            .map_err(|_| SessionError::Timeout("receipt resume"))?
    }

    async fn read_receipt_replay(
        &mut self,
        kind: ResumeReceipt,
        ordinal: u64,
    ) -> Result<Option<GatedCommandResult>, SessionError> {
        let (_, command_type, payload) = kind.route();
        let frame = self.encode_current_command(&ClientCommandValue {
            command_id: ordinal,
            command_type,
            payload,
        })?;
        write_frame(&mut self.stream, &frame).await?;
        loop {
            let (kind, sequence, payload) =
                self.read_sequenced_push("retired command receipt").await?;
            if kind == MessageType::StateDelta {
                self.apply_pushed_delta(sequence, &payload).await?;
                continue;
            }
            let reply = decode_command_result(&payload)?;
            if reply.command_id != ordinal {
                return Err(SessionError::CommandIdMismatch {
                    expected: ordinal,
                    actual: reply.command_id,
                });
            }
            return Ok((reply.status == CommandStatus::DuplicateReplay).then(|| {
                GatedCommandResult {
                    command_id: ordinal,
                    status: reply.status,
                    server_sequence: sequence,
                    payload: reply.payload.to_vec(),
                }
            }));
        }
    }
}

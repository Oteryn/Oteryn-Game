//! Command-result exchange and acknowledged replay.
use super::*;

impl<S: SessionStream> Session<S> {
    pub(crate) async fn send_and_read_result(
        &mut self,
        command_type: u32,
        payload: &[u8],
    ) -> Result<ReceivedResult, SessionError> {
        let result = self
            .send_and_read_result_if(command_type, payload, None::<fn() -> Option<()>>, None)
            .await?
            .ok_or(SessionError::SessionUnusable)?;
        self.legacy_result_gate()?;
        Ok(result)
    }

    pub(crate) async fn send_and_read_result_if<G>(
        &mut self,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
        exchange: Option<&ExchangeProgress>,
    ) -> Result<Option<ReceivedResult>, SessionError> {
        self.ensure_usable()?;
        // If the caller drops this future, a partial frame or its reply can remain on the wire.
        self.command_result_pending = true;
        let result = self
            .exchange_command_result(command_type, payload, acquire, exchange, None)
            .await;
        self.command_result_pending = false;
        self.answer_wait = None;
        result
    }

    /// Qualification replay of the original USE bytes from an acknowledged command.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn replay_acknowledged_world_use(
        &mut self,
        command_id: u64,
        payload: &[u8],
    ) -> Result<DuplicateOutcome, SessionError> {
        self.ensure_usable()?;
        if !(self.first_command_id..self.next_command_id).contains(&command_id) {
            return Err(SessionError::DuplicateForUnsentCommand { command_id });
        }
        self.command_result_pending = true;
        let result = self
            .exchange_command_result(
                world_object::COMMAND_TYPE_USE_INTENT,
                payload,
                None::<fn() -> Option<()>>,
                None,
                Some(command_id),
            )
            .await;
        self.command_result_pending = false;
        self.answer_wait = None;
        let result = self
            .poison_on_error(result)?
            .ok_or(SessionError::SessionUnusable)?;
        Ok(DuplicateOutcome {
            command_id: result.command_id,
            status: result.status,
            server_sequence: result.server_sequence,
            payload: result.payload,
        })
    }

    /// The link is alive but this answer did not come. Its late result is recognized by command
    /// ID, so the next command, above all Logout, can be sent. A logout without its own answer
    /// ends the session.
    fn give_up_answer(
        &mut self,
        command_id: u64,
        command_type: u32,
        replay_id: Option<u64>,
    ) -> SessionError {
        if replay_id.is_some()
            || command_type == logout::COMMAND_TYPE_LOGOUT_INTENT
            || self.unanswered.len() >= MAX_RETAINED_DUPLICATES
        {
            return SessionError::Timeout("CommandResult");
        }
        self.unanswered.push(command_id);
        SessionError::LogoutInterrupted { sent: true }
    }

    async fn exchange_command_result<G>(
        &mut self,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
        exchange: Option<&ExchangeProgress>,
        replay_id: Option<u64>,
    ) -> Result<Option<ReceivedResult>, SessionError> {
        let command_id = replay_id.unwrap_or(self.next_command_id);
        // Consume a fresh ID before writing. An acknowledged replay uses its old ID.
        if replay_id.is_none() {
            self.next_command_id = command_id
                .checked_add(1)
                .ok_or(SessionError::CommandIdExhausted)?;
        }
        let frame = self.encode_current_command(&ClientCommandValue {
            command_id,
            command_type,
            payload,
        })?;
        if let Some(capture) = self.exchange_capture.as_mut() {
            capture.request_frame.clone_from(&frame);
        }
        let gate = &self.logout_gate;
        if let Err(denied) = bounded(
            self.deadline,
            "ClientCommand write",
            write_guarded_frame(
                &mut self.stream,
                &frame,
                || {
                    // Device/submission retirement is still the outer fence.
                    let submission = match &acquire {
                        Some(acquire) => Some(acquire().ok_or(FirstWriteDenied::Submission)?),
                        None => None,
                    };
                    let permit = gate
                        .permit(command_type)
                        .ok_or(FirstWriteDenied::Exchange)?;
                    if exchange.is_some_and(|progress| !progress.permits_first_write(gate)) {
                        return Err(FirstWriteDenied::Exchange);
                    }
                    Ok((submission, permit))
                },
                || {
                    if let Some(progress) = exchange {
                        progress.sent(command_id);
                    }
                },
            ),
        )
        .await?
        {
            if replay_id.is_none() {
                self.next_command_id = command_id;
            }
            return match denied {
                FirstWriteDenied::Exchange => Err(SessionError::LogoutInterrupted { sent: false }),
                FirstWriteDenied::Submission
                    if exchange.is_none()
                        && self.legacy_logout_results
                        && gate.permit(command_type).is_none() =>
                {
                    Err(SessionError::LogoutInterrupted { sent: false })
                }
                FirstWriteDenied::Submission => Ok(None),
            };
        }

        if framing::frame_trace_enabled() {
            let validation = framing::command_trace_validation(
                command_type,
                &self.selected_capabilities,
                payload,
            );
            framing::trace_flushed_frame(
                self.connection_generation,
                frame.len(),
                format_args!(
                    "kind=ClientCommand id={command_id} type={command_type} validation={validation}"
                ),
            );
        }

        self.start_answer_wait();
        loop {
            let (message_type, server_sequence, result_payload) =
                match self.read_sequenced_push("CommandResult").await {
                    Err(SessionError::MapResynchronized {
                        command_id: refused,
                    }) if refused < command_id => continue,
                    // Preserve the existing USE API after confirmed recovery. The refusal
                    // is local and uses the replacement snapshot's sequence boundary.
                    Err(SessionError::MapResynchronized {
                        command_id: refused,
                    }) if refused == command_id
                        && replay_id.is_none()
                        && command_type == world_object::COMMAND_TYPE_USE_INTENT =>
                    {
                        return Ok(Some(ReceivedResult {
                            command_id,
                            error_code: 0,
                            status: CommandStatus::Accepted,
                            server_sequence: self.last_server_sequence,
                            payload: world_object::encode_use_result(
                                world_object::UseDisposition::StaleState,
                            )?,
                        }));
                    }
                    Err(SessionError::LogoutInterrupted { .. }) => {
                        return Err(self.give_up_answer(command_id, command_type, replay_id));
                    }
                    result => result?,
                };
            if message_type == MessageType::StateDelta {
                // Pushed before the result (the session never predicts the next frame's domain).
                let event = self
                    .apply_pushed_delta(server_sequence, &result_payload)
                    .await?;
                self.queue_event(event)?;
                continue;
            }
            let result = decode_command_result(&result_payload)?;
            let duplicate = matches!(
                result.status,
                CommandStatus::DuplicateReplay | CommandStatus::DuplicateOutcomeExpired
            );
            if result.command_id != command_id {
                if !duplicate {
                    return Err(SessionError::CommandIdMismatch {
                        expected: command_id,
                        actual: result.command_id,
                    });
                }
                // A retransmitted result for a different command is retained separately.
                if !(self.first_command_id..self.next_command_id).contains(&result.command_id) {
                    return Err(SessionError::DuplicateForUnsentCommand {
                        command_id: result.command_id,
                    });
                }
                if self.duplicates.len() >= MAX_RETAINED_DUPLICATES {
                    return Err(FoundationProtocolError::PayloadLimitExceeded.into());
                }
                self.duplicates.push(DuplicateOutcome {
                    command_id: result.command_id,
                    status: result.status,
                    server_sequence,
                    payload: result.payload.to_vec(),
                });
                continue;
            }
            if duplicate != replay_id.is_some() {
                return Err(SessionError::InconsistentCommandResult {
                    command_id,
                    status: result.status,
                });
            }
            return Ok(Some(ReceivedResult {
                command_id,
                status: result.status,
                error_code: result.error_code,
                server_sequence,
                payload: result.payload.to_vec(),
            }));
        }
    }
}

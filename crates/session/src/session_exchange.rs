//! Session session exchange.
use super::*;

use oteryn_protocol_oteryn::weapon_proficiency_receipt::{self, Reply, Request, Submission};
use std::{
    future::poll_fn,
    io,
    num::NonZeroU64,
    pin::Pin,
    task::{Poll, ready},
};

enum FirstWriteDenied {
    Submission,
    Exchange,
}

async fn write_guarded_frame<S: SessionStream, G>(
    stream: &mut S,
    body: &[u8],
    acquire: impl Fn() -> Result<G, FirstWriteDenied>,
    sent: impl FnOnce(),
) -> Result<Result<(), FirstWriteDenied>, SessionError> {
    let mut sent = Some(sent);
    let prefix = FrameLength::new(
        u32::try_from(body.len()).map_err(|_| FoundationProtocolError::FrameTooLarge)?,
    )?
    .to_prefix();
    let writer = &mut *stream;
    let written = poll_fn(move |cx| {
        // A pending transport accepted no bytes. Recheck on its next poll, without
        // holding the caller's guard across an await or abandoning a partial frame.
        let _guard = match acquire() {
            Ok(guard) => guard,
            Err(denied) => return Poll::Ready(Ok(Err(denied))),
        };
        let written = ready!(Pin::new(&mut *writer).poll_write(cx, &prefix))?;
        if written == 0 {
            return Poll::Ready(Err(io::Error::from(io::ErrorKind::WriteZero)));
        }
        if let Some(sent) = sent.take() {
            sent();
        }
        Poll::Ready(Ok(Ok(written)))
    })
    .await?;
    let written = match written {
        Ok(written) => written,
        Err(denied) => return Ok(Err(denied)),
    };
    stream.write_all(&prefix[written..]).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(Ok(()))
}

fn proficiency_submission(command_type: u32) -> Option<Submission> {
    match command_type {
        378 => Some(Submission::Select),
        379 | 380 | 392..=395 => Some(Submission::Modify),
        _ => None,
    }
}

impl GatedCommandResult {
    pub const WEAPON_PROFICIENCY_RECEIPT_CAPABILITY: u32 =
        weapon_proficiency_receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1;
    pub const WEAPON_PROFICIENCY_RECEIPT_COMMAND: u32 =
        weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;

    pub fn is_proficiency_mutation(command_type: u32) -> bool {
        proficiency_submission(command_type).is_some()
    }

    pub fn proficiency_state_placement(&self) -> Option<(u32, [u8; 16])> {
        let (state, placement) =
            weapon_proficiency_receipt::decode_state_with_actor(&self.payload)?;
        Some((state.definition, placement))
    }

    /// Binds a mutation sent immediately after this correlated placement observation.
    pub fn next_proficiency_receipt_key(
        &self,
        actor_placement: [u8; 16],
        session: [u8; 16],
        command_type: u32,
    ) -> Option<[u8; 41]> {
        Some(
            Request {
                actor_placement,
                original_session: GameSessionId::decode(&session).ok()?,
                original_command_id: NonZeroU64::new(self.command_id.checked_add(1)?)?,
                submission: proficiency_submission(command_type)?,
            }
            .encode(),
        )
    }

    pub fn proficiency_receipt_not_found(&self) -> bool {
        Reply::decode(&self.payload) == Some(Reply::NotFound)
    }

    /// Reconstructs the original result for the panel's normal reducer.
    pub fn into_proficiency_submission_result(mut self, key: &[u8; 41]) -> Self {
        let original = Request::decode(key);
        let payload = original.and_then(|request| {
            self.command_id = request.original_command_id.get();
            if !matches!(
                self.status,
                CommandStatus::Accepted | CommandStatus::DuplicateReplay
            ) {
                return None;
            }
            match (request.submission, Reply::decode(&self.payload)?) {
                (Submission::Select, Reply::Selected(reply)) => reply.encode(),
                (Submission::Modify, Reply::Modified(reply)) => Some(reply.encode()),
                _ => None,
            }
        });
        if let Some(payload) = payload {
            self.payload = payload;
        } else {
            self.status = CommandStatus::Rejected;
            self.payload.clear();
        }
        self
    }
}

/// The USE result and any negotiated presentation receipt.
pub struct UseReceipt {
    pub disposition: UseDisposition,
    pub gate_message_id: Option<u8>,
    pub utterance: Option<world_object::PotionUtterance>,
    pub reward: Option<[u8; 16]>,
}

impl<S: SessionStream> Session<S> {
    /// Attach the shell's gate before the worker begins serving commands.
    pub fn set_logout_gate(&mut self, gate: LogoutGate) {
        self.logout_gate = gate;
        self.legacy_logout_results = false;
    }

    /// Compatibility for adapters whose reducers still reserve state outside the exchange owner.
    pub fn set_legacy_logout_gate(&mut self, gate: LogoutGate) {
        self.logout_gate = gate;
        self.legacy_logout_results = true;
    }

    pub(super) fn legacy_result_gate(&self, command_type: u32) -> Result<(), SessionError> {
        if self.legacy_logout_results && self.logout_gate.permit(command_type).is_none() {
            return Err(SessionError::LogoutInterrupted { sent: true });
        }
        Ok(())
    }

    async fn claim_for_adapter(&mut self, domain_id: u32) -> Result<SessionEvent, SessionError> {
        let (event, queued) = self.read_claimed_delta(domain_id).await?;
        if self.legacy_logout_results && self.logout_gate.is_closed() {
            if !queued {
                self.queue_event(event)?;
            }
            return Err(SessionError::LogoutInterrupted { sent: true });
        }
        Ok(event)
    }

    pub fn decode_use_receipt(&self, payload: &[u8]) -> Result<UseReceipt, SessionError> {
        self.use_receipt_with_detail(payload)
            .map(|(receipt, _)| receipt)
    }

    fn use_receipt_with_detail(
        &self,
        payload: &[u8],
    ) -> Result<(UseReceipt, Option<item_movement::RefusalDetail>), SessionError> {
        // A committed reward has no refusal detail. Decode its bytes field before
        // passing legacy results through the varint-only refusal-detail decoder.
        if self.is_selected(world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1)
            && let Ok((disposition, gate_message_id, reward @ Some(_))) =
                world_object::decode_use_reward_result(payload)
        {
            return Ok((
                UseReceipt {
                    disposition,
                    gate_message_id,
                    utterance: None,
                    reward,
                },
                None,
            ));
        }
        let (payload, detail) =
            if refusal_detail::command_refusal_detail_selected(self.selected_capabilities()) {
                refusal_detail::split_command_refusal_detail(payload)
                    .map_err(SessionError::ItemView)?
            } else {
                self.item_result_payload(payload)?
            };
        let (disposition, gate_message_id, utterance) =
            if self.is_selected(world_object::CAPABILITY_POTION_UTTERANCE_V1) {
                world_object::decode_use_result_with_utterance(payload)?
            } else {
                let (disposition, gate) = world_object::decode_use_result_with_gate(payload)?;
                (disposition, gate, None)
            };
        if disposition == UseDisposition::MultiOfflineTraining
            && !self.is_selected(world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1)
        {
            return Err(world_object::WorldObjectError::Malformed.into());
        }
        if detail.is_some() && !refusal_detail::use_can_carry_refusal_detail(disposition) {
            return Err(SessionError::SessionUnusable);
        }
        Ok((
            UseReceipt {
                disposition,
                gate_message_id,
                utterance,
                reward: None,
            },
            detail,
        ))
    }

    /// Read the latest actor-owned Gift of Life activation occurrence.
    pub async fn wheel_gift_activation(&mut self) -> Result<GatedCommandResult, SessionError> {
        self.ensure_usable()?;
        let capability = world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1;
        if !self.is_selected(capability) {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        let result = self
            .send_and_read_result(wheel::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION, &[])
            .await;
        let result = self.poison_on_error(result)?;
        Ok(GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence: result.server_sequence,
            payload: result.payload,
        })
    }

    pub(super) fn terminal_protocol_error(
        &self,
        envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
    ) -> Result<Option<SessionError>, SessionError> {
        terminal_protocol_error(envelope, &self.selected_capabilities)
    }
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
            self.recover_map(&request, revision),
        )
        .await?;
        Ok(Some(control.related_command_id))
    }

    async fn recover_map(&mut self, request: &[u8], revision: u64) -> Result<(), SessionError> {
        write_frame(&mut self.stream, request).await?;
        loop {
            let frame = read_frame(&mut self.stream).await?;
            self.last_received = tokio::time::Instant::now();
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            self.check_generation(&envelope)?;
            match envelope.message_type() {
                MessageType::LivenessProbe => self.answer_probe(envelope.payload()).await?,
                MessageType::StateDelta => {
                    let sequence = self.next_sequence(&envelope)?;
                    let event = self.apply_state_delta(sequence, envelope.payload())?;
                    self.queue_event(event)?;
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

    pub(super) fn ensure_usable(&self) -> Result<(), SessionError> {
        if self.unusable {
            Err(SessionError::SessionUnusable)
        } else {
            Ok(())
        }
    }

    pub(super) fn poison_on_error<T>(
        &mut self,
        outcome: Result<T, SessionError>,
    ) -> Result<T, SessionError> {
        if let Err(error) = &outcome {
            self.poison_registered_exchange(error);
        }
        outcome
    }

    /// Applies the transport's fatal-error policy to a registered reply decoded by the client.
    pub fn poison_registered_exchange(&mut self, error: &SessionError) {
        if !matches!(
            error,
            SessionError::ScopeChanged
                | SessionError::ActivityScopeChanged
                | SessionError::MapResynchronized { .. }
                | SessionError::LogoutInterrupted { .. }
        ) {
            self.unusable = true;
        }
    }

    /// One typed movement attempt. A paced retry has its own registered first-write permit.
    pub async fn step_exchange(
        &mut self,
        direction: StepDirection,
        progress: &ExchangeProgress,
    ) -> Result<StepOutcome, SessionError> {
        self.ensure_usable()?;
        if direction.is_diagonal()
            && !self.is_selected(world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1)
        {
            return Err(SessionError::CapabilityNotSelected {
                capability: world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            });
        }
        let payload = world_spatial::encode_step_intent(direction);
        let result = self
            .exchange_step_with_progress(&payload, Some(progress))
            .await;
        self.poison_on_error(result)
    }

    pub(super) async fn exchange_step(
        &mut self,
        payload: &[u8],
    ) -> Result<StepOutcome, SessionError> {
        self.exchange_step_with_progress(payload, None).await
    }

    async fn exchange_step_with_progress(
        &mut self,
        payload: &[u8],
        progress: Option<&ExchangeProgress>,
    ) -> Result<StepOutcome, SessionError> {
        let command = world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
        let result = match progress {
            Some(progress) => {
                self.send_registered_result(command, payload, progress)
                    .await?
            }
            None => self.send_and_read_result(command, payload).await?,
        };
        let (step_result, detail) = if result.is_busy() {
            (
                world_spatial::StepResult {
                    disposition: StepDisposition::Rejected,
                    step_wait_ms: 0,
                },
                None,
            )
        } else {
            let (payload, detail) = self.item_result_payload(&result.payload)?;
            (
                world_spatial::decode_step_result_profile(
                    payload,
                    self.is_selected(CAPABILITY_PACED_MOVEMENT_V1),
                    self.is_selected(world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1),
                )?,
                detail,
            )
        };
        let disposition = step_result.disposition;
        check_status_pairing(
            result.command_id,
            result.status,
            matches!(
                disposition,
                StepDisposition::Rejected | StepDisposition::TooEarly
            ),
        )?;
        if detail.is_some() && disposition == StepDisposition::Moved {
            return Err(SessionError::SessionUnusable);
        }
        self.last_refusal_detail = detail;
        let world_spatial_delta =
            if result.status == CommandStatus::Accepted && disposition == StepDisposition::Moved {
                let domain = world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
                let event = if progress.is_some() {
                    self.read_claimed_delta(domain).await?.0
                } else {
                    self.claim_for_adapter(domain).await?
                };
                match event {
                    SessionEvent::WorldSpatial(delta) => Some(delta),
                    SessionEvent::WorldSpatialEntities(delta) => {
                        // The outcome carries only the observation; the entity enter/update/leave
                        // lists reach consumers through the event queue.
                        let observation = AppliedDelta {
                            server_sequence: delta.server_sequence,
                            base_revision: delta.base_revision,
                            new_revision: delta.new_revision,
                            value: WorldSpatialObservation {
                                content_generation: delta.value.content_generation,
                                actor_position: delta.value.actor_position,
                            },
                        };
                        self.queue_event(SessionEvent::WorldSpatialEntities(delta))?;
                        Some(observation)
                    }
                    other => {
                        return Err(SessionError::UnexpectedDomain {
                            expected: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                            actual: other.domain_id(),
                        });
                    }
                }
            } else {
                None
            };
        Ok(StepOutcome {
            step_wait_ms: step_result.step_wait_ms,
            command_id: result.command_id,
            status: result.status,
            disposition,
            result_server_sequence: result.server_sequence,
            world_spatial_delta,
            world_object_overlay_delta: None,
            gate_message_id: None,
        })
    }

    pub(super) async fn exchange_use(
        &mut self,
        payload: &[u8],
    ) -> Result<UseOutcome, SessionError> {
        let result = self
            .send_and_read_result(world_object::COMMAND_TYPE_USE_INTENT, payload)
            .await?;
        let (disposition, gate_message_id, detail) = if result.is_busy() {
            (UseDisposition::Rejected, None, None)
        } else {
            let (receipt, detail) = self.use_receipt_with_detail(&result.payload)?;
            let UseReceipt {
                disposition,
                gate_message_id,
                ..
            } = receipt;
            (disposition, gate_message_id, detail)
        };
        // Dispositions 11 to 17 and the gate message id exist only under capability 11, and
        // dispositions 18 and 19 only under capability 22.
        check_use_result_negotiated(
            disposition,
            gate_message_id,
            self.is_selected(world_interaction::CAPABILITY_WORLD_INTERACTION_V1),
            self.is_selected(world_object::CAPABILITY_RUNE_USE_V1),
        )?;
        check_status_pairing(
            result.command_id,
            result.status,
            disposition == UseDisposition::Rejected,
        )?;
        self.last_refusal_detail = detail;
        // A `Committed` use names no domain (it can change 2, 9, 11, several or none), so the
        // exchange returns at its result; its deltas go through the store and the event queue.
        Ok(CommandOutcome {
            command_id: result.command_id,
            status: result.status,
            disposition,
            result_server_sequence: result.server_sequence,
            world_spatial_delta: None,
            world_object_overlay_delta: None,
            gate_message_id,
        })
    }

    pub(super) async fn exchange_cast(
        &mut self,
        payload: &[u8],
    ) -> Result<CastOutcome, SessionError> {
        let result = self
            .send_and_read_result(
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload,
            )
            .await?;
        let (disposition, refusal_detail) = if result.is_busy()
            || (result.status == CommandStatus::Rejected && result.payload.is_empty())
        {
            (SpellCastDisposition::Rejected, None)
        } else if self.is_selected(oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1)
        {
            actor_spell::decode_spell_cast_result_with_detail(&result.payload)?
        } else {
            (
                actor_spell::decode_spell_cast_result(&result.payload)?,
                None,
            )
        };
        check_status_pairing(
            result.command_id,
            result.status,
            disposition == SpellCastDisposition::Rejected,
        )?;
        let actor_vitals_delta = if result.status == CommandStatus::Accepted
            && disposition == SpellCastDisposition::Cast
        {
            match self
                .claim_for_adapter(actor_spell::STATE_DOMAIN_ACTOR_VITALS)
                .await?
            {
                SessionEvent::ActorVitals(delta) => Some(delta),
                other => {
                    return Err(SessionError::UnexpectedDomain {
                        expected: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                        actual: other.domain_id(),
                    });
                }
            }
        } else {
            None
        };
        Ok(CastOutcome {
            command_id: result.command_id,
            status: result.status,
            disposition,
            refusal_detail,
            result_server_sequence: result.server_sequence,
            actor_vitals_delta,
        })
    }

    /// One counted or full-stack move. The attempt returns its typed result and command ID.
    pub async fn move_item_exchange(
        &mut self,
        request: item_movement::MoveRequest,
        progress: &ExchangeProgress,
    ) -> Result<(u64, item_movement::MoveResponse), SessionError> {
        self.ensure_usable()?;
        self.ensure_item_view()?;
        let selected = self.selected_capabilities();
        let selection = item_movement::selection(selected);
        let missing = match request.destination {
            ItemMoveDestination::Equipment(_) if !selection.equip_drop => {
                Some(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1)
            }
            ItemMoveDestination::Ground(_)
                if !selection.equip_drop && !selection.world_interaction =>
            {
                Some(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1)
            }
            ItemMoveDestination::Container(..) if !selection.container_tree => {
                Some(oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1)
            }
            _ => None,
        };
        if let Some(capability) = missing {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        let destination = match request.destination {
            ItemMoveDestination::Container(handle, Some(_)) if !selected.contains(&510) => {
                ItemMoveDestination::Container(handle, None)
            }
            destination => destination,
        };
        let mut payload = item_view::encode_item_move_intent_for(
            &ItemMoveIntent {
                source: request.source,
                destination,
            },
            selection,
        )
        .map_err(SessionError::ItemView)?;
        if let Some(count) = request.count {
            if !selected.contains(&61) {
                return Err(SessionError::CapabilityNotSelected { capability: 61 });
            }
            if !(1..=100).contains(&count) {
                return Err(SessionError::ItemView(
                    item_view::ItemViewWireError::Malformed,
                ));
            }
            // Command 9 uses field 6 for the negotiated stack count.
            payload.extend([0x30, count as u8]);
        }
        let result = self
            .send_registered_result(COMMAND_TYPE_ITEM_MOVE_INTENT, &payload, progress)
            .await;
        let result = self.poison_on_error(result)?;
        let reply = (|| {
            let (payload, detail) = if self
                .is_selected(refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1)
                && self.is_selected(refusal_detail::CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1)
            {
                refusal_detail::split_item_move_refusal_detail(&result.payload)
                    .map_err(SessionError::ItemView)?
            } else {
                self.item_result_payload(&result.payload)?
            };
            let outcome = item_view::decode_item_move_result_for(
                payload,
                item_movement::selection(self.selected_capabilities()),
            )
            .map_err(SessionError::ItemView)?;
            item_movement::check_move_status(result.command_id, result.status, outcome)?;
            if outcome == ItemMoveOutcome::Moved && detail.is_some() {
                return Err(SessionError::ItemView(
                    item_view::ItemViewWireError::Malformed,
                ));
            }
            Ok((
                result.command_id,
                item_movement::MoveResponse { outcome, detail },
            ))
        })();
        self.poison_on_error(reply)
    }

    /// Account achievement pages use foundation sequencing even without capability 612.
    pub async fn account_achievements_exchange(
        &mut self,
        page: u32,
        completion: Option<account_achievements::AchievementCompletion>,
        progress: &ExchangeProgress,
    ) -> Result<(u64, account_achievements::Response), SessionError> {
        use account_achievements::Response;
        use oteryn_protocol_oteryn::account_achievements as wire;

        self.ensure_usable()?;
        let (command, payload) = match completion {
            Some(completion) => {
                let capability = wire::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1;
                if !self.is_selected(capability) {
                    return Err(SessionError::CapabilityNotSelected { capability });
                }
                (
                    wire::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER,
                    wire::encode_account_achievements_filter(page, completion),
                )
            }
            None => (
                wire::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY,
                wire::encode_account_achievements_query(wire::AccountAchievementsQuery { page }),
            ),
        };
        let result = self
            .send_registered_result(command, &payload, progress)
            .await;
        let result = self.poison_on_error(result)?;
        let decoded = if matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            wire::decode_account_achievements_result(&result.payload)
                .ok()
                .filter(|reply| reply.page == page)
                .map(Response::Page)
                .ok_or(SessionError::Protocol(
                    FoundationProtocolError::MalformedFrame,
                ))
        } else {
            Ok(match result.error_code {
                code if code == FoundationProtocolError::PayloadLimitExceeded.code() => {
                    Response::PayloadLimitExceeded
                }
                code if code == FoundationProtocolError::AccountDataIntegrity.code() => {
                    Response::AccountDataIntegrity
                }
                _ => Response::Refused,
            })
        };
        Ok((result.command_id, self.poison_on_error(decoded)?))
    }

    pub(super) async fn send_registered_result(
        &mut self,
        command: u32,
        payload: &[u8],
        progress: &ExchangeProgress,
    ) -> Result<ReceivedResult, SessionError> {
        self.send_and_read_result_if(command, payload, None::<fn() -> Option<()>>, Some(progress))
            .await?
            .ok_or(SessionError::SessionUnusable)
    }

    /// Retain the original request and reply for a Highscores page or catalogue.
    pub async fn capture_highscores_command(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<HighscoresExchange, SessionError> {
        use oteryn_protocol_oteryn::{highscores, highscores_catalogue as catalogue};
        self.ensure_usable()?;
        if !matches!(
            (capability, command_type),
            (
                highscores::CAPABILITY_HIGHSCORES_V1,
                highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1
            ) | (
                catalogue::CAPABILITY,
                catalogue::COMMAND_CATALOGUE | catalogue::COMMAND_QUERY
            )
        ) {
            return Err(FoundationProtocolError::NotSupported.into());
        }
        if !self.is_selected(capability) {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        self.exchange_capture = Some(HighscoresExchange {
            game_session_id: self.join_snapshot.game_session_id,
            request_frame: Vec::new(),
            previous_server_sequence: self.last_server_sequence,
            pushed_frames: Vec::new(),
            result_frame: Vec::new(),
            error_code: 0,
        });
        let result = self.send_and_read_result(command_type, payload).await;
        let capture = self.exchange_capture.take();
        let result = self.poison_on_error(result)?;
        let mut capture = capture.ok_or(SessionError::SessionUnusable)?;
        capture.error_code = result.error_code;
        Ok(capture)
    }

    /// Sends one command under the next `CommandId` and reads its correlated `CommandResult`.
    pub(super) async fn send_and_read_result(
        &mut self,
        command_type: u32,
        payload: &[u8],
    ) -> Result<ReceivedResult, SessionError> {
        let result = self
            .send_and_read_result_if(command_type, payload, None::<fn() -> Option<()>>, None)
            .await?
            .ok_or(SessionError::SessionUnusable)?;
        self.legacy_result_gate(command_type)?;
        Ok(result)
    }

    pub(super) async fn send_and_read_result_if<G>(
        &mut self,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
        exchange: Option<&ExchangeProgress>,
    ) -> Result<Option<ReceivedResult>, SessionError> {
        let command_id = self.next_command_id;
        // Consumed before the write: an attempted (possibly half-written) command's id is never
        // reused.
        self.next_command_id = command_id
            .checked_add(1)
            .ok_or(SessionError::CommandIdExhausted)?;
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
            self.next_command_id = command_id;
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
            if matches!(
                result.status,
                CommandStatus::DuplicateReplay | CommandStatus::DuplicateOutcomeExpired
            ) {
                // FND-02 §13.2: a duplicate names an already reserved lower CommandId and is
                // never executed again, so it is only ever valid for a CommandId this session
                // sent before the current one; the current command's own result is never a
                // duplicate. It carries no delta and does not end the wait for the real result.
                if result.command_id == command_id {
                    return Err(SessionError::InconsistentCommandResult {
                        command_id,
                        status: result.status,
                    });
                }
                if result.command_id < self.first_command_id || result.command_id > command_id {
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
            if result.command_id != command_id {
                return Err(SessionError::CommandIdMismatch {
                    expected: command_id,
                    actual: result.command_id,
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

    /// Reads `StateDelta` frames until one names `domain_id` and returns it as the claimed delta:
    /// the first delta of that domain applied after the command's result, by revision alone.
    /// Deltas of other domains apply and queue on the way. `ServerSequence` and revision checks
    /// run for each frame.
    async fn read_claimed_delta(
        &mut self,
        domain_id: u32,
    ) -> Result<(SessionEvent, bool), SessionError> {
        loop {
            let (server_sequence, payload) = self
                .read_sequenced("StateDelta", MessageType::StateDelta)
                .await?;
            let event = self.apply_pushed_delta(server_sequence, &payload).await?;
            if event.domain_id() == domain_id {
                return Ok((event, false));
            }
            if domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS
                && let SessionEvent::GiftOfLife { vitals, .. } = &event
            {
                let claimed = vitals.clone();
                self.queue_event(event)?;
                return Ok((SessionEvent::ActorVitals(claimed), true));
            }
            self.queue_event(event)?;
        }
    }

    pub(super) fn non_loot_event_count(&self) -> usize {
        self.events
            .iter()
            .filter(|event| !server_messages::is_party_loot(event))
            .count()
    }

    pub(super) fn queue_event(&mut self, mut event: SessionEvent) -> Result<(), SessionError> {
        const MAX_QUEUED_LOOT_NOTICES: usize = 32;
        if let SessionEvent::ServerMessage(delta) = &mut event
            && let ServerMessage::PartyLoot(notice) = &mut delta.value
        {
            let mut loot = self
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| server_messages::is_party_loot(event));
            if let Some((oldest, _)) = loot.next()
                && loot.nth(MAX_QUEUED_LOOT_NOTICES - 2).is_some()
                && let SessionEvent::ServerMessage(evicted) = self.events.remove(oldest)
                && let ServerMessage::PartyLoot(evicted) = evicted.value
            {
                notice.carry_evicted_tracker_loss(&evicted);
            }
        } else if self.events.len() >= MAX_QUEUED_EVENTS
            && self.non_loot_event_count() >= MAX_QUEUED_EVENTS
        {
            return Err(SessionError::EventQueueOverflow {
                limit: MAX_QUEUED_EVENTS,
            });
        }
        self.events.push(event);
        Ok(())
    }

    /// Reads one server-sequenced `StateDelta` and checks it names `domain_id`, its registered
    /// `delta_type`, and is based on exactly `applied_revision`. The caller decodes the typed
    /// payload and only then commits the new revision.
    pub(super) async fn read_delta(
        &mut self,
        domain_id: u32,
        delta_type: u32,
        applied_revision: u64,
    ) -> Result<RawDelta, SessionError> {
        loop {
            let (server_sequence, payload) = self
                .read_sequenced("StateDelta", MessageType::StateDelta)
                .await?;
            let delta = decode_state_delta(&payload)?;
            if delta.domain_id != domain_id {
                if !matches!(
                    domain_id,
                    npc_service::STATE_DOMAIN_NPC_CONVERSATION
                        | npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW
                        | player_trade::STATE_DOMAIN_PLAYER_TRADE
                ) {
                    return Err(SessionError::UnexpectedDomain {
                        expected: domain_id,
                        actual: delta.domain_id,
                    });
                }
                let event = self.apply_pushed_delta(server_sequence, &payload).await?;
                self.queue_event(event)?;
                continue;
            }
            let revision = self
                .gated_revisions
                .iter()
                .find(|(id, _)| *id == domain_id)
                .map_or(applied_revision, |(_, revision)| *revision);
            check_delta(&delta, delta_type, revision)?;
            return Ok(RawDelta {
                server_sequence,
                base_revision: delta.base_revision,
                new_revision: delta.new_revision,
                payload: delta.payload.to_vec(),
            });
        }
    }

    /// Reads the next post-admission frame that is not a `LivenessProbe` (each probe is answered
    /// with a `LivenessAck` first). The envelope is validated as post-admission server traffic
    /// and must carry the admitted `connection_generation`.
    pub(super) async fn read_post_admission(
        &mut self,
        label: &'static str,
    ) -> Result<Vec<u8>, SessionError> {
        loop {
            let frame = bounded(self.deadline, label, read_frame(&mut self.stream)).await?;
            self.last_received = tokio::time::Instant::now();
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            self.check_generation(&envelope)?;
            if let Some(command_id) = self.resolve_protocol_control(&envelope).await? {
                return Err(SessionError::MapResynchronized { command_id });
            }
            if envelope.message_type() == MessageType::SnapshotBegin {
                if let Some(changed) = self
                    .replace_snapshot_with_scope_change(envelope.payload())
                    .await?
                {
                    return Err(changed);
                }
                continue;
            }
            if envelope.message_type() != MessageType::LivenessProbe {
                return Ok(frame);
            }
            self.answer_probe(envelope.payload()).await?;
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

#[cfg(test)]
#[path = "session_exchange_tests.rs"]
mod first_write_tests;

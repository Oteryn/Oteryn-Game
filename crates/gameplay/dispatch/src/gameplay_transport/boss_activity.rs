//! Boss lever commands compose authored content, native participants and the
//! shared scope handoff. A client key never supplies an actor, position or grant.
use super::connection::{
    AdmittedSession, CommandFailure, ConnectionIdentifiers,
};
use super::native_activity::{NativeActivityError, NativeActivityOutcome, boss_room_native_ready};
use super::{ComposedFreshAdmission, SecureIdentifiers};
use crate::durability::DurabilityError;
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterRequest, ActivityHandoffOwner, ActivityParticipant,
    ActivityRefusal, ActivityReturnReason,
};
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::{CharacterId, CommandStatus, MovementLocalPosition, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::boss_encounter as wire;

mod staged_room_admission;

pub(super) type BossActivityResult = Result<(CommandStatus, Vec<u8>), CommandFailure>;

pub(super) enum BossCatalogueError {
    Refused(ActivityRefusal),
    Durable(DurabilityError),
}

impl From<ActivityRefusal> for BossCatalogueError {
    fn from(reason: ActivityRefusal) -> Self {
        Self::Refused(reason)
    }
}

impl From<DurabilityError> for BossCatalogueError {
    fn from(error: DurabilityError) -> Self {
        Self::Durable(error)
    }
}

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn boss_activity_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> BossActivityResult {
        self.boss_activity_action(admitted, id, kind, payload, false)
            .await
    }

    pub(super) async fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<(CommandStatus, Vec<u8>)> {
        self.boss_activity_action(admitted, id, wire::COMMAND_TYPE_BOSS_LEVER, payload, true)
            .await
            .ok()
    }

    async fn boss_activity_action(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
        difficulty_start: bool,
    ) -> BossActivityResult {
        let malformed = || Ok((CommandStatus::Rejected, Vec::new()));
        if id == 0
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BOSS_ENCOUNTER_V1)
            || !matches!(
                kind,
                wire::COMMAND_TYPE_BOSS_LEVER
                    | wire::COMMAND_TYPE_BOSS_DEFEATED
                    | wire::COMMAND_TYPE_BOSS_TIMEOUT
            )
        {
            return malformed();
        }
        let Ok(mut intent) = wire::decode_boss_key(payload) else {
            return malformed();
        };
        if let Some(canonical) = super::endgame_entry::canonical_boss_key(&intent.boss_key) {
            intent.boss_key = canonical;
        }
        let outburst = super::outburst_entry::is_outburst(&intent.boss_key);
        if outburst {
            intent.boss_key = "oteryn:boss.outburst".into();
        }
        let primal = super::primal_entry::is_primal(&intent.boss_key);
        if primal {
            intent.boss_key = super::primal_entry::BOSS.into();
        }
        let mut soul_war = super::soul_war_entry::is_soul_war(&intent.boss_key);
        if let Some(canonical) = soul_war {
            intent.boss_key = canonical.into();
        }
        let mut rotten = super::rotten_blood_entry::is_rotten_blood(&intent.boss_key);
        if let Some(canonical) = rotten {
            intent.boss_key = canonical.into();
        }
        // A Soul War or Rotten Blood lever outside its authenticated source
        // room keeps the generic endgame catalogue path.
        if soul_war.is_some() && !self.soul_war_source_qualified(&intent.boss_key).await {
            soul_war = None;
        }
        if rotten.is_some() && !self.rotten_blood_source_qualified(&intent.boss_key).await {
            rotten = None;
        }
        let (Some(actor), Some(fence), Some(_)) = (
            admitted.runtime_actor,
            admitted.item_fence,
            admitted.controller,
        ) else {
            return malformed();
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || actor.runtime_scope() != fence.runtime_scope
        {
            return malformed();
        }
        // Session ingress executes this route only for a newly accepted command;
        // actual replays return its existing cached result before this call.
        self.prune_refused_activity_attempts(
            super::activity_runtime::ActivityRefusalPrune::BeforeCommand {
                session: admitted.game_session_id,
                connection_generation: admitted.continuity.connection_generation,
                command: id,
            },
        )
        .await
        .map_err(|()| {
            CommandFailure::new("prune_refused_attempts", "ActivityRegistryUnavailable")
        })?;
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && let Some(retained) = self
                .retry_native_activity(admitted, id, &intent.boss_key)
                .await
                .map_err(|error| native_activity_failure(id, error))?
        {
            return self.boss_activity_result(id, retained);
        }
        let (origin_pin, source_activation_sequence) = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return malformed();
            }
            (
                ActivityContentPin {
                    coordinate_frame_digest: runtime.content_pin().frame_binding_digest(),
                    map_revision_digest: runtime.map_revision_digest(),
                    server_artifact_digest: runtime.content_pin().server_artifact_digest(),
                },
                runtime.content_pin().activation_sequence(),
            )
        };
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && outburst
            && let Err(reason) = self
                .prepare_outburst_catalogue(admitted, &intent.boss_key)
                .await
        {
            return refusal(id, reason);
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER {
            let prepared = if primal {
                self.prepare_primal_catalogue(admitted).await
            } else if soul_war.is_some() {
                self.prepare_soul_war_catalogue(admitted, &intent.boss_key)
                    .await
            } else if rotten.is_some() {
                self.prepare_rotten_blood_catalogue(admitted, &intent.boss_key)
                    .await
            } else {
                Ok(())
            };
            match prepared {
                Ok(()) => {}
                Err(BossCatalogueError::Refused(reason)) => return refusal(id, reason),
                Err(BossCatalogueError::Durable(error)) => {
                    let reason = match error {
                        // An unknown write outcome still needs reconciliation.
                        DurabilityError::CommitOutcomeUnknown | DurabilityError::RootTaskFailed => {
                            return Err(native_activity_failure(
                                id,
                                NativeActivityError::Durable("catalogue", error),
                            ));
                        }
                        DurabilityError::SessionUseAuthorization(_) => {
                            ActivityRefusal::AuthorityRejected
                        }
                        _ => ActivityRefusal::Retryable,
                    };
                    return traced_refusal(id, "catalogue", reason, format_args!("{error:?}"));
                }
            }
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !primal
            && soul_war.is_none()
            && rotten.is_none()
            && super::endgame_entry::encounter_for_boss_key(&intent.boss_key).is_some()
        {
            match self.endgame_boss_entry(admitted, payload).await {
                Ok(Err(reason)) => return refusal(id, reason.into()),
                Ok(Ok(())) => {}
                Err(error) => return boss_entry_read_refusal("endgame_entry", id, error),
            };
        }
        let owner = ActivityHandoffOwner::new(self.root.clone());
        let read_room = || {
            owner.read_boss_room_with_pin(
                self.character,
                self.holder,
                fence,
                &intent.boss_key,
                origin_pin,
            )
        };
        let room = if kind == wire::COMMAND_TYPE_BOSS_LEVER {
            super::AdmissionRetryBudget::for_command(self.root)
                .retry_preparation(async || read_room().await)
                .await
        } else {
            read_room().await
        };
        let definition = match room {
            Ok(Some(definition)) => definition,
            Ok(None) => return refusal(id, ActivityRefusal::ContentUnavailable),
            Err(error) => return boss_room_read_error(kind, id, error),
        };
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !staged_room_admission::matches_source_policy(&definition)
        {
            return refusal(id, ActivityRefusal::ContentChanged);
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !difficulty_start
            && (oteryn_protocol_oteryn::boss_difficulty::boss_maximum(&definition.boss_key)
                .is_some()
                || oteryn_protocol_oteryn::boss_difficulty::boss_maximum(
                    &definition.boss_creature_key,
                )
                .is_some())
        {
            use oteryn_protocol_oteryn::boss_difficulty as difficulty;
            if !admitted
                .continuity
                .selected_capabilities
                .contains(difficulty::CAPABILITY_BOSS_DIFFICULTY_V1)
            {
                return refusal(id, ActivityRefusal::AuthorityRejected);
            }
            let request = difficulty::encode_request(&difficulty::Request::OpenWithProgress {
                boss_key: intent.boss_key,
            })
            .map_err(|error| CommandFailure::coded("difficulty_request_encoding", error))?;
            let reply = self
                .root
                .boss_difficulty_command(self.character, self.holder, fence, id, &request)
                .await
                .map_err(|error| CommandFailure::coded("difficulty_reply", error))?
                .ok_or_else(|| CommandFailure::new("difficulty_reply", "NoOutcome"))?;
            return Ok((CommandStatus::Accepted, reply));
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !super::endgame_room_policy::matches_source_cooldown(&definition)
        {
            return refusal(id, ActivityRefusal::ContentChanged);
        }
        if kind != wire::COMMAND_TYPE_BOSS_LEVER {
            let Some(scope_owner) = self
                .activity_runtimes
                .get(fence.runtime_scope, fence.scope_ownership_generation.get())
            else {
                return refusal(id, ActivityRefusal::AuthorityRejected);
            };
            if scope_owner.template.as_ref().is_none_or(|template| {
                template.key != definition.room_template_key
                    || template.revision != definition.template_revision
            }) {
                return refusal(id, ActivityRefusal::ContentChanged);
            }
            // These are requests to the deadline/state owner. The writer checks
            // the recorded native defeat or the actual server deadline itself.
            let reason = if kind == wire::COMMAND_TYPE_BOSS_DEFEATED {
                ActivityReturnReason::Defeated
            } else {
                ActivityReturnReason::Timeout
            };
            let result = self
                .return_native_activity(admitted, id, reason)
                .await
                .map_err(|()| {
                    CommandFailure::new("native_handoff_return", "OwnerOutcomeUnavailable")
                })?;
            return self.boss_activity_result(id, result);
        }
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return refusal(id, ActivityRefusal::AuthorityRejected);
        }
        let template_ready = if outburst {
            self.ensure_outburst_definition_runtime(&definition).await
        } else if rotten.is_some() {
            self.ensure_rotten_blood_definition_runtime(&definition)
                .await
        } else if soul_war.is_some() {
            self.ensure_soul_war_definition_runtime(&definition).await
        } else {
            self.ensure_activity_template_runtime(&definition).await
        };
        if let Err(reason) = template_ready {
            return refusal(id, reason);
        }
        let loaded = self
            .activity_runtimes
            .activity_owners()
            .map_err(|()| CommandFailure::new("activity_owners", "ActivityRegistryUnavailable"))?;
        if !loaded.iter().any(|registered| {
            registered.template.as_ref().is_some_and(|template| {
                template.key == definition.room_template_key
                    && template.revision == definition.template_revision
            })
        }) {
            return refusal(id, ActivityRefusal::ContentUnavailable);
        }
        let mut after = None;
        let mut selected = None;
        loop {
            let allocations = match super::AdmissionRetryBudget::for_command(self.root)
                .retry_preparation(async || {
                    owner
                        .ready_allocations(self.character, self.holder, admitted.world_id, after)
                        .await
                })
                .await
            {
                Ok(allocations) => allocations,
                Err(error) => return boss_read_refusal("allocation_read", id, &error),
            };
            for allocation in &allocations {
                let Some(registered) = self
                    .activity_runtimes
                    .get(allocation.scope, allocation.generation.get())
                else {
                    continue;
                };
                if registered.assignment_source_revision != allocation.source_revision
                    || registered.template.as_ref().is_none_or(|template| {
                        template.key != definition.room_template_key
                            || template.revision != definition.template_revision
                    })
                {
                    continue;
                }
                let runtime = registered.runtime.lock().await;
                if runtime.owner_fence().is_ok() && boss_room_native_ready(&runtime, &definition) {
                    drop(runtime);
                    selected = Some((registered, allocation.clone()));
                    break;
                }
            }
            if selected.is_some() || allocations.len() < 15 {
                break;
            }
            let Some(RuntimeScopeRefV1::Instance { instance_id, .. }) =
                allocations.last().map(|allocation| allocation.scope)
            else {
                return Err(CommandFailure::new("allocation_scope", "InvalidScope"));
            };
            if after.is_some_and(|previous| previous >= instance_id) {
                return Err(CommandFailure::new(
                    "allocation_cursor",
                    "NonAdvancingCursor",
                ));
            }
            after = Some(instance_id);
        }
        let Some((destination, allocation)) = selected else {
            return refusal(id, ActivityRefusal::NoCapacity);
        };
        let mut participants = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let census = runtime
                .positioned_actor_census()
                .map_err(|error| CommandFailure::coded("participant_census", error))?;
            let partition = if definition.boss_key == "oteryn:boss.bakragore" {
                let cell = runtime
                    .read_actor_position(actor)
                    .map_err(|error| CommandFailure::coded("bakragore_lever_position", error))?
                    .position();
                let ordinal = definition
                    .lever_positions
                    .iter()
                    .position(|p| (p.x, p.y, p.floor) == (cell.x, cell.y, cell.floor));
                let Some(ordinal) = ordinal else {
                    return refusal(id, ActivityRefusal::Position);
                };
                Some(ordinal / 5)
            } else {
                None
            };
            for (ordinal, lever_cell) in definition.lever_positions.iter().enumerate() {
                if partition.is_some_and(|selected| ordinal / 5 != selected) {
                    continue;
                }

                let mut occupants = census.iter().filter(|(_, position, session)| {
                    let cell = position.position();
                    session.is_some()
                        && (cell.x, cell.y, cell.floor)
                            == (lever_cell.x, lever_cell.y, lever_cell.floor)
                });
                let Some((member_actor, position, Some(session))) = occupants.next() else {
                    continue;
                };
                if occupants.next().is_some() {
                    return refusal(id, ActivityRefusal::Position);
                }
                let Some(member) = self.activity_runtimes.connection(*session) else {
                    return refusal(id, ActivityRefusal::AuthorityRejected);
                };
                let (Some(member_fence), Some(_controller)) =
                    (member.item_fence, member.controller)
                else {
                    return refusal(id, ActivityRefusal::AuthorityRejected);
                };
                if member.runtime_actor != Some(*member_actor)
                    || member_fence.runtime_scope != fence.runtime_scope
                    || member_fence.scope_ownership_generation != fence.scope_ownership_generation
                    || !member
                        .continuity
                        .selected_capabilities
                        .contains(wire::CAPABILITY_BOSS_ENCOUNTER_V1)
                    || !runtime
                        .player_control_facts(*member_actor, *session)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                {
                    return refusal(id, ActivityRefusal::AuthorityRejected);
                }
                let saved = self.placed_record(&runtime, position.position());
                let exit = self.placed_record(
                    &runtime,
                    MovementLocalPosition {
                        x: definition.exit_position.x,
                        y: definition.exit_position.y,
                        floor: definition.exit_position.floor,
                    },
                );
                participants.push(ActivityParticipant {
                    source: member_fence,
                    destination_game_session_id: SecureIdentifiers.game_session_id().ok_or_else(
                        || CommandFailure::new("destination_session_id", "IdentifierUnavailable"),
                    )?,
                    destination_transport: Some(SecureIdentifiers.transport_ref().ok_or_else(
                        || CommandFailure::new("destination_transport", "IdentifierUnavailable"),
                    )?),
                    selected_capabilities: member
                        .continuity
                        .selected_capabilities
                        .as_slice()
                        .to_vec(),
                    source_position: saved.record,
                    source_position_write_sequence: saved.write_sequence,
                    destination_cell: *definition.entry_positions.get(ordinal).ok_or_else(
                        || CommandFailure::new("destination_cell", "MissingDestinationCell"),
                    )?,
                    exit_position: exit.record,
                });
            }
        }
        if !participants
            .iter()
            .any(|participant| participant.source == fence)
        {
            return refusal(id, ActivityRefusal::Position);
        }
        if !(definition.policy.minimum_players..=definition.policy.maximum_players)
            .contains(&participants.len())
        {
            return refusal(id, ActivityRefusal::PartyCount);
        }
        // Crystal 201189f boss_lever.lua:183-218 validates the entire lever
        // roster. Endgame quest gates therefore apply to every participant.
        if super::endgame_entry::encounter_for_boss_key(&intent.boss_key).is_some() {
            for participant in &participants {
                let member = self
                    .activity_runtimes
                    .connection(participant.source.game_session_id)
                    .ok_or_else(|| {
                        CommandFailure::new("participant_connection", "AuthorityRejected")
                    })?;
                let retry = super::AdmissionRetryBudget::for_command(self.root);
                loop {
                    match self.endgame_boss_entry(member, payload).await {
                        Ok(Ok(())) => break,
                        Ok(Err(reason)) => return refusal(id, reason.into()),
                        Err(error) => {
                            if let CharacterProgressionError::Unavailable(cause) = &error
                                && super::transient_preparation(cause)
                            {
                                if retry
                                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                                    .await
                                {
                                    continue;
                                }
                                return boss_read_refusal("participant_entry", id, cause);
                            }
                            return boss_entry_read_refusal("participant_entry", id, error);
                        }
                    }
                }
            }
        }
        let destination_content = {
            let runtime = destination.runtime.lock().await;
            ActivityContentPin {
                coordinate_frame_digest: runtime.content_pin().frame_binding_digest(),
                map_revision_digest: runtime.map_revision_digest(),
                server_artifact_digest: runtime.content_pin().server_artifact_digest(),
            }
        };
        let time_limit_ms = definition.fight_time_limit_ms();
        let request = ActivityEnterRequest {
            handoff_id: *SecureIdentifiers
                .game_session_id()
                .ok_or_else(|| CommandFailure::new("handoff_id", "IdentifierUnavailable"))?
                .as_bytes(),
            command_id: id,
            initiating_character_id: CharacterId::decode(fence.character_id.as_bytes())
                .map_err(|error| CommandFailure::coded("initiating_character_id", error))?,
            source_activation_sequence: Some(source_activation_sequence),
            activity_key: definition.boss_key,
            template_revision: definition.template_revision,
            content_revision: definition.content_revision,
            destination_scope: allocation.scope,
            destination_generation: allocation.generation,
            destination_assignment_source_revision: allocation.source_revision,
            destination_content,
            time_limit_ms,
            participants,
        };
        use sha2::Digest;
        let wire_binding = sha2::Sha256::digest(payload).into();
        self.boss_activity_result(
            id,
            self.enter_native_boss_activity(request, wire_binding)
                .await
                .map_err(|error| native_activity_failure(id, error))?,
        )
    }

    fn boss_activity_result(&self, id: u64, result: NativeActivityOutcome) -> BossActivityResult {
        match result {
            NativeActivityOutcome::Refused(reason) => refusal(id, reason),
            NativeActivityOutcome::Committed(commit) => {
                self.publish_activity_commit(&commit).map_err(|()| {
                    CommandFailure::new(
                        "committed_handoff_publication",
                        "ActivityRegistryUnavailable",
                    )
                })?;
                let reply = wire::BossActivityReply::Accepted {
                    handoff: commit.handoff_id,
                    deadline_unix_ms: commit
                        .deadline_unix_ms
                        .map(u64::try_from)
                        .transpose()
                        .map_err(|error| {
                            CommandFailure::coded("committed_handoff_deadline", error)
                        })?,
                };
                Ok((
                    CommandStatus::Accepted,
                    wire::encode_boss_activity_reply(&reply)
                        .map_err(|error| CommandFailure::coded("accepted_reply_encoding", error))?,
                ))
            }
        }
    }
}

fn native_activity_failure(command_id: u64, error: NativeActivityError) -> CommandFailure {
    let (stage, cause) = error.diagnostic();
    super::operator_event(&format!(
        "event=boss_activity_unavailable stage=native_handoff_{stage} phase=native_handoff_{stage} cause={cause} error={cause} command_id={command_id}"
    ));
    match error {
        NativeActivityError::Stage(stage) => CommandFailure::new(stage, "NativeActivityFailed"),
        NativeActivityError::Durable(stage, error) => CommandFailure::coded(stage, error),
    }
}

fn boss_room_read_error(kind: u32, id: u64, error: DurabilityError) -> BossActivityResult {
    if kind == wire::COMMAND_TYPE_BOSS_LEVER {
        return boss_read_refusal("room_read", id, &error);
    }
    Err(CommandFailure::coded("boss_room_read", error))
}

fn boss_read_refusal(phase: &'static str, id: u64, error: &DurabilityError) -> BossActivityResult {
    traced_refusal(
        id,
        phase,
        ActivityRefusal::Retryable,
        format_args!("{error:?}"),
    )
}

fn boss_entry_read_refusal(
    phase: &'static str,
    id: u64,
    error: CharacterProgressionError,
) -> BossActivityResult {
    let reason = match error {
        CharacterProgressionError::AuthorityRejected => ActivityRefusal::AuthorityRejected,
        _ => ActivityRefusal::Retryable,
    };
    traced_refusal(id, phase, reason, format_args!("{error:?}"))
}

pub(super) fn refusal(id: u64, reason: ActivityRefusal) -> BossActivityResult {
    traced_refusal(id, "command", reason, format_args!("{reason:?}"))
}

fn traced_refusal(
    id: u64,
    phase: &'static str,
    reason: ActivityRefusal,
    cause: std::fmt::Arguments<'_>,
) -> BossActivityResult {
    super::operator_event(&format!(
        "event=boss_activity_refused phase={phase} reason={reason:?} cause={cause} command_id={id}",
    ));
    use wire::BossActivityRefusal as Refusal;
    let reason = match reason {
        ActivityRefusal::InvalidInput => Refusal::InvalidInput,
        ActivityRefusal::AuthorityRejected => Refusal::AuthorityRejected,
        ActivityRefusal::NoCapacity => Refusal::NoCapacity,
        ActivityRefusal::ContentUnavailable => Refusal::ContentUnavailable,
        ActivityRefusal::ContentChanged => Refusal::ContentChanged,
        ActivityRefusal::ReplayConflict => Refusal::ReplayConflict,
        ActivityRefusal::NotDue => Refusal::NotDue,
        ActivityRefusal::AlreadyReturned => Refusal::AlreadyReturned,
        ActivityRefusal::OwnerStillCurrent => Refusal::OwnerStillCurrent,
        ActivityRefusal::PartyCount => Refusal::PartyCount,
        ActivityRefusal::Position => Refusal::Position,
        ActivityRefusal::Level => Refusal::Level,
        ActivityRefusal::Cooldown => Refusal::Cooldown,
        ActivityRefusal::QuestAccess => Refusal::QuestAccess,
        ActivityRefusal::BossChain => Refusal::BossChain,
        ActivityRefusal::Retryable => Refusal::Retryable,
    };
    Ok((
        CommandStatus::Rejected,
        wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(reason))
            .map_err(|error| CommandFailure::coded("refusal_encoding", error))?,
    ))
}

#[path = "boss_activity/source_extra.rs"]
mod source_extra;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_handoff_diagnostic_distinguishes_holder_and_stored_state() {
        for (error, cause) in [
            (DurabilityError::RootUnavailable, "holder_unavailable"),
            (DurabilityError::RootPassDeadlineExceeded, "pass_deadline"),
            (DurabilityError::InvalidStoredState, "invalid_stored_state"),
            (
                DurabilityError::CommitOutcomeUnknown,
                "commit_outcome_unknown",
            ),
        ] {
            let failure = NativeActivityError::Durable("durable_enter", error);
            assert_eq!(failure.diagnostic(), ("durable_enter", cause));
        }
    }

    #[test]
    fn boss_lever_failed_room_read_returns_retryable_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        for error in [
            DurabilityError::RootUnavailable,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::InvalidStoredState,
            DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement),
        ] {
            let (status, payload) = boss_room_read_error(wire::COMMAND_TYPE_BOSS_LEVER, 1, error)
                .map_err(|failure| format!("{failure:?}"))?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_boss_activity_reply(&payload),
                Ok(wire::BossActivityReply::Refused(
                    wire::BossActivityRefusal::Retryable,
                )),
            );
        }
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_DEFEATED,
                1,
                DurabilityError::InvalidStoredState,
            )
            .is_err()
        );
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_DEFEATED,
                1,
                DurabilityError::RootUnavailable,
            )
            .is_err()
        );
        Ok(())
    }
}

//! Boss lever commands compose authored content, native participants and the
//! shared scope handoff. A client key never supplies an actor, position or grant.
use super::connection::{AdmittedSession, ConnectionIdentifiers};
use super::native_activity::{NativeActivityError, NativeActivityOutcome, boss_room_native_ready};
use super::soul_war_entry::SoulWarCatalogueError;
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

#[cfg(test)]
tokio::task_local! {
    pub(super) static PRIMAL_ROOM_LOOKUP: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
}

pub(super) type BossActivityResult = Option<(CommandStatus, Vec<u8>)>;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn boss_activity_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> BossActivityResult {
        self.boss_activity_action(admitted, id, kind, payload, false, None)
            .await
    }

    pub(super) async fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> BossActivityResult {
        self.boss_activity_action(
            admitted,
            id,
            wire::COMMAND_TYPE_BOSS_LEVER,
            payload,
            true,
            None,
        )
        .await
    }

    pub(super) async fn boss_activity_source_lever(
        &self,
        admitted: AdmittedSession,
        id: u64,
        lever: crate::content::LogicalCell,
    ) -> Result<oteryn_protocol_oteryn::world_object::UseDisposition, ()> {
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        let disposition = |(status, _): (CommandStatus, Vec<u8>)| {
            if status == CommandStatus::Accepted {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            }
        };
        // A replay's source actor can already have moved into the destination.
        // Resolve retained identities before consulting fresh physical reach.
        match self.retry_native_activity(admitted, id, HERALD_BOSS).await {
            Ok(Some(retained)) => {
                return self
                    .boss_activity_result(retained, false)
                    .map(disposition)
                    .ok_or(());
            }
            Err(_) => {}
            Ok(None) => {
                let actor = admitted.runtime_actor.ok_or(())?;
                let reachable = {
                    let runtime = self.runtime.lock().await;
                    let at = runtime
                        .read_actor_position(actor)
                        .map_err(|_| ())?
                        .position();
                    herald_lever_in_reach(at, lever)
                };
                if !reachable {
                    return Ok(UseDisposition::TooFar);
                }
                let payload = wire::encode_boss_key(HERALD_BOSS).map_err(|_| ())?;
                if let Some(result) = self
                    .boss_activity_action(
                        admitted,
                        id,
                        wire::COMMAND_TYPE_BOSS_LEVER,
                        &payload,
                        false,
                        Some(lever),
                    )
                    .await
                {
                    return Ok(disposition(result));
                }
            }
        }
        for retry in 0..super::RECONCILE_ATTEMPTS {
            if retry != 0 {
                tokio::time::sleep(super::RECONCILE_BACKOFF).await;
            }
            match self.retry_native_activity(admitted, id, HERALD_BOSS).await {
                Ok(Some(retained)) => {
                    return self
                        .boss_activity_result(retained, false)
                        .map(disposition)
                        .ok_or(());
                }
                Ok(None) => return Err(()),
                Err(_) => {}
            }
        }
        Err(())
    }

    async fn boss_activity_action(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
        difficulty_start: bool,
        herald_lever: Option<crate::content::LogicalCell>,
    ) -> BossActivityResult {
        let malformed = || Some((CommandStatus::Rejected, Vec::new()));
        let detail_selected = kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !difficulty_start
            && oteryn_protocol_oteryn::refusal_detail::command_refusal_detail_selected(
                &admitted.continuity.selected_capabilities.to_vec(),
            );
        let refusal = |reason| activity_refusal(reason, detail_selected);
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
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && (intent.boss_key == HERALD_BOSS) != herald_lever.is_some()
        {
            return refusal(ActivityRefusal::Position);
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
        .ok()
        .or_else(|| activity_unavailable("prune_refused_attempts"))?;
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && let Some(retained) = self
                .retry_native_activity(admitted, id, &intent.boss_key)
                .await
                .map_err(|error| log_native_activity_error(id, error))
                .ok()?
        {
            return self.boss_activity_result(retained, detail_selected);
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
            return refusal(reason);
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && primal
            && let Err(reason) = self.prepare_primal_catalogue(admitted, id).await
        {
            return refusal(reason);
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER && soul_war.is_some() {
            match self
                .prepare_soul_war_catalogue(admitted, &intent.boss_key)
                .await
            {
                Ok(()) => {}
                Err(SoulWarCatalogueError::Refused(reason)) => return refusal(reason),
                Err(SoulWarCatalogueError::Outstanding) => {
                    return activity_unavailable("soul_war_catalogue");
                }
            }
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && rotten.is_some()
            && let Err(reason) = self
                .prepare_rotten_blood_catalogue(admitted, &intent.boss_key)
                .await
        {
            return refusal(reason);
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !primal
            && soul_war.is_none()
            && rotten.is_none()
            && super::endgame_entry::encounter_for_boss_key(&intent.boss_key).is_some()
        {
            match self.endgame_boss_entry(admitted, payload).await {
                Ok(Err(reason)) => {
                    return refusal(reason.into());
                }
                Err(CharacterProgressionError::AuthorityRejected) => {
                    return refusal(ActivityRefusal::AuthorityRejected);
                }
                Ok(Ok(())) => {}
                Err(_) => return activity_unavailable("endgame_entry"),
            };
        }
        let owner = ActivityHandoffOwner::new(self.root.clone());
        #[cfg(test)]
        if primal && let Ok((reached, held)) = PRIMAL_ROOM_LOOKUP.try_with(Clone::clone) {
            reached.notify_one();
            held.notified().await;
        }
        let read_room = || {
            owner.read_boss_room_with_pin(
                self.character,
                self.holder,
                fence,
                &intent.boss_key,
                origin_pin,
            )
        };
        let definition = if kind == wire::COMMAND_TYPE_BOSS_LEVER {
            super::AdmissionRetryBudget::for_command(self.root)
                .retry_preparation(async || read_room().await)
                .await
        } else {
            read_room().await
        };
        #[cfg(test)]
        let definition = if BOSS_ROOM_READ_DEADLINE.try_with(|()| ()).is_ok() {
            Err(DurabilityError::RootPassDeadlineExceeded)
        } else {
            definition
        };
        let definition = match definition {
            Ok(Some(definition)) => definition,
            Ok(None) => return refusal(ActivityRefusal::ContentUnavailable),
            Err(error) => return boss_room_read_error(kind, id, error, detail_selected),
        };
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !staged_room_admission::matches_source_policy(&definition)
        {
            return refusal(ActivityRefusal::ContentChanged);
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
                return refusal(ActivityRefusal::AuthorityRejected);
            }
            let request = difficulty::encode_request(&difficulty::Request::OpenWithProgress {
                boss_key: intent.boss_key,
            })
            .ok()
            .or_else(|| activity_unavailable("difficulty_request_encoding"))?;
            let reply = self
                .root
                .boss_difficulty_command(self.character, self.holder, fence, id, &request)
                .await
                .ok()
                .flatten()
                .or_else(|| activity_unavailable("difficulty_reply"))?;
            return Some((CommandStatus::Accepted, reply));
        }
        if kind == wire::COMMAND_TYPE_BOSS_LEVER
            && !super::endgame_room_policy::matches_source_cooldown(&definition)
        {
            return refusal(ActivityRefusal::ContentChanged);
        }
        if kind != wire::COMMAND_TYPE_BOSS_LEVER {
            let Some(scope_owner) = self
                .activity_runtimes
                .get(fence.runtime_scope, fence.scope_ownership_generation.get())
            else {
                return refusal(ActivityRefusal::AuthorityRejected);
            };
            if scope_owner.template.as_ref().is_none_or(|template| {
                template.key != definition.room_template_key
                    || template.revision != definition.template_revision
            }) {
                return refusal(ActivityRefusal::ContentChanged);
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
                .ok()
                .or_else(|| activity_unavailable("native_handoff_return"))?;
            return self.boss_activity_result(result, detail_selected);
        }
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return refusal(ActivityRefusal::AuthorityRejected);
        }
        let off_herald_pad = |at: MovementLocalPosition| {
            herald_lever.is_some_and(|lever| {
                !herald_lever_in_reach(at, lever)
                    || !definition
                        .lever_positions
                        .iter()
                        .any(|pad| (pad.x, pad.y, pad.floor) == (at.x, at.y, at.floor))
            })
        };
        // A lever used off its pads prepares no room. The owner turn below checks again.
        if herald_lever.is_some() {
            let at = self.runtime.lock().await.read_actor_position(actor).ok()?;
            if off_herald_pad(at.position()) {
                return refusal(ActivityRefusal::Position);
            }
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
            return refusal(reason);
        }
        let loaded = self
            .activity_runtimes
            .activity_owners()
            .ok()
            .or_else(|| activity_unavailable("activity_owners"))?;
        if !loaded.iter().any(|registered| {
            registered.template.as_ref().is_some_and(|template| {
                template.key == definition.room_template_key
                    && template.revision == definition.template_revision
            })
        }) {
            return refusal(ActivityRefusal::ContentUnavailable);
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
                Err(error) => {
                    return boss_read_refusal("allocation_read", id, &error, detail_selected);
                }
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
                return activity_unavailable("allocation_scope");
            };
            if after.is_some_and(|previous| previous >= instance_id) {
                return activity_unavailable("allocation_cursor");
            }
            after = Some(instance_id);
        }
        let Some((destination, allocation)) = selected else {
            return refusal(ActivityRefusal::NoCapacity);
        };
        let mut participants = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let census = runtime
                .positioned_actor_census()
                .ok()
                .or_else(|| activity_unavailable("participant_census"))?;
            if herald_lever.is_some()
                && off_herald_pad(runtime.read_actor_position(actor).ok()?.position())
            {
                return refusal(ActivityRefusal::Position);
            }
            let partition = if definition.boss_key == "oteryn:boss.bakragore" {
                let cell = runtime
                    .read_actor_position(actor)
                    .ok()
                    .or_else(|| activity_unavailable("bakragore_lever_position"))?
                    .position();
                let ordinal = definition
                    .lever_positions
                    .iter()
                    .position(|p| (p.x, p.y, p.floor) == (cell.x, cell.y, cell.floor));
                let Some(ordinal) = ordinal else {
                    return refusal(ActivityRefusal::Position);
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
                    return refusal(ActivityRefusal::Position);
                }
                let Some(member) = self.activity_runtimes.connection(*session) else {
                    return refusal(ActivityRefusal::AuthorityRejected);
                };
                let (Some(member_fence), Some(_controller)) =
                    (member.item_fence, member.controller)
                else {
                    return refusal(ActivityRefusal::AuthorityRejected);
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
                    return refusal(ActivityRefusal::AuthorityRejected);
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
                    destination_game_session_id: SecureIdentifiers
                        .game_session_id()
                        .or_else(|| activity_unavailable("destination_session_id"))?,
                    destination_transport: Some(
                        SecureIdentifiers
                            .transport_ref()
                            .or_else(|| activity_unavailable("destination_transport"))?,
                    ),
                    selected_capabilities: member.continuity.selected_capabilities.to_vec(),
                    source_position: saved.record,
                    source_position_write_sequence: saved.write_sequence,
                    destination_cell: *definition
                        .entry_positions
                        .get(ordinal)
                        .or_else(|| activity_unavailable("destination_cell"))?,
                    exit_position: exit.record,
                });
            }
        }
        if !participants
            .iter()
            .any(|participant| participant.source == fence)
        {
            return refusal(ActivityRefusal::Position);
        }
        if !(definition.policy.minimum_players..=definition.policy.maximum_players)
            .contains(&participants.len())
        {
            return refusal(ActivityRefusal::PartyCount);
        }
        // Crystal 201189f boss_lever.lua:183-218 validates the entire lever
        // roster. Endgame quest gates therefore apply to every participant.
        if super::endgame_entry::encounter_for_boss_key(&intent.boss_key).is_some() {
            for participant in &participants {
                let member = self
                    .activity_runtimes
                    .connection(participant.source.game_session_id)
                    .or_else(|| activity_unavailable("participant_connection"))?;
                let retry = super::AdmissionRetryBudget::for_command(self.root);
                loop {
                    match self.endgame_boss_entry(member, payload).await {
                        Ok(Ok(())) => break,
                        Ok(Err(reason)) => return refusal(reason.into()),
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
                                return boss_read_refusal(
                                    "participant_entry",
                                    id,
                                    cause,
                                    detail_selected,
                                );
                            }
                            super::operator_event(&format!(
                                "event=boss_activity_refused phase=participant_entry error={error:?} command_id={id}",
                            ));
                            return refusal(ActivityRefusal::AuthorityRejected);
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
                .or_else(|| activity_unavailable("handoff_id"))?
                .as_bytes(),
            command_id: id,
            initiating_character_id: CharacterId::decode(fence.character_id.as_bytes())
                .ok()
                .or_else(|| activity_unavailable("initiating_character_id"))?,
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
            self.enter_native_boss_activity(request, wire_binding)
                .await
                .map_err(|error| log_native_activity_error(id, error))
                .ok()?,
            detail_selected,
        )
    }

    fn boss_activity_result(
        &self,
        result: NativeActivityOutcome,
        detail_selected: bool,
    ) -> BossActivityResult {
        match result {
            NativeActivityOutcome::Refused(reason) => activity_refusal(reason, detail_selected),
            NativeActivityOutcome::Committed(commit) => {
                self.publish_activity_commit(&commit)
                    .ok()
                    .or_else(|| activity_unavailable("committed_handoff_publication"))?;
                let reply = wire::BossActivityReply::Accepted {
                    handoff: commit.handoff_id,
                    deadline_unix_ms: commit
                        .deadline_unix_ms
                        .map(u64::try_from)
                        .transpose()
                        .ok()
                        .or_else(|| activity_unavailable("committed_handoff_deadline"))?,
                };
                Some((
                    CommandStatus::Accepted,
                    wire::encode_boss_activity_reply(&reply)
                        .ok()
                        .or_else(|| activity_unavailable("accepted_reply_encoding"))?,
                ))
            }
        }
    }
}

fn log_native_activity_error(command_id: u64, error: NativeActivityError) {
    let (stage, cause) = error.diagnostic();
    super::operator_event(&format!(
        "event=boss_activity_unavailable stage=native_handoff_{stage} phase=native_handoff_{stage} cause={cause} error={cause} command_id={command_id}"
    ));
}

fn activity_unavailable<T>(stage: &str) -> Option<T> {
    super::operator_event(&format!("event=boss_activity_unavailable stage={stage}"));
    None
}

fn boss_room_read_error(
    kind: u32,
    id: u64,
    error: DurabilityError,
    detail_selected: bool,
) -> BossActivityResult {
    if kind == wire::COMMAND_TYPE_BOSS_LEVER {
        super::operator_event(&format!(
            "event=boss_activity_unavailable phase=room_read error={error:?} command_id={id}",
        ));
        if super::transient_preparation(&error) {
            return activity_refusal(ActivityRefusal::Busy, detail_selected);
        }
    }
    activity_unavailable("room_read")
}

/// A transient read refusal is the typed Busy outcome; anything else is unavailable.
fn boss_read_refusal(
    phase: &'static str,
    id: u64,
    error: &DurabilityError,
    detail_selected: bool,
) -> BossActivityResult {
    super::operator_event(&format!(
        "event=boss_activity_unavailable phase={phase} error={error:?} command_id={id}",
    ));
    if super::transient_preparation(error) {
        activity_refusal(ActivityRefusal::Busy, detail_selected)
    } else {
        None
    }
}

fn activity_refusal(reason: ActivityRefusal, detail_selected: bool) -> BossActivityResult {
    use wire::BossActivityRefusal as Refusal;
    let reason = match reason {
        ActivityRefusal::Busy if detail_selected => {
            return Some((CommandStatus::Rejected, wire::COMMAND_BUSY_REFUSAL.to_vec()));
        }
        ActivityRefusal::Busy => Refusal::ContentUnavailable,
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
    };
    Some((
        CommandStatus::Rejected,
        wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(reason))
            .ok()
            .or_else(|| activity_unavailable("refusal_encoding"))?,
    ))
}

#[path = "boss_activity/source_extra.rs"]
mod source_extra;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn native_handoff_diagnostic_distinguishes_holder_and_stored_state() {
        for (error, cause) in [
            (DurabilityError::RootNotReady, "holder_unavailable"),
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
    fn boss_lever_selected_preflight_uses_busy_payload() -> Result<(), Box<dyn std::error::Error>> {
        let (status, payload) = boss_room_read_error(
            wire::COMMAND_TYPE_BOSS_LEVER,
            1,
            DurabilityError::RootPassDeadlineExceeded,
            true,
        )
        .ok_or("boss lever must return a result")?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(payload, wire::COMMAND_BUSY_REFUSAL);
        Ok(())
    }

    #[test]
    fn boss_lever_transient_room_read_returns_typed_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        for error in [
            DurabilityError::RootNotReady,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            let (status, payload) =
                boss_room_read_error(wire::COMMAND_TYPE_BOSS_LEVER, 1, error, false)
                    .ok_or("boss lever must return a result")?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_boss_activity_reply(&payload),
                Ok(wire::BossActivityReply::Refused(
                    wire::BossActivityRefusal::ContentUnavailable,
                )),
            );
        }
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_LEVER,
                1,
                DurabilityError::InvalidStoredState,
                true,
            )
            .is_none()
        );
        assert!(
            boss_room_read_error(
                wire::COMMAND_TYPE_BOSS_DEFEATED,
                1,
                DurabilityError::RootNotReady,
                true,
            )
            .is_none()
        );
        Ok(())
    }

    #[tokio::test]
    async fn boss_lever_dispatch_root_not_ready_returns_exact_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        let read = super::super::within_operation(deadline, async {
            Err::<(), _>(DurabilityError::RootNotReady)
        })
        .await?
        .err()
        .ok_or("boss lever dispatch must preserve the durability error")?;
        let (status, payload) = boss_room_read_error(wire::COMMAND_TYPE_BOSS_LEVER, 1, read, false)
            .ok_or("boss lever dispatch must return a reply")?;

        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(
            wire::decode_boss_activity_reply(&payload),
            Ok(wire::BossActivityReply::Refused(
                wire::BossActivityRefusal::ContentUnavailable,
            )),
        );
        Ok(())
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static BOSS_ROOM_READ_DEADLINE: ();
    pub(super) static PRE_BOSS_PAD_QUALIFICATION: super::logout::RetryBarrier;
}

pub(super) const HERALD_BOSS: &str = "oteryn:boss.herald_of_fire";
fn herald_lever_in_reach(at: MovementLocalPosition, lever: crate::content::LogicalCell) -> bool {
    oteryn_gameplay_items::reach::within_reach(
        (at.x, at.y, i32::from(at.floor)),
        (lever.x, lever.y, lever.z),
    )
}

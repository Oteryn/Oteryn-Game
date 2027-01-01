//! Atomic quest credit for an exact committed monster StepIn.
use super::*;
use crate::durability::character_progression::{
    assert_item_only_fence, assert_runtime_scope_fence,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, MovementPositionSnapshot,
    ScopeOwnershipGeneration,
};
use oteryn_gameplay_entities::carrier::{
    native_translation_events::CommittedMovementOccurrence,
    runtime_actor_source_reservation::{ScopeCreatureReservationProof, source_reservation_seal},
};
use oteryn_gameplay_quests::quest::world_callbacks::{
    Position,
    escort::{EscortRule, rules},
};

#[derive(Debug, Clone, Copy)]
pub struct EscortRecipient {
    pub session: GameSessionId,
    pub character: CharacterId,
    pub lease: u64,
}

#[derive(Debug)]
pub struct EscortStep {
    actors: [ExactActorRef; 1],
    before: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    movement: Option<CommittedMovementOccurrence>,
    content: [u8; 32],
    identity: [u8; 32],
    rule: &'static EscortRule,
    recipients: Vec<EscortRecipient>,
}

fn position(p: MovementLocalPosition) -> Option<Position> {
    Some(Position {
        x: p.x.try_into().ok()?,
        y: p.y.try_into().ok()?,
        floor: i8::try_from(p.floor).ok()?.checked_neg()?,
    })
}

impl EscortStep {
    pub fn prepare(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        before: MovementPositionSnapshot,
        destination: MovementLocalPosition,
        ground: u16,
    ) -> Option<Self> {
        let end = position(destination)?;
        let subject = runtime.companion_snapshot(actor).ok()?;
        if runtime.read_actor_position(actor).ok()? != before
            || before.position() == destination
            || actor.runtime_scope().channel_id().is_none()
            || subject.state.master.is_some()
            || runtime.native_summon_master(actor).is_some()
        {
            return None;
        }
        let rule = rules().ok()?.iter().find(|rule| {
            rule.creature == subject.state.policy.definition_key
                && rule.positions.contains(&end)
                && rule.appearance == ground
        })?;
        let content = runtime.content_pin().server_artifact_digest();
        let mut recipients: Vec<_> = runtime
            .positioned_actor_census()
            .ok()?
            .into_iter()
            .filter_map(|(player, at, session)| {
                let session = session?;
                if at.position() == destination
                    || !rule.contains(end, position(at.position())?)
                    || !runtime.is_current_top_actor(player).ok()?
                {
                    return None;
                }
                let lease = runtime.bound_attacker_lease(player, session).ok()?;
                Some(EscortRecipient {
                    session,
                    character: CharacterId::from_bytes(*lease.character_id().as_bytes()).ok()?,
                    lease: lease.generation(),
                })
            })
            .collect();
        recipients.sort_unstable_by_key(|p| *p.character.as_bytes());
        let identity = Sha256::new()
            .chain_update(b"oteryn:monster-quest-step-reservation:v1")
            .chain_update(actor.placement_identity())
            .chain_update(actor.actor_local_generation().to_be_bytes())
            .chain_update(before.revision().to_be_bytes())
            .chain_update(rule.transition.as_bytes())
            .chain_update(content)
            .finalize()
            .into();
        Some(Self {
            actors: [actor],
            before,
            destination,
            movement: None,
            content,
            identity,
            rule,
            recipients,
        })
    }

    pub fn bind_movement(&mut self, movement: CommittedMovementOccurrence) -> Option<()> {
        if self.movement.is_some()
            || movement.mover() != self.actor()
            || movement.before() != self.before
            || movement.after().position() != self.destination
        {
            return None;
        }
        self.movement = Some(movement);
        Some(())
    }

    pub fn actor(&self) -> ExactActorRef {
        self.actors[0]
    }
    pub fn content(&self) -> [u8; 32] {
        self.content
    }
    pub fn rule(&self) -> &'static EscortRule {
        self.rule
    }
    pub fn destination(&self) -> MovementLocalPosition {
        self.destination
    }
    pub fn observed_us(&self) -> Option<u64> {
        self.movement.map(CommittedMovementOccurrence::observed_us)
    }
    pub fn recipients(&self) -> &[EscortRecipient] {
        &self.recipients
    }
}

impl source_reservation_seal::Sealed for EscortStep {}
impl ScopeCreatureReservationProof for EscortStep {
    fn scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (
            self.actor().runtime_scope(),
            self.actor().scope_generation(),
        )
    }
    fn event_identity(&self) -> [u8; 16] {
        *SourceStepOccurrence::from_binding_digest(self.identity).as_bytes()
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.identity
    }
    fn affected_creatures(&self) -> &[ExactActorRef] {
        &self.actors
    }
    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.content_pin().server_artifact_digest() == self.content
            && runtime.matches_live_creature_identity(self.actor(), self.rule.creature.as_bytes())
            && runtime.native_summon_master(self.actor()).is_none()
            && runtime.read_actor_position(self.actor()).ok()
                == Some(
                    self.movement
                        .map_or(self.before, CommittedMovementOccurrence::after),
                )
            && self.movement.is_none_or(|movement| {
                runtime
                    .committed_movement_occurrence(self.actor())
                    .ok()
                    .flatten()
                    == Some(movement)
            })
    }
}

impl DurabilityRoot {
    pub async fn commit_escort_step(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        step: &EscortStep,
        fences: &[CurrentCharacterGameplayFence],
        catalogue: &QuestStateCatalogue,
    ) -> Result<Vec<GameSessionId>> {
        let (scope, generation) = step.scope();
        permit
            .check_scope(scope)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let movement = step
            .movement
            .ok_or(CharacterProgressionError::AuthorityRejected)?;
        let rule = step.rule;
        let transition = rule
            .transition(catalogue)
            .ok_or(CharacterProgressionError::InvalidInput)?;
        let digest = Sha256::new()
            .chain_update(b"oteryn:monster-quest-step:v1")
            .chain_update(movement.binding())
            .chain_update(step.content)
            .chain_update(&rule.transition)
            .finalize()
            .into();
        let request = QuestTransitionRequest {
            transition_key: rule.transition.clone(),
            cause: QuestCause::MonsterStep(SourceStepOccurrence::from_binding_digest(digest)),
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut context = (step, fences, catalogue, transition);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (step, fences, catalogue, transition) = *context;
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    // A single receipt proves the whole transaction committed. Reconcile
                    // the original cohort before re-evaluating anyone who was skipped.
                    let mut credited = Vec::new();
                    let mut missing = Vec::new();
                    for recipient in &step.recipients {
                        let mut binding = request_binding(recipient.character, &request);
                        let recipient_digest = Sha256::new()
                            .chain_update(binding)
                            .chain_update(recipient.session.as_bytes())
                            .chain_update(recipient.lease.to_be_bytes())
                            .finalize();
                        binding[1..].copy_from_slice(&recipient_digest);
                        lock_receipt_key(&mut tx, recipient.character, &request).await?;
                        if let Some(row) =
                            load_receipt(&mut tx, recipient.character, &request).await?
                        {
                            if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
                                return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                            }
                            credited.push(recipient.session);
                        } else {
                            missing.push((recipient, binding));
                        }
                    }
                    if !credited.is_empty() {
                        return Ok(Ok(credited));
                    }
                    for (recipient, binding) in missing {
                        let Some(fence) = fences.iter().find(|fence| {
                            fence.game_session_id == recipient.session
                                && fence.character_id == recipient.character
                                && fence.character_lease_generation == recipient.lease
                                && fence.runtime_scope == scope
                                && fence.scope_ownership_generation == generation
                        }) else {
                            continue;
                        };
                        let root = match assert_item_only_fence(&mut tx, &fence.item_fence(), &node)
                            .await?
                        {
                            Ok(root) => root,
                            Err(CharacterProgressionError::AuthorityRejected) => continue,
                            Err(error) => return Ok(Err(error)),
                        };
                        if root.content_revision != catalogue.content_revision() {
                            return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                        }
                        if write_recipient(
                            &mut tx,
                            catalogue,
                            rule,
                            transition,
                            &request,
                            recipient.character,
                            root.revision,
                            &binding,
                        )
                        .await?
                        {
                            credited.push(recipient.session);
                        }
                    }
                    if !credited.is_empty() {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(Ok(credited))
                })
            })
            .await?
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the existing quest persistence inputs remain transaction scoped"
)]
async fn write_recipient(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    catalogue: &QuestStateCatalogue,
    rule: &EscortRule,
    transition: &oteryn_gameplay_quests::quest::QuestTransition,
    request: &QuestTransitionRequest,
    character: CharacterId,
    revision: u64,
    binding: &[u8; 33],
) -> StoredResult<bool> {
    let id = character.as_bytes().as_slice();
    let pending_respawn: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)",
    ).bind(id).fetch_one(&mut **tx).await?;
    if pending_respawn {
        return Ok(false);
    }
    let state = sqlx::query(
        "SELECT pinned_content_revision, definition_hash FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(&transition.quest)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(state) = state else { return Ok(false) };
    let hash: [u8; 32] = state
        .try_get::<Vec<u8>, _>("definition_hash")?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let defaults = oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
        catalogue,
        &transition.quest,
        &hash,
    );
    if catalogue.definition_hash(&transition.quest) != Some(hash) && defaults.is_none() {
        return Ok(false);
    }
    let pin: String = state.try_get("pinned_content_revision")?;
    let tracks = [
        rule.stage_track.as_str(),
        transition.effects[0].track.as_str(),
    ];
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key,value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[])
         ORDER BY track_key FOR UPDATE",
    )
    .bind(id)
    .bind(tracks.as_slice())
    .fetch_all(&mut **tx)
    .await?;
    let mut stored: BTreeMap<_, _> = rows.into_iter().collect();
    let present = stored.contains_key(tracks[1]);
    if let Some(defaults) = defaults {
        for key in tracks {
            if let Some(value) = defaults.get(key) {
                stored.entry(key.to_owned()).or_insert(*value);
            }
        }
    }
    // A persisted stage is required. Merely reaching the arrival tile is not admission.
    if stored.get(tracks[0]) != Some(&rule.stage) {
        return Ok(false);
    }
    let changes = match catalogue.evaluate(transition, &stored, 0) {
        Ok(changes) => changes,
        Err(QuestRefusal::StageMismatch | QuestRefusal::OutOfRange) => return Ok(false),
        Err(_) => return Err(DurabilityError::InvalidStoredState),
    };
    if !capacity::tracks_fit(tx, character, &[tracks[1]], usize::from(present)).await? {
        return Err(DurabilityError::InvalidStoredState);
    }
    persist::persist(
        tx,
        persist::QuestWrite {
            character,
            root_revision: revision,
            request,
            transition,
            pin: &pin,
            hash: &hash,
            changes: &changes,
            binding,
            state_exists: true,
        },
    )
    .await?;
    Ok(true)
}

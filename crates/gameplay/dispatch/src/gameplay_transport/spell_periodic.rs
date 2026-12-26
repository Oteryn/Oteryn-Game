//! Actual Channel periodic turns join fenced tile reads to the existing player
//! condition store. A historical field creator is never a current PvP grant.
use super::super::ComposedFreshAdmission;
use super::super::node_metrics::{RuntimeUser, wait_runtime};
use super::{ChannelSpellStates, qualified_protection_zone};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemType};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::StandingTileRead;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState};
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;

fn standing_element(
    read: &StandingTileRead,
    source: &NativeGameplayState,
) -> Option<Option<DotElement>> {
    for item in read.items() {
        let policy = source.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        let record = policy.record();
        let ReferenceItemField::Known(classification) = &record.semantics.classification else {
            return None;
        };
        match classification.item_type {
            ReferenceItemField::Known(ReferenceItemType::MagicField) => {
                return record.attributes.field_condition.as_ref()?.element().ok();
            }
            ReferenceItemField::Known(_) | ReferenceItemField::NotApplicable => {}
            ReferenceItemField::Unknown | ReferenceItemField::Conflict => return None,
        }
    }
    Some(None)
}
/// What one static top Item says about a standing field (COND-1c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StaticItemFact {
    /// The Item has no qualified policy: its field semantics are missing, so Unknown.
    NoPolicy,
    /// A known Item that is not a field.
    Plain,
    /// A known field Item; `None` when its element is not resolvable.
    Field(Option<Option<DotElement>>),
    /// A classification that is not known.
    Unknown,
}
fn fold_static(facts: impl IntoIterator<Item = StaticItemFact>) -> Option<Option<DotElement>> {
    // The first field wins, but every later Item is still checked: one without qualified
    // semantics could be the matching field, so it makes the whole tile Unknown.
    let mut field = Some(None);
    let mut seen_field = false;
    for fact in facts {
        match fact {
            StaticItemFact::NoPolicy | StaticItemFact::Unknown => return None,
            StaticItemFact::Plain => {}
            StaticItemFact::Field(element) => {
                if !seen_field {
                    seen_field = true;
                    field = element;
                }
            }
        }
    }
    field
}
/// The field a bundle tile carries as a static top Item: the bundle's fields are not
/// `game_item_ground_locations` rows. Missing metadata is Unknown, so no damage is consumed.
fn static_element(
    tile: &crate::content::QualifiedSpellTile,
    source: &NativeGameplayState,
) -> Option<Option<DotElement>> {
    fold_static(tile.top_source_ids().iter().map(|id| {
        let Some(policy) = source.item_policy_for_source_id(*id) else {
            return StaticItemFact::NoPolicy;
        };
        let record = policy.record();
        let ReferenceItemField::Known(classification) = &record.semantics.classification else {
            return StaticItemFact::Unknown;
        };
        match classification.item_type {
            ReferenceItemField::Known(ReferenceItemType::MagicField) => StaticItemFact::Field(
                record
                    .attributes
                    .field_condition
                    .as_ref()
                    .and_then(|f| f.element().ok()),
            ),
            ReferenceItemField::Known(_) | ReferenceItemField::NotApplicable => {
                StaticItemFact::Plain
            }
            ReferenceItemField::Unknown | ReferenceItemField::Conflict => StaticItemFact::Unknown,
        }
    }))
}
/// Ground Items and static bundle Items are two sources of the one standing fact: a known field
/// wins, Unknown on either side stays Unknown (no damage consumed).
fn combine_elements(
    dynamic: Option<Option<DotElement>>,
    fixed: Option<Option<DotElement>>,
) -> Option<Option<DotElement>> {
    match (dynamic?, fixed?) {
        (Some(element), _) | (None, Some(element)) => Some(Some(element)),
        (None, None) => Some(None),
    }
}
impl ChannelSpellStates {
    /// A preview is read-only. Creature-origin and self-inflicted damage use
    /// the existing HP, conditions and death owner.
    /// Player/unknown provenance continues through the independent PvP path.
    pub(in crate::gameplay_transport) fn tick_current_creature_field_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        facts: TickFacts,
        native: Option<&NativeGameplayState>,
    ) -> Option<Option<(u64, ActorVitals)>> {
        use oteryn_gameplay_foundation::foundation::condition::{ConditionSourceKind, TickKind};
        let before = self.get(runtime, actor, session)?;
        let preview = crate::spell::actor_conditions::stage_source_owner_cycle(
            before,
            now,
            Some(facts),
            None,
        )
        .ok()??;
        // CONDITIONS-0 §3.5: an agony hit the cycle could not deal (lethal) is a creature hit
        // for this death-capable owner as well.
        let hit = |kind: TickKind| matches!(kind, TickKind::Damage { .. } | TickKind::Agony { .. });
        // Drowning and self-inflicted damage carry no attack authority.
        let environment = |t: &oteryn_gameplay_foundation::foundation::condition::ConditionTick<
            String,
        >| {
            t.provenance.is_unattributed() || t.provenance.is_self_inflicted() || (matches!(t.kind, TickKind::Damage { .. })
                && (crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(
                    &t.provenance,
                ) || crate::gameplay_transport::quest_tool_use::corpse_transform::is_corpse_damage(&t.provenance)
                    || crate::gameplay_transport::encounter_phases::is_curse(&t.provenance)))
        };
        if !preview.combat_ticks.iter().any(|t| {
            hit(t.kind)
                && (t.provenance.source_kind == ConditionSourceKind::Creature || environment(t))
        }) {
            return None;
        }
        if preview.combat_ticks.iter().any(|t| {
            hit(t.kind)
                && !environment(t)
                && (t.provenance.source_kind != ConditionSourceKind::Creature
                    || !t
                        .provenance
                        .source
                        .as_deref()
                        .is_some_and(|s| s.starts_with("creature:")))
        }) {
            return Some(None);
        }
        // Immutable Creature field provenance remains historical after caster
        // retirement, but never survives a foreign/current content generation.
        for tick in &preview.combat_ticks {
            if let Some(key) = tick
                .provenance
                .source
                .as_deref()
                .filter(|key| key.starts_with("creature:field:"))
            {
                let Some(origin)=crate::durability::spell_items_abi::DurableCreatureFieldOrigin::from_condition_source(key) else{return Some(None);};
                if !native.is_some_and(|content| origin.matches_current_content(runtime, content)) {
                    return Some(None);
                }
            }
        }
        // This ID scopes the owner pass only; actual DOT occurrence/provenance
        // is issued by the retained canonical ConditionStore, not this value.
        let mut bytes = actor.placement_identity();
        for (i, b) in now.get().to_be_bytes().iter().enumerate() {
            bytes[i] ^= *b;
        }
        let receipt = self.tick_source_player_conditions(
            runtime,
            actor,
            session,
            oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes),
            facts,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
        );
        Some(receipt.and_then(|r| {
            self.get(runtime, actor, session)
                .map(|s| (r.revision, s.vitals()))
        }))
    }

    /// The sealed read came from the real current DB owner. The caller keeps
    /// runtime/state locked; current physical position/pin are compared again.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    pub fn tick_with_standing_read(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        room: &crate::content::QualifiedNativeEntryRoom,
        source: &NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        read: &StandingTileRead,
    ) -> Option<(u64, ActorVitals)> {
        if read.fence().game_session_id != session
            || read.fence().runtime_scope != runtime.binding().runtime_scope()
            || read.fence().scope_ownership_generation != runtime.binding().scope_generation()
            || read.content_digest() != runtime.content_pin().server_artifact_digest()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|f| f.control_loss.is_none())
        {
            return None;
        }
        let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context()
            || SpellGroundTarget::from_native_owner(room, runtime, snapshot.position())
                .ok()?
                .ne(read.target())
        {
            return None;
        }
        let in_protection_zone = qualified_protection_zone(runtime, cells, actor)?;
        let standing_on_field = if in_protection_zone {
            None
        } else {
            let static_tile = cells
                .spell_tiles()
                .lookup(
                    cells.scope(),
                    crate::content::LogicalCell {
                        x: snapshot.position().x,
                        y: snapshot.position().y,
                        z: i32::from(snapshot.position().floor),
                    },
                )
                .ok();
            let dynamic = standing_element(read, source);
            let fixed = match static_tile {
                Some(tile) => static_element(&tile, source),
                None => Some(None),
            };
            let element = combine_elements(dynamic, fixed);
            let Some(element) = element else {
                // Missing field semantics cannot consume damage. Non-damage
                // ticks depend on the independently qualified PZ, however.
                return self.tick_in_environment(runtime, cells, actor, session, now);
            };
            element
        };
        if let Some(source_result) = self.tick_current_creature_field_damage(
            runtime,
            actor,
            session,
            now,
            TickFacts {
                in_protection_zone,
                standing_on_field,
            },
            Some(source),
        ) {
            return source_result;
        }
        let stamp = runtime.issue_owner_work().ok()?;
        let before = self.get(runtime, actor, session)?;
        let prepared_result = crate::spell::periodic_execution::stage_player_periodic_turn(
            runtime,
            before,
            actor,
            session,
            stamp,
            now,
            TickFacts {
                in_protection_zone,
                standing_on_field,
            },
            // Player fields use the fenced transaction below. Other player
            // conditions still need their own current PvP authorization here;
            // a source receipt/session string cannot grant it.
            |_| false,
        );
        let prepared = match prepared_result {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return None,
            Err(_) => {
                // An unknown PvP grant leaves DOT pending; independently
                // qualified expiry, Serene and regeneration may still commit.
                let cycle =
                    crate::spell::actor_conditions::stage_source_owner_cycle_without_damage(
                        before,
                        now,
                        TickFacts {
                            in_protection_zone,
                            standing_on_field,
                        },
                        None,
                    )
                    .ok()??;
                if !cycle.combat_ticks.is_empty() {
                    return None;
                }
                let state = self.get_mut(runtime, actor, session)?;
                *state = cycle.next;
                return cycle
                    .publish_vitals
                    .then(|| (state.revision(), state.vitals()));
            }
        };
        if !runtime.owner_fence().ok()?.accepts_stamp(prepared.stamp())
            || prepared.actor() != actor
            || prepared.session() != session
            || self.get(runtime, actor, session)? != prepared.predecessor()
        {
            return None;
        }
        let (next, publish) = prepared.into_successor();
        let state = self.get_mut(runtime, actor, session)?;
        let before = std::mem::replace(state, next);
        let state = self.get(runtime, actor, session)?;
        self.committed_cooldowns(runtime, actor, session, &before, state, None);
        publish.then(|| (state.revision(), state.vitals()))
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn run_condition_damage_cycle(
        &self,
        stop: &oteryn_foundation::CancellationToken,
    ) {
        use std::time::Duration;
        use tokio::time::Instant;

        const DISCOVERY: Duration = Duration::from_millis(20);
        loop {
            let mut wake = Instant::now() + DISCOVERY;
            let mut ready = Vec::new();
            if let (Ok(runtime), Ok(states)) =
                (self.runtime.try_lock(), self.states.spell_states.try_lock())
            {
                if runtime.owner_fence().is_err() {
                    return;
                }
                let now = self.owner_now().get();
                let still = self.stands_still();
                for (actor, session, state) in &states.actors {
                    let Some(due) = state.owned_conditions().next_damage_tick_at() else {
                        continue;
                    };
                    if still
                        || states.is_dead(*actor)
                        || states.has_pending_spell_commit(*actor, *session)
                        || runtime.house_actor_state(*actor, *session).is_ok()
                        || !runtime
                            .player_control_facts(*actor, *session)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                    {
                        continue;
                    }
                    if due <= now {
                        ready.push((due, *actor, *session));
                    } else {
                        wake = wake.min(Instant::now() + Duration::from_micros(due - now));
                    }
                }
            }
            ready.sort_unstable_by_key(|(due, _, _)| *due);
            for (_, actor, session) in ready {
                tokio::select! {
                    () = stop.cancelled() => return,
                    _ = self.tick_spell_periodic(actor, session) => {}
                }
            }
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep_until(wake.max(Instant::now() + Duration::from_millis(1))) => {}
            }
        }
    }

    pub(in crate::gameplay_transport) async fn tick_spell_periodic(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        self.tick_spell_periodic_with_clock(actor, session, || self.owner_now())
            .await
    }

    // Tests can drive the same owner at an exact condition deadline.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn tick_spell_periodic_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        self.tick_spell_periodic_with_clock(actor, session, || now)
            .await
    }

    async fn tick_spell_periodic_with_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl FnOnce() -> oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        let deadline = crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        crate::gameplay_transport::within_operation(
            deadline,
            self.tick_spell_periodic_until(actor, session, clock),
        )
        .await
        .ok()?
    }

    async fn tick_spell_periodic_until(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl FnOnce() -> oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        match self.drain_step_publication(actor, session).await {
            Ok(_) => {}
            // Periodic ticks are opportunistic: the pending STEP keeps its phase and
            // its own command retries it through the FIFO; this tick is skipped.
            Err(
                crate::gameplay_transport::paced_movement::StepDrainError::HolderBusy(_)
                | crate::gameplay_transport::paced_movement::StepDrainError::Unavailable,
            ) => return None,
        }
        let cake_deadline = self.cake_regeneration_deadline();
        let seasonal_deadline = self.seasonal_regeneration_deadline();
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.optional_spell_lane_permit().await?;
        let wait = wait_runtime(RuntimeUser::Conditions);
        let mut runtime = wait.held(self.runtime.lock().await);
        let mut states = self.states.spell_states.lock().await;
        // The paid lever reserves these actors until the encounter owner publishes.
        if self.source_boss_publishing(session) || states.has_pending_spell_commit(actor, session) {
            return None;
        }
        // Keep the condition timestamp and remaining world window on the same turn.
        let now = clock();
        states
            .get_mut(&runtime, actor, session)?
            .expire_owner_premium(now.get())
            .ok()?;
        if (cake_deadline.is_some() || seasonal_deadline.is_some())
            && runtime.owner_fence().is_ok()
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            let state = states.get_mut(&runtime, actor, session)?;
            let content = runtime.content_pin().server_artifact_digest();
            if let Some(deadline) = cake_deadline {
                let _ = crate::gameplay_transport::cake_event::apply_world_cake_regeneration(
                    state,
                    deadline,
                    now.get(),
                    content,
                    session,
                );
            }
            if let Some((deadline, percent)) = seasonal_deadline {
                let _ = crate::gameplay_transport::cake_event::apply_world_regeneration(
                    state,
                    deadline,
                    now.get(),
                    content,
                    session,
                    Some(percent),
                );
            }
        }
        if let Ok(position) = runtime.read_actor_position(actor) {
            states
                .get_mut(&runtime, actor, session)?
                .poll_divine_empowerment(actor, position.position(), now.get());
        }
        let state = states.get(&runtime, actor, session)?;
        if !crate::spell::actor_conditions::has_periodic_damage(state) {
            return states.tick_in_environment(
                &mut runtime,
                self.movement_cells(),
                actor,
                session,
                now,
            );
        }
        // COND-1c: a bundle World has no fixture qualified room; its periodic player damage
        // reads the same bundle view as combat (BUNDLE-COMBAT-ENABLE-1).
        let room = self.rooms().gate_periodic_damage()?;
        let source = self.active_generation?.native_gameplay()?;
        let position = runtime.borrow_movement_position().read(actor).ok()?;
        let target =
            SpellGroundTarget::from_native_owner(room, &runtime, position.position()).ok()?;
        let content_digest = runtime.content_pin().server_artifact_digest();
        let scope = runtime.binding().runtime_scope();
        let scope_generation = runtime.binding().scope_generation();
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        let connection_generation = states.cooldown_transport_generation(actor, session);
        let before = state.clone();
        let lane = permit.read_fence();
        drop((states, runtime, permit));
        let current = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await
            .ok()?
            .0;
        if current.session_state() != GameSessionState::Active {
            return None;
        }
        let fence = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *current.commit().character_id().as_bytes(),
            )
            .ok()?,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
        };
        if fence.runtime_scope != scope
            || fence.scope_ownership_generation != scope_generation
            || fence.character_lease_generation != lease.generation()
            || fence.character_id.as_bytes() != lease.character_id().as_bytes()
            || fence.connection_generation.get() != connection_generation
        {
            return None;
        }
        let still_current = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| {
            runtime.binding().runtime_scope() == scope
                && runtime.binding().scope_generation() == scope_generation
                && runtime.content_pin().server_artifact_digest() == content_digest
                && runtime.bound_attacker_lease(actor, session) == Ok(lease)
                && runtime.read_actor_position(actor) == Ok(position)
                && states.current_cooldown_transport(actor, session, connection_generation)
                && states.get(runtime, actor, session) == Some(&before)
                && !states.has_pending_spell_commit(actor, session)
                && !self.source_boss_publishing(session)
        };
        if before
            .owned_conditions()
            .instances()
            .iter()
            .any(|instance| {
                instance.provenance().lineage.is_some()
                    && (crate::gameplay_transport::pvp_live::is_poison_arrow(instance.provenance())
                        || instance
                            .provenance()
                            .source
                            .as_deref()
                            .is_some_and(|source| source.starts_with("player:field:")))
            })
        {
            return self
                .tick_player_fields(actor, session, now, fence, target, lane, before, position)
                .await;
        }
        let permit = self.spell_lane.try_resume_read(&lane)?;
        let read = self
            .root
            .read_standing_player_tile(
                &permit,
                self.character,
                self.holder,
                fence,
                content_digest,
                target,
            )
            .await;
        let mut runtime = self.runtime.try_lock().ok()?;
        let mut states = self.states.spell_states.try_lock().ok()?;
        if !still_current(&runtime, &states) {
            return None;
        }
        let Ok(read) = read else {
            return states.tick_in_environment(
                &mut runtime,
                self.movement_cells(),
                actor,
                session,
                now,
            );
        };
        states.tick_with_standing_read(
            &mut runtime,
            self.movement_cells(),
            room,
            source,
            actor,
            session,
            now,
            &read,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "captured position, session and condition predecessors are independent"
    )]
    async fn tick_player_fields(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        fence: CurrentCharacterItemFence,
        target: SpellGroundTarget,
        lane: crate::durability::spell_owner_commit::SpellLaneReadFence,
        before: crate::spell::cast::PlayerSpellState,
        origin: crate::foundation::MovementPositionSnapshot,
    ) -> Option<(u64, ActorVitals)> {
        use crate::durability::{DurabilityError, spell_item_transaction as storage};
        let source = self.active_generation?.native_gameplay()?;
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                None
            }
        })?;
        let mut context = (self, &target, &lane, &before);
        pass.run_with_context(&mut context, |holder, deadline, context| {
            Box::pin(async move {
                let (owner, target, lane, before) = context;
                let mut tx = storage::begin_field_owner_transaction(holder, deadline).await?;
                let permit = owner
                    .spell_lane
                    .try_resume_read(lane)
                    .ok_or(DurabilityError::Unavailable)?;
                let read = storage::read_standing_player_tile_in_transaction(
                    &mut tx,
                    &permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    source.source_digest(),
                    target,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let position = origin.position();
                let (cycle, captured) = {
                    let mut runtime = owner
                        .runtime
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner
                        .door
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if runtime.read_actor_position(actor) != Ok(origin)
                        || states.get(&runtime, actor, session) != Some(*before)
                        || !states.current_cooldown_transport(
                            actor,
                            session,
                            fence.connection_generation.get(),
                        )
                        || states.has_pending_spell_commit(actor, session)
                        || owner.source_boss_publishing(session)
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let pz = qualified_protection_zone(&mut runtime, owner.movement_cells(), actor)
                        .ok_or(DurabilityError::Unavailable)?;
                    let static_tile = owner
                        .movement_cells()
                        .spell_tiles()
                        .lookup(
                            owner.movement_cells().scope(),
                            crate::content::LogicalCell {
                                x: position.x,
                                y: position.y,
                                z: i32::from(position.floor),
                            },
                        )
                        .ok();
                    let standing = if pz {
                        None
                    } else {
                        combine_elements(
                            standing_element(&read, source),
                            static_tile.map_or(Some(None), |tile| static_element(&tile, source)),
                        )
                        .ok_or(DurabilityError::Unavailable)?
                    };
                    let Some(cycle) = crate::spell::actor_conditions::stage_source_owner_cycle(
                        before,
                        now,
                        Some(TickFacts {
                            in_protection_zone: pz,
                            standing_on_field: standing,
                        }),
                        None,
                    )
                    .map_err(|_| DurabilityError::Unavailable)?
                    else {
                        return Ok(None);
                    };
                    let captured = super::player_field::PlayerFieldTickFacts::capture(
                        owner,
                        &runtime,
                        &states,
                        &objects,
                        actor,
                        session,
                        position,
                        now.get(),
                        before,
                        &cycle.combat_ticks,
                    )?;
                    (cycle, captured)
                };
                let write = read
                    .authorize_write(&mut tx, &permit, owner.root)
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                let pending = owner
                    .stage_player_field_ticks(
                        &mut tx,
                        &captured,
                        &write,
                        actor,
                        session,
                        position,
                        now.get(),
                        false,
                        (*before).clone(),
                        cycle.next,
                        cycle.combat_ticks,
                    )
                    .await?;
                let mut receipt = {
                    let runtime = owner
                        .runtime
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let mut states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner
                        .door
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if !captured.matches_current(&runtime, &states, &objects, &pending) {
                        return Err(DurabilityError::Unavailable);
                    }
                    pending.reserve_install(&mut states)?;
                    permit.detach_receipt(pending, super::player_field::park)
                };
                #[cfg(test)]
                if super::super::field_removal::faults::take(
                    super::super::field_removal::faults::PLAYER,
                    false,
                ) {
                    tx.into_inner().rollback().await?;
                    return Err(DurabilityError::Unavailable);
                }
                receipt.commit(tx.into_inner(), deadline).await?;
                #[cfg(test)]
                if super::super::field_removal::faults::take(
                    super::super::field_removal::faults::PLAYER,
                    true,
                ) {
                    return Err(DurabilityError::Unavailable);
                }
                let (mut permit, pending) =
                    receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                let window = permit.open_commit_window(pending, super::player_field::park);
                let mut runtime = owner
                    .runtime
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                let mut states = owner
                    .states
                    .spell_states
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                if !window.attempt().matches_current(&runtime, &states) {
                    return Err(DurabilityError::Unavailable);
                }
                window.install().install(&mut runtime, &mut states);
                Ok(states
                    .get(&runtime, actor, session)
                    .map(|state| (state.revision(), state.vitals())))
            })
        })
        .await
        .ok()
        .flatten()
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod standing_fact_tests {
    use super::*;
    #[test]
    fn static_bundle_field_is_not_lost_and_unknown_stays_unknown() {
        let fire = Some(Some(DotElement::Fire));
        assert_eq!(combine_elements(Some(None), fire), fire);
        assert_eq!(combine_elements(fire, Some(None)), fire);
        assert_eq!(combine_elements(Some(None), Some(None)), Some(None));
        assert_eq!(combine_elements(None, fire), None);
        assert_eq!(combine_elements(fire, None), None);
    }
    #[test]
    fn an_unprofiled_static_item_is_unknown_not_a_known_non_field() {
        use StaticItemFact::*;
        assert_eq!(fold_static([Plain, NoPolicy]), None);
        assert_eq!(
            fold_static([NoPolicy, Field(Some(Some(DotElement::Fire)))]),
            None
        );
        assert_eq!(fold_static([Plain, Unknown]), None);
        assert_eq!(fold_static([Plain, Plain]), Some(None));
        assert_eq!(
            fold_static([Plain, Field(Some(Some(DotElement::Fire)))]),
            Some(Some(DotElement::Fire))
        );
        assert_eq!(fold_static([Field(None)]), None);
        let fire = Field(Some(Some(DotElement::Fire)));
        assert_eq!(fold_static([fire, NoPolicy]), None);
        assert_eq!(fold_static([fire, Unknown]), None);
        assert_eq!(fold_static([fire, Plain]), Some(Some(DotElement::Fire)));
        assert_eq!(
            fold_static([fire, Field(Some(Some(DotElement::Energy)))]),
            Some(Some(DotElement::Fire))
        );
    }
}

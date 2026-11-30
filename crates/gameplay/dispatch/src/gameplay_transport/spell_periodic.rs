//! Actual Channel periodic turns join fenced tile reads to the existing player
//! condition store. A historical field creator is never a current PvP grant.
use super::super::{ComposedFreshAdmission, corpse_transform_cycle::TimedWorkDeferral};
use super::{ChannelSpellStates, qualified_protection_zone};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemType};
use crate::durability::DurabilityError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::StandingTileRead;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use std::time::Duration;
use tokio::time::Instant;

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
    /// A preview is read-only. Canonical Creature-origin damage is consumed by
    /// the existing HP/conditions/death owner, including after its creator dies.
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
        // PAR-M10: environment drown damage has no source actor and no PvP legality; this
        // death-capable owner deals it like Creature-origin damage.
        let environment = |t: &oteryn_gameplay_foundation::foundation::condition::ConditionTick<
            String,
        >| {
            t.provenance.is_unattributed() || (matches!(t.kind, TickKind::Damage { .. })
                && crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(
                    &t.provenance,
                ))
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
        self.committed_cooldowns(runtime, actor, session, &before, state);
        publish.then(|| (state.revision(), state.vitals()))
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn run_condition_damage_cycle(
        &self,
        stop: &CancellationToken,
    ) {
        // New effects can be installed between scans. Once a deadline is known,
        // sleep to that time even when the connection's refresh is still pending.
        const DISCOVER: Duration = Duration::from_millis(20);
        loop {
            let mut next = Vec::new();
            if let (Ok(runtime), Ok(states)) =
                (self.runtime.try_lock(), self.states.spell_states.try_lock())
            {
                if runtime.owner_fence().is_err() {
                    return;
                }
                next.extend(states.actors.iter().filter_map(|(actor, session, state)| {
                    let due = state.owned_conditions().next_damage_tick_at()?;
                    if states.is_dead(*actor)
                        || states.has_pending_spell_commit(*actor, *session)
                        || runtime.house_actor_state(*actor, *session).is_ok()
                        || !runtime
                            .player_control_facts(*actor, *session)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                    {
                        return None;
                    }
                    Some((due, *actor, *session))
                }));
            }
            let mut wake = Instant::now() + DISCOVER;
            for (due, actor, session) in next {
                if stop.is_cancelled() {
                    return;
                }
                let now = self.owner_now().get();
                if due > now {
                    wake = wake.min(Instant::now() + Duration::from_micros(due - now));
                    continue;
                }
                if !self
                    .process_due_condition_damage(actor, session, stop)
                    .await
                {
                    return;
                }
            }
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep_until(wake) => {}
            }
        }
    }

    async fn process_due_condition_damage(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: &CancellationToken,
    ) -> bool {
        const TICK: Duration = Duration::from_millis(50);
        let mut waiter = None;
        let mut _demand = None;
        let mut retry = 0_u64;
        loop {
            // The same FIFO holder handoff as a due corpse stage. Eligibility
            // is checked fresh after each return.
            let Err(deferral) = self
                .tick_spell_damage(actor, session, || self.owner_now(), true)
                .await
            else {
                return true;
            };
            super::super::operator_event(&format!(
                "event=periodic_condition_deferred reason={} retry={retry}",
                deferral.reason(),
            ));
            if deferral != TimedWorkDeferral::Holder {
                return true;
            }
            retry = retry.saturating_add(1);
            if waiter.is_none() {
                waiter = self.root.holder_waiter();
                _demand = self.root.foreground_demand().ok();
            }
            let now = Instant::now();
            tokio::select! {
                () = stop.cancelled() => return false,
                ready = self.root.wait_holder_turn(now, now + TICK) => {
                    if !ready {
                        return true;
                    }
                }
            }
        }
    }

    pub(in crate::gameplay_transport) async fn tick_spell_periodic(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        self.tick_spell_periodic_with_clock(actor, session, || self.owner_now(), false)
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
        self.tick_spell_periodic_with_clock(actor, session, || now, true)
            .await
    }

    async fn tick_spell_periodic_with_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl Fn() -> oteryn_simulation_determinism::SemanticTimeMicros,
        apply_damage: bool,
    ) -> Option<(u64, ActorVitals)> {
        let cake_deadline = self.cake_regeneration_deadline();
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.spell_lane_permit().await?;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if states.has_pending_spell_commit(actor, session) {
            return None;
        }
        // Keep the condition timestamp and remaining world window on the same turn.
        let now = clock();
        states
            .get_mut(&runtime, actor, session)?
            .expire_owner_premium(now.get())
            .ok()?;
        if let Some(deadline) = cake_deadline
            && runtime.owner_fence().is_ok()
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            let state = states.get_mut(&runtime, actor, session)?;
            let _ = crate::gameplay_transport::cake_event::apply_world_cake_regeneration(
                state,
                deadline,
                now.get(),
                runtime.content_pin().server_artifact_digest(),
                session,
            );
        }
        if states
            .get(&runtime, actor, session)?
            .equipped_offence()
            .helmet_tier
            != 0
        {
            let in_pz = qualified_protection_zone(&mut runtime, self.movement_cells(), actor);
            let pve_in_fight = self
                .states
                .attack
                .lock()
                .await
                .in_fight_until(actor, session, now)
                .is_some();
            let _ = states.tick_helmet_momentum(&runtime, actor, session, now, in_pz, pve_in_fight);
        }
        let state = states.get(&runtime, actor, session)?;
        if !apply_damage || !crate::spell::actor_conditions::has_periodic_damage(state) {
            #[cfg(feature = "qualification-cast-evidence")]
            let before = (
                state.vitals(),
                state
                    .owned_conditions()
                    .active_at(
                        oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration,
                        now.get(),
                    )
                    .is_some(),
            );
            let update = states.tick_in_environment(
                &mut runtime,
                self.movement_cells(),
                actor,
                session,
                now,
            );
            #[cfg(feature = "qualification-cast-evidence")]
            if let Some((_, vitals)) = &update
                && (vitals.mana != before.0.mana || vitals.health != before.0.health)
            {
                let session = u128::from_be_bytes(*session.as_bytes());
                eprintln!(
                    "SEAM_EVIDENCE c17b_periodic_mana session={session:032x} now_us={} food={} mana_before={} mana_after={} health_before={} health_after={}",
                    now.get(),
                    before.1,
                    before.0.mana,
                    vitals.mana,
                    before.0.health,
                    vitals.health
                );
            }
            return update;
        }
        drop(states);
        drop(runtime);
        drop(permit);
        self.tick_spell_damage(actor, session, clock, false)
            .await
            .ok()
            .flatten()
    }

    async fn tick_spell_damage(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl Fn() -> oteryn_simulation_determinism::SemanticTimeMicros,
        scheduled: bool,
    ) -> Result<Option<(u64, ActorVitals)>, TimedWorkDeferral> {
        // This lookup only observes the session. Take no runtime or lane guard
        // until the actual fenced tile read and damage application can use it.
        let current = self
            .root
            .with_periodic_lock_budget(
                FreshAdmissionStore::from_root(self.root.clone()).current_session_at(session),
            )
            .await?
            .0;
        if current.session_state() != GameSessionState::Active {
            return Ok(None);
        }
        let Some(fence) = super::super::item_fence_of(current) else {
            return Ok(None);
        };
        let (mut permit, mut runtime, mut states) = if scheduled {
            let permit = self.try_timed_spell_lane()?;
            let runtime = self
                .runtime
                .try_lock()
                .map_err(|_| TimedWorkDeferral::Other("runtime_busy"))?;
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| TimedWorkDeferral::Other("spell_state_busy"))?;
            self.assert_timed_spell_state(&states)?;
            (permit, runtime, states)
        } else {
            let Some(permit) = self.spell_lane_permit().await else {
                return Ok(None);
            };
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            (permit, runtime, states)
        };
        let Some(state) = states.get(&runtime, actor, session) else {
            return Ok(None);
        };
        if runtime.owner_fence().is_err()
            || (scheduled && runtime.house_actor_state(actor, session).is_ok())
            || states.has_pending_spell_commit(actor, session)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Ok(None);
        }
        let now = clock();
        if scheduled
            && !state
                .owned_conditions()
                .next_damage_tick_at()
                .is_some_and(|due| due <= now.get())
        {
            return Ok(None);
        }
        // COND-1c: use the actual bundle view for current static/dynamic
        // standing-field facts, including ticks from a departed creature.
        let Some(room) = self.rooms().gate_periodic_damage() else {
            return Ok(None);
        };
        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        if scheduled {
            self.assert_timed_source_map(&runtime, &states, source)?;
        }
        let Ok(position) = runtime.borrow_movement_position().read(actor) else {
            return Ok(None);
        };
        let Ok(target) = SpellGroundTarget::from_native_owner(room, &runtime, position.position())
        else {
            return Ok(None);
        };
        let content_digest = runtime.content_pin().server_artifact_digest();
        if state.owned_conditions().instances().iter().any(|instance| {
            instance.provenance().lineage.is_some()
                && (crate::gameplay_transport::pvp_live::is_poison_arrow(instance.provenance())
                    || instance
                        .provenance()
                        .source
                        .as_deref()
                        .is_some_and(|source| source.starts_with("player:field:")))
        }) {
            return self
                .root
                .with_periodic_lock_budget(self.tick_player_fields(
                    &mut permit,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    now,
                    fence,
                    target,
                    scheduled,
                ))
                .await
                .map_err(TimedWorkDeferral::from);
        }
        let read = match self
            .root
            .with_periodic_lock_budget(self.root.read_standing_player_tile(
                &permit,
                self.character,
                self.holder,
                fence,
                content_digest,
                target,
            ))
            .await
        {
            Ok(read) => read,
            Err(error) if scheduled => return Err(TimedWorkDeferral::from(error)),
            Err(_) => {
                return Ok(states.tick_in_environment(
                    &mut runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    now,
                ));
            }
        };
        // Compare the full position/context and every generation again before
        // consuming ticks. Session and tile proofs are still enforced in SQL.
        if runtime.borrow_movement_position().read(actor).ok() != Some(position) {
            return Ok(None);
        }
        Ok(states.tick_with_standing_read(
            &mut runtime,
            self.movement_cells(),
            room,
            source,
            actor,
            session,
            clock(),
            &read,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn tick_player_fields(
        &self,
        permit: &mut crate::durability::spell_owner_commit::SpellLanePermit,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        fence: CurrentCharacterItemFence,
        target: SpellGroundTarget,
        scheduled: bool,
    ) -> Result<Option<(u64, ActorVitals)>, DurabilityError> {
        let source = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(DurabilityError::Unavailable)?;
        let pass = self.root.try_issue_semantic_pass()?;
        let mut context = (self, runtime, states, permit);
        pass.run_with_context(&mut context,|holder,deadline,context|Box::pin(async move {
            let (owner,runtime,states,permit)=context;
            let mut tx=crate::durability::spell_item_transaction::begin_field_owner_transaction(holder,deadline).await?;
            let read=crate::durability::spell_item_transaction::read_standing_player_tile_in_transaction(&mut tx,permit,owner.root,owner.character,owner.holder,&fence,source.source_digest(),&target).await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let now = if scheduled { owner.owner_now() } else { now };
            let position=runtime.read_actor_position(actor).map_err(|_|crate::durability::DurabilityError::Unavailable)?.position();
            let pz=qualified_protection_zone(runtime,owner.movement_cells(),actor).ok_or(crate::durability::DurabilityError::Unavailable)?;
            let static_tile=owner.movement_cells().spell_tiles().lookup(owner.movement_cells().scope(),crate::content::LogicalCell{x:position.x,y:position.y,z:i32::from(position.floor)}).ok();
            let standing=if pz {None} else {combine_elements(standing_element(&read,source),static_tile.map_or(Some(None),|tile|static_element(&tile,source))).ok_or(crate::durability::DurabilityError::Unavailable)?};
            let before=states.get(runtime,actor,session).ok_or(crate::durability::DurabilityError::Unavailable)?.clone();
            let cycle=crate::spell::actor_conditions::stage_source_owner_cycle(&before,now,Some(TickFacts{in_protection_zone:pz,standing_on_field:standing}),None).map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let Some(cycle)=cycle else {return Ok(None)};
            let pending=owner.stage_player_field_ticks(&mut tx,permit,runtime,states,&read,actor,session,position,now.get(),false,before,cycle.next,cycle.combat_ticks).await?;
            let mut window=permit.open_commit_window(pending,super::player_field::park);
            #[cfg(test)]
            if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,false) {
                window.mark_already_committed();tx.into_inner().rollback().await?;return Err(crate::durability::DurabilityError::Unavailable);
            }
            crate::durability::pvp_live::commit_live_pvp_transaction(tx.into_inner(),deadline,&mut window).await?;
            #[cfg(test)]
            if super::super::field_removal::faults::take(super::super::field_removal::faults::PLAYER,true) {return Err(crate::durability::DurabilityError::Unavailable);}
            if !window.attempt().matches_current(runtime,states) {return Err(crate::durability::DurabilityError::Unavailable)}
            window.install().install(runtime,states);
            Ok(states.get(runtime,actor,session).map(|state|(state.revision(),state.vitals())))
        })).await
    }
}

#[cfg(test)]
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

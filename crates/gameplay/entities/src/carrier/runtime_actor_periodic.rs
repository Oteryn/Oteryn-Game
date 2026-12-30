//! Actual condition-store ticks use an owner-input origin, never a player command.
//! The world owner supplies independently qualified standing/PZ facts in this
//! uninterrupted turn. No detached tick or caller damage number is accepted.
type CurrentPlayerPeriodicSource<'a> =
    dyn FnMut(&ChannelRuntimeV1, ExactActorRef, u64) -> Result<Option<u32>, CarrierError> + 'a;

use super::activity_boss_spawn::PeriodicDamageAttribution;
use super::runtime_actor_companion::{CompanionSnapshot, CompanionState};
use super::*;
#[path = "runtime_actor_periodic/health_events.rs"]
mod health_events;
use health_events::PeriodicHealthEvents;
use oteryn_gameplay_foundation::foundation::RuntimeWorkStamp;
use oteryn_gameplay_foundation::foundation::condition::{ConditionTick, TickFacts, TickKind};

/// A field recipe observed by the current map owner. Cursor and HP remain in
/// the creature slot; this value never restores a historical controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureFieldEntry {
    pub definition: oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
    pub source: Option<ExactActorRef>,
    pub lineage: Option<oteryn_gameplay_foundation::foundation::condition::ConditionLineage>,
    pub occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
}

/// One live creature of the periodic field pass, read without copying its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreaturePeriodicCensus {
    pub actor: ExactActorRef,
    pub position: MovementLocalPosition,
    pub revision: u64,
    /// A condition, a cleanse immunity or a committed field entry is held.
    pub periodic: bool,
    /// The condition clock has not passed the requested time.
    pub accepts_time: bool,
}

#[derive(Debug)]
pub struct PreparedCreaturePeriodicTurn {
    impacts: Vec<CreaturePeriodicImpact>,
    health_events: PeriodicHealthEvents,
    activity_boss_forms: Option<super::activity_boss_forms::ActivityBossForms>,
    before: CompanionSnapshot,
    original_slot: Slot,
    damage_contributors: Box<DamageContributors>,
    after: CompanionState,
    conditions_after: super::runtime_actor_conditions::ActorConditionState,
    health_after: i64,
    stamp: RuntimeWorkStamp,
    ticks: Vec<ConditionTick<ExactActorRef>>,
    next_ordinal: u64,
    encounter_rebirth: Option<super::encounter_access::RebirthGuard>,
    moonsnow: super::moonsnow::Revival,
    lethal_committed: Option<Box<super::runtime_actor_conditions::CreatureCommitState>>,
    native_death: Option<super::native_source_death::SourceCreatureDeathNotice>,
}
#[derive(Debug)]
pub struct CreaturePeriodicReceipt {
    /// Final per-tick health effects, installed with this transient owner receipt.
    pub impacts: Vec<CreaturePeriodicImpact>,
    pub actor: ExactActorRef,
    pub health_before: i64,
    pub health_after: i64,
    pub ticks: Vec<ConditionTick<ExactActorRef>>,
}
/// Read-only attribution of an applied periodic health effect.
#[derive(Debug)]
pub struct CreaturePeriodicImpact {
    /// Index of the consumed tick in its containing receipt.
    pub tick_index: usize,
    pub source: Option<ExactActorRef>,
    pub element: Option<oteryn_gameplay_domain::domain::condition::DotElement>,
    pub damage: u64,
    pub healing: u64,
    /// Typed damage after the creature's defenses and before health callbacks or
    /// overkill clipping, available only for a currently qualified player source.
    pub player_post_block_damage: i64,
}
impl ChannelRuntimeV1 {
    /// Read the exact slot without cloning its conditions or committed field entry.
    /// An entry needs cleanup even when its initial tick was already consumed or refused.
    pub fn has_creature_periodic_state(&self, actor: ExactActorRef) -> bool {
        let Ok(index) = self.carrier.validate_ref(&self.continuity, actor.0) else {
            return false;
        };
        matches!(
            &self.carrier.slots[index],
            Slot::CreatureOccupied { generation, committed, companion: Some(state), .. }
                if *generation == actor.0.actor_local_generation.0
                    && (committed.field_entry.is_some() || state.conditions.has_periodic_state())
        )
    }

    /// One scan of the live creatures the periodic field owner may turn at `now_us`.
    /// Encounter-hooked and spell-reserved actors stay with their own owners, and a
    /// creature without a condition or field entry is only marked: its turn can change
    /// nothing unless a field lies on its cell.
    pub fn creature_periodic_census(&self, now_us: u64) -> Vec<CreaturePeriodicCensus> {
        let context = self.pinned_position_context();
        let carrier = &self.carrier;
        let hooks = self.encounter_hooks();
        carrier
            .occupied
            .iter()
            .filter_map(|index| carrier.slots.get(usize::try_from(*index).ok()?))
            .filter_map(|slot| {
                let Slot::CreatureOccupied {
                    health,
                    committed,
                    companion,
                    position: Some(version),
                    ..
                } = slot
                else {
                    return None;
                };
                if *health <= 0 || version.context != context {
                    return None;
                }
                let state = companion.as_ref()?;
                let actor = ExactActorRef(ActorRef::from_scoped_owner_parts(
                    carrier.runtime_scope,
                    carrier.scope_generation,
                    version.actor_local_id,
                    version.actor_local_generation,
                ));
                if self.actor_spell_reserved(actor)
                    || hooks.is_some_and(|hooks| hooks.contains(actor))
                {
                    return None;
                }
                Some(CreaturePeriodicCensus {
                    actor,
                    position: MovementLocalPosition {
                        x: version.position.x,
                        y: version.position.y,
                        floor: version.position.floor,
                    },
                    revision: version.revision,
                    periodic: committed.field_entry.is_some()
                        || state.conditions.has_periodic_state(),
                    accepts_time: state.conditions.accepts_time(now_us),
                })
            })
            .collect()
    }

    /// Account for `count` creature turns with no condition, field entry or field on
    /// the cell. Each keeps its place in the shared work order that later damage
    /// stamps continue; no creature state is read or written.
    pub fn pass_empty_creature_periodic_turns(&mut self, count: u64) -> Result<(), CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        self.owner_cycle
            .accept_unstamped_inputs(self.binding.scope_generation, count)
            .map_err(|_| CarrierError::WrongScope)
    }

    /// Install entry once per actual position successor, before its due HP
    /// turn. Cancellation between these synchronous owner turns leaves the
    /// initial tick pending in the sole native condition store.
    pub fn commit_creature_field_entry(
        &mut self,
        actor: ExactActorRef,
        now_us: u64,
        field: Option<&CreatureFieldEntry>,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        let view = self.companion_view_including_dead(actor)?;
        let (health, position_revision) = (view.health, view.position.revision);
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied { committed, .. } = &self.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        // Nearly every creature of a pass ends here, so nothing is copied before.
        if health > 0
            && committed.field_entry_revision == Some(position_revision)
            && match (committed.field_entry.as_ref(), field) {
                (Some(previous), Some(current)) => {
                    previous.occurrence == current.occurrence
                        && previous.definition == current.definition
                }
                (None, None) => true,
                _ => false,
            }
        {
            return Ok(());
        }
        let before = self.companion_snapshot(actor)?;
        let mut next = before.state.clone();
        if let Some(field) = field {
            if field.source.is_some() != field.lineage.is_some() {
                return Err(CarrierError::PlanConflict);
            }
            if let Some(lineage) = &field.lineage
                && (lineage.source_content_digest != self.content_pin().server_artifact_digest()
                    || lineage.source_scope_generation != self.binding().scope_generation().get()
                    || field.source.is_none_or(|source| {
                        source.placement_identity() != lineage.source_actor_placement
                            || !self.borrow_exact_actor_lookup().contains(source)
                    }))
            {
                return Err(CarrierError::PlanConflict);
            }
            let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                self.content_pin().server_artifact_digest(),
            );
            let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
                now: now_us,
                base_speed: u16::try_from(before.state.policy.base_speed)
                    .map_err(|_| CarrierError::PlanConflict)?,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &root,
                occurrence: field.occurrence,
            };
            use oteryn_gameplay_domain::domain::condition::ConditionRefusal;
            use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
            let result = if let Some(lineage) = &field.lineage {
                next.conditions.apply_with_lineage(
                    &field.definition,
                    field.source,
                    ConditionSourceKind::Field,
                    &before.state.policy.condition_immunities,
                    &facts,
                    lineage,
                )
            } else {
                next.conditions.apply(
                    &field.definition,
                    None,
                    ConditionSourceKind::Field,
                    &before.state.policy.condition_immunities,
                    &facts,
                )
            };
            match result {
                Ok(_)
                | Err(
                    ConditionRefusal::Immune
                    | ConditionRefusal::KeptCurrent
                    | ConditionRefusal::ReentryProtected,
                ) => {}
                Err(_) => return Err(CarrierError::PlanConflict),
            }
        }
        let Slot::CreatureOccupied {
            committed,
            companion,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        *companion = Some(Box::new(next));
        committed.field_entry_revision = Some(before.position_revision);
        committed.field_entry = field.cloned();
        Ok(())
    }

    /// Stages only a source-qualified physical actor's existing condition store.
    /// `facts` belong to the actual world/tile owner, not the attacker or client.
    pub fn stage_creature_periodic_turn(
        &mut self,
        actor: ExactActorRef,
        now_us: u64,
        facts: TickFacts,
    ) -> Result<PreparedCreaturePeriodicTurn, CarrierError> {
        self.stage_creature_periodic_turn_inner(actor, now_us, facts, None, &[], false)
    }
    /// Source snapshots/PlayerSpellState reads are acquired and committed in
    /// one locked Channel-owner call. This is not a detached damage capability.
    pub fn apply_creature_periodic_turn_with_sources(
        &mut self,
        actor: ExactActorRef,
        now_us: u64,
        facts: TickFacts,
        player_source: &mut CurrentPlayerPeriodicSource<'_>,
    ) -> Result<CreaturePeriodicReceipt, CarrierError> {
        let prepared = self.stage_creature_periodic_turn_inner(
            actor,
            now_us,
            facts,
            Some(player_source),
            &[],
            false,
        )?;
        self.commit_creature_periodic_turn(prepared)
    }

    /// Commit one due tick before the caller qualifies the next source. The
    /// same condition-store ordering and per-time tick budget still apply.
    pub fn apply_next_creature_periodic_tick(
        &mut self,
        actor: ExactActorRef,
        now_us: u64,
        facts: TickFacts,
        player_source: &mut CurrentPlayerPeriodicSource<'_>,
        observations: &[super::native_health_change::NativeHealthChangeObservation],
    ) -> Result<CreaturePeriodicReceipt, CarrierError> {
        let prepared = self.stage_creature_periodic_turn_inner(
            actor,
            now_us,
            facts,
            Some(player_source),
            observations,
            true,
        )?;
        self.commit_creature_periodic_turn(prepared)
    }

    fn creature_periodic_predecessor(
        &self,
        actor: ExactActorRef,
        now_us: u64,
    ) -> Result<CompanionSnapshot, CarrierError> {
        if self.actor_spell_reserved(actor) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let before = self.companion_snapshot(actor)?;
        if !self.accepts_source_derived_companion_policy(&before)?
            && !self.matches_scaled_tibiadrome_policy(&before)?
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        if self.carrier.linked_encounter_roster(actor).is_some()
            || self
                .encounter_hooks()
                .is_some_and(|hooks| hooks.blocks_staged_damage(actor, Some(now_us / 1_000)))
        {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch,
            );
        }
        if !before.state.conditions.accepts_time(now_us) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(before)
    }

    fn stage_creature_periodic_turn_inner(
        &mut self,
        actor: ExactActorRef,
        now_us: u64,
        facts: TickFacts,
        mut player_source: Option<&mut CurrentPlayerPeriodicSource<'_>>,
        observations: &[super::native_health_change::NativeHealthChangeObservation],
        single_tick: bool,
    ) -> Result<PreparedCreaturePeriodicTurn, CarrierError> {
        let before = self.creature_periodic_predecessor(actor, now_us)?;
        let minimum_health = self
            .encounter_hooks()
            .map_or(0, |hooks| hooks.minimum_health(actor));
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            committed,
            damage_contributors,
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        let herald_immune = super::activity_boss_spawn::herald_occupies_fire_field(
            self.binding.runtime_scope(),
            &self.carrier.slots[index],
        )?;
        let (soulpit, mut encounter_rebirth, mut activity_boss_forms, mut moonsnow) =
            match &self.carrier.slots[index] {
                Slot::CreatureOccupied { spell_combat, .. } => (
                    spell_combat.soulpit,
                    spell_combat.encounter_rebirth.clone(),
                    spell_combat.activity_boss_forms.clone(),
                    spell_combat.moonsnow,
                ),
                _ => return Err(CarrierError::NotCreature),
            };
        let ordinal = committed.next_ordinal;
        let mut contributors_after = damage_contributors.clone();
        contributors_after
            .entries
            .try_reserve(
                COMBAT01_DAMAGE_CONTRIBUTORS_PER_CREATURE_MAX
                    .saturating_sub(contributors_after.entries.len()),
            )
            .map_err(|_| CarrierError::AllocationFailed)?;
        let stamp = self.issue_owner_work()?;
        let mut after = before.state.clone();
        let ticks = if single_tick {
            after
                .conditions
                .take_next_due(now_us, facts)
                .into_iter()
                .collect()
        } else {
            after.conditions.take_due(now_us, facts)
        };
        let mut impacts = Vec::new();
        let mut total = 0i64;
        let mut had_damage = false;
        let mut health_after = before.health;
        let mut health_events = PeriodicHealthEvents::new(self, actor, stamp, observations)?;
        let mut current_type = before.clone();
        let mut lethal_periodic_player = None;
        for (tick_index, tick) in ticks.iter().enumerate() {
            match tick.kind {
                TickKind::Damage {
                    amount,
                    refused: false,
                    ..
                } => {
                    let mut healing = 0;
                    let mut dealt_percent = 100;
                    let mut player_attacker = false;
                    let mut attributed = tick.clone();
                    if let Some(source) = tick.provenance.source {
                        if let Some(lineage) = &tick.provenance.lineage
                            && (lineage.source_content_digest
                                != self.content_pin().server_artifact_digest()
                                || lineage.source_actor_placement != source.placement_identity()
                                || lineage.source_scope_generation
                                    != source.scope_generation().get())
                        {
                            return Err(
                                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                            );
                        }
                        let source_percent = match self.companion_snapshot_including_dead(source) {
                            Ok(snapshot) if snapshot.health <= 0 => None,
                            Ok(snapshot) => {
                                if self
                                    .companion_policy(&snapshot.state.policy.definition_key)?
                                    .as_ref()
                                    != snapshot.state.policy.as_ref()
                                {
                                    return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
                                }
                                self.assert_actor_spell_unreserved(source)?;
                                let position = self.read_actor_position(source)?;
                                if position.context() != self.pinned_movement_context() {
                                    return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch);
                                }
                                use oteryn_gameplay_domain::domain::condition::{
                                    ConditionValues, ConflictKey,
                                };
                                let source_store = self
                                    .actor_conditions_at(source, None, now_us)
                                    .map_err(|_| oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)?;
                                let native = snapshot
                                    .state
                                    .conditions
                                    .active_at(ConflictKey::Attributes, now_us);
                                let imported =
                                    source_store.active_at(ConflictKey::Attributes, now_us);
                                let chosen = match (native, imported) {
                                    (Some(a), Some(b))
                                        if a.definition() == b.definition()
                                            && a.provenance() == b.provenance() =>
                                    {
                                        Some(a)
                                    }
                                    (Some(_), Some(_)) => return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict),
                                    (a, b) => a.or(b),
                                };
                                Some(match chosen.map(|a| a.definition().values()) {
                                    Some(ConditionValues::Attributes {
                                        damage_dealt_percent,
                                        ..
                                    }) => damage_dealt_percent,
                                    _ => 100,
                                })
                            }
                            Err(_) => {
                                if let Some(ref mut lookup) = player_source {
                                    let percent = lookup(self, source, now_us)?;
                                    player_attacker = percent.is_some();
                                    percent
                                } else if !self.borrow_exact_actor_lookup().contains(source) {
                                    None
                                } else {
                                    return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
                                }
                            }
                        };
                        if let Some(percent) = source_percent {
                            let TickKind::Damage { element, .. } = tick.kind else {
                                return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
                            };
                            if current_type.state.policy.flags.attackable {
                                healing = current_type.state.policy.damage_healing(
                                    periodic_element_key(element),
                                    i64::from(amount),
                                )?;
                            }
                            dealt_percent = percent;
                        }
                        attributed.provenance.source = None;
                        attributed.provenance.lineage = None;
                    } else if tick.provenance.lineage.is_some() {
                        return Err(
                            oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                        );
                    }
                    let adjusted = (u64::from(amount) * u64::from(dealt_percent)) / 100;
                    let adjusted = u32::try_from(adjusted).map_err(|_| {
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow
                    })?;
                    use oteryn_gameplay_domain::domain::condition::ConditionValues;
                    use oteryn_gameplay_domain::domain::condition::ConflictKey;
                    let imported = self.actor_conditions_at(actor, None, now_us).map_err(|_| {
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict
                    })?;
                    let a = before
                        .state
                        .conditions
                        .active_at(ConflictKey::Attributes, now_us);
                    let b = imported.active_at(ConflictKey::Attributes, now_us);
                    let chosen =
                        match (a, b) {
                            (Some(a), Some(b))
                                if a.definition() == b.definition()
                                    && a.provenance() == b.provenance() =>
                            {
                                Some(a)
                            }
                            (Some(_), Some(_)) => return Err(
                                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                            ),
                            (a, b) => a.or(b),
                        };
                    let received = match chosen.map(|a| a.definition().values()) {
                        Some(ConditionValues::Attributes {
                            incoming_reduction_percent,
                            ..
                        }) => 100u32.checked_sub(incoming_reduction_percent).ok_or(
                            oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                        )?,
                        _ => 100,
                    };
                    let (post_block, damage) = finish_condition_tick_with_received(
                        &current_type,
                        &attributed,
                        adjusted,
                        now_us,
                        Some(received),
                    )?;
                    let player_post_block_damage = if player_attacker { post_block } else { 0 };
                    // Source combatBlockHit heals before residual damage; each
                    // real tick caps independently, and lethal never resurrects.
                    let healing = if let Some(tag) = soulpit {
                        tag.incoming_health_change(healing, health_after, before.maximum_health)?
                    } else {
                        healing
                    };
                    let health_before_healing = health_after;
                    health_after = health_after
                        .saturating_add(healing)
                        .min(before.maximum_health);
                    let damage = health_events.apply(
                        self,
                        actor,
                        &mut after,
                        &mut health_after,
                        before.maximum_health,
                        tick,
                        tick_index,
                        damage,
                        now_us,
                    )?;
                    current_type.state.policy = after.policy.clone();
                    let healed = health_after.saturating_sub(health_before_healing);
                    let damage = if let Some(tag) = soulpit {
                        tag.incoming_health_change(damage, health_after, before.maximum_health)?
                    } else {
                        damage
                    };
                    let damage = if herald_immune { 0 } else { damage };
                    let damage = if minimum_health > 0 {
                        damage.min(health_after.saturating_sub(minimum_health).max(0))
                    } else {
                        damage
                    };
                    let damage = if let Some(forms) = &mut activity_boss_forms {
                        forms.limit_damage(health_after, damage, now_us / 1_000)
                    } else {
                        damage
                    };
                    if settle_moonsnow_periodic_damage(
                        &mut moonsnow,
                        &mut health_after,
                        before.maximum_health,
                        damage,
                    ) {
                        continue;
                    }
                    if let Some(rebirth) = &mut encounter_rebirth
                        && let Some(healed) = rebirth.intercept(
                            &self.carrier,
                            &self.continuity,
                            health_after,
                            before.maximum_health,
                            damage,
                            now_us / 1000,
                        )?
                    {
                        health_after = healed;
                        continue;
                    }
                    let applied = damage.min(health_after).max(0);
                    had_damage |= applied > 0;
                    if applied > 0 {
                        after.conditions.remove_type(
                            oteryn_gameplay_domain::domain::condition::ConditionType::Invisible,
                        );
                        after.conditions.remove_type(
                            oteryn_gameplay_domain::domain::condition::ConditionType::Status(
                                oteryn_gameplay_domain::domain::condition::StatusKind::Invisible,
                            ),
                        );
                    }
                    let player = self.record_periodic_contributor(
                        &mut contributors_after,
                        tick,
                        applied as u64,
                        ordinal,
                        now_us,
                    )?;
                    if let TickKind::Damage { element, .. } = tick.kind {
                        impacts.push(CreaturePeriodicImpact {
                            tick_index,
                            source: tick.provenance.source,
                            element: Some(element),
                            damage: u64::try_from(applied).unwrap_or(0),
                            healing: u64::try_from(healed).unwrap_or(0),
                            player_post_block_damage,
                        });
                    }
                    health_after = health_after
                        .checked_sub(damage)
                        .ok_or(
                            oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow,
                        )?
                        .max(0);
                    total = before.health.checked_sub(health_after).ok_or(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow,
                    )?;
                    if health_after == 0 {
                        lethal_periodic_player = player;
                        after.conditions.clear_on_death();
                        break;
                    }
                }
                // CONDITIONS-0 §3.2 (amended with §3.5): an agony tick skips mitigation,
                // resistances, attributes and charms; only its commit step runs.
                TickKind::Agony {
                    amount,
                    refused: false,
                } => {
                    let damage = if current_type.state.policy.flags.attackable {
                        i64::from(amount)
                    } else {
                        0
                    };
                    let damage = health_events.apply(
                        self,
                        actor,
                        &mut after,
                        &mut health_after,
                        before.maximum_health,
                        tick,
                        tick_index,
                        damage,
                        now_us,
                    )?;
                    current_type.state.policy = after.policy.clone();
                    let damage = if let Some(tag) = soulpit {
                        tag.incoming_health_change(damage, health_after, before.maximum_health)?
                    } else {
                        damage
                    };
                    let damage = if herald_immune { 0 } else { damage };
                    let damage = if let Some(forms) = &mut activity_boss_forms {
                        forms.limit_damage(health_after, damage, now_us / 1_000)
                    } else {
                        damage
                    };
                    if settle_moonsnow_periodic_damage(
                        &mut moonsnow,
                        &mut health_after,
                        before.maximum_health,
                        damage,
                    ) {
                        continue;
                    }
                    if let Some(rebirth) = &mut encounter_rebirth
                        && let Some(healed) = rebirth.intercept(
                            &self.carrier,
                            &self.continuity,
                            health_after,
                            before.maximum_health,
                            damage,
                            now_us / 1000,
                        )?
                    {
                        health_after = healed;
                        continue;
                    }
                    had_damage |= damage > 0;
                    if damage > 0 {
                        after.conditions.remove_type(
                            oteryn_gameplay_domain::domain::condition::ConditionType::Invisible,
                        );
                        after.conditions.remove_type(
                            oteryn_gameplay_domain::domain::condition::ConditionType::Status(
                                oteryn_gameplay_domain::domain::condition::StatusKind::Invisible,
                            ),
                        );
                    }
                    let player = self.record_periodic_contributor(
                        &mut contributors_after,
                        tick,
                        damage.min(health_after).max(0) as u64,
                        ordinal,
                        now_us,
                    )?;
                    impacts.push(CreaturePeriodicImpact {
                        tick_index,
                        source: tick.provenance.source,
                        element: None,
                        damage: u64::try_from(damage.min(health_after).max(0)).unwrap_or(0),
                        healing: 0,
                        player_post_block_damage: 0,
                    });
                    health_after = health_after
                        .checked_sub(damage)
                        .ok_or(
                            oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow,
                        )?
                        .max(0);
                    total = before.health.checked_sub(health_after).ok_or(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow,
                    )?;
                    if health_after == 0 {
                        lethal_periodic_player = player;
                        after.conditions.clear_on_death();
                        break;
                    }
                }
                TickKind::Damage { refused: true, .. }
                | TickKind::Agony { refused: true, .. }
                | TickKind::Regeneration {
                    suppressed: true, ..
                }
                | TickKind::SpellRegeneration {
                    suppressed: true, ..
                } => {}
                // Creature regeneration needs its actual source vitals recipe,
                // and is not inferred from the player's regeneration rules.
                _ => {
                    return Err(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                    );
                }
            }
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied { committed, .. } = &self.carrier.slots[index] else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature);
        };
        let mut conditions_after = committed.conditions.clone();
        if had_damage {
            conditions_after.remove_type_at(
                oteryn_gameplay_domain::domain::condition::ConditionType::Invisible,
                now_us,
            )?;
            conditions_after.remove_type_at(
                oteryn_gameplay_domain::domain::condition::ConditionType::Status(
                    oteryn_gameplay_domain::domain::condition::StatusKind::Invisible,
                ),
                now_us,
            )?;
        }
        let original_slot = self.carrier.slots[index].clone();
        let ordinal = committed.next_ordinal;
        // One attribution successor: lineage and summon-master ticks were recorded
        // above; this pass adds the bound-session fence and Soul War source players.
        let mut damage_contributors = contributors_after;
        // Attribution is prepared with the same HP/store successor. No new
        // input command is consumed by a condition tick; the existing source
        // stream convention seeds only a zero high-water when none exists.
        damage_contributors
            .entries
            .try_reserve(
                COMBAT01_DAMAGE_CONTRIBUTORS_PER_CREATURE_MAX
                    .saturating_sub(damage_contributors.entries.len()),
            )
            .map_err(|_| CarrierError::CommitAllocationFailed)?;
        for impact in impacts.iter().filter(|impact| impact.damage > 0) {
            let Some(source) = impact.source else {
                continue;
            };
            let Ok(source_index) = self.carrier.validate_ref(&self.continuity, source.0) else {
                continue;
            };
            let Slot::Occupied {
                game_session_id: Some(session),
                generation,
                ..
            } = &self.carrier.slots[source_index]
            else {
                continue;
            };
            if *generation != source.0.actor_local_generation.0 {
                continue;
            }
            let lease = self.bound_attacker_lease(source, *session)?;
            let previous = damage_contributors.high_water(lease.character_id());
            if previous.is_some_and(|mark| {
                mark.0 > lease.generation() || (mark.0 == lease.generation() && mark.1 != *session)
            }) {
                return Err(CarrierError::SupersededAttackerSession);
            }
            let context = self.carrier.soul_war_health_context(
                &self.continuity,
                Some(source),
                None,
                Some(now_us / 1_000),
                super::soul_war_player_source::SoulWarPlayerSourceOrigin::Condition,
                self.content_pin(),
            )?;
            damage_contributors.record_source_player(
                lease.character_id(),
                impact.damage,
                Some(&context),
                Some(now_us / 1_000),
            );
        }
        let next_ordinal = if had_damage {
            ordinal.checked_add(1).ok_or(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow,
            )?
        } else {
            ordinal
        };
        let lethal_committed = if before.health > 0 && health_after == 0 {
            // The retained lethal source is the real store-issued owner input.
            // Nonlethal replay is fenced by complete store+HP comparison; no
            // unsequenced command receipt is consumed for every DOT pulse.
            let occurrence = format!(
                "owner-tick/{}/{}/{}/{}",
                actor.actor_local_id(),
                actor.actor_local_generation(),
                stamp.generation().get(),
                stamp.ordinal().get()
            );
            let mut binding = occurrence.as_bytes().to_vec();
            binding.push(0);
            binding.extend_from_slice(&actor.placement_identity());
            binding.extend_from_slice(&now_us.to_be_bytes());
            for tick in &ticks {
                binding.extend_from_slice(&tick.sequence.to_be_bytes());
                binding.extend_from_slice(&tick.due.to_be_bytes());
            }
            let Slot::CreatureOccupied {
                target_identity, ..
            } = &original_slot
            else {
                return Err(CarrierError::NotCreature);
            };
            let (_, successor, _) = self.carrier.prepare_creature_damage_inner_bounded(
                &self.continuity,
                actor.0,
                OwnerDamageCommand {
                    target: target_identity,
                    occurrence: occurrence.as_bytes(),
                    binding: &binding,
                    damage: total,
                },
                None,
                false,
                None,
                false,
                Some(now_us / 1000),
                true,
            )?;
            let Some(Slot::CreatureOccupied { mut committed, .. }) = successor else {
                return Err(CarrierError::PlanConflict);
            };
            committed.lethal_periodic_player = lethal_periodic_player;
            Some(committed)
        } else {
            None
        };
        let native_death = if matches!(&original_slot, Slot::CreatureOccupied { spell_combat, .. }
            if spell_combat.native_death_events.is_some()
                && !spell_combat.source_death_completed
                && !spell_combat.restored_splinter_death.as_ref().is_some_and(|original|
                    original.current_for(self) && original.projection(before.actor).is_some()))
        {
            // The lethal receipt is the last entry of the prepared committed ledger.
            lethal_committed
                .as_ref()
                .and_then(|committed| committed.entries.last())
                .map(|record| {
                    ChannelActorCarrier::native_death_notice_for_record(
                        before.actor,
                        record,
                        Some(now_us / 1_000),
                        Some(now_us),
                    )
                })
                .transpose()?
        } else {
            None
        };
        Ok(PreparedCreaturePeriodicTurn {
            damage_contributors,
            impacts,
            health_events,
            activity_boss_forms,
            before,
            original_slot,
            after,
            conditions_after,
            health_after,
            stamp,
            ticks,
            next_ordinal,
            encounter_rebirth,
            moonsnow,
            lethal_committed,
            native_death,
        })
    }
    fn record_periodic_contributor(
        &self,
        contributors: &mut DamageContributors,
        tick: &ConditionTick<ExactActorRef>,
        damage: u64,
        ordinal: u64,
        now_us: u64,
    ) -> Result<Option<PeriodicDamageAttribution>, CarrierError> {
        if damage == 0 {
            return Ok(None);
        }
        let last_damage_at_ms = Some(now_us / 1000);
        let mut summon = false;
        let identity = if let Some(lineage) = &tick.provenance.lineage {
            let actor = tick.provenance.source.ok_or(CarrierError::PlanConflict)?;
            if lineage.source_content_digest != self.content_pin().server_artifact_digest()
                || lineage.source_actor_placement != actor.placement_identity()
                || lineage.source_scope_generation != actor.scope_generation().get()
            {
                return Err(CarrierError::PlanConflict);
            }
            Some(PeriodicDamageAttribution {
                character: CharacterId::decode(&lineage.source_character)
                    .map_err(|_| CarrierError::PlanConflict)?,
                lease_generation: lineage.source_lease_generation,
                session: GameSessionId::decode(&lineage.source_session)
                    .map_err(|_| CarrierError::PlanConflict)?,
                actor,
            })
        } else if let Some(source) = tick.provenance.source {
            let creature = self.companion_snapshot_including_dead(source).ok();
            let master = creature.as_ref().and_then(|s| s.state.master);
            // Crystal creature.cpp:1205-1250: a familiar earns its master the whole share.
            summon = master.is_some() && creature.is_some_and(|s| !s.state.policy.is_familiar);
            let player = master.map(|m| (m.actor, m.session)).or_else(|| {
                if !self.borrow_exact_actor_lookup().contains(source) {
                    return None;
                }
                let index = self.carrier.validate_ref(&self.continuity, source.0).ok()?;
                match &self.carrier.slots[index] {
                    Slot::Occupied {
                        game_session_id: Some(session),
                        ..
                    } => Some((source, *session)),
                    _ => None,
                }
            });
            player.and_then(|(actor, session)| {
                self.bound_attacker_lease(actor, session).ok().map(|lease| {
                    PeriodicDamageAttribution {
                        character: lease.character_id(),
                        lease_generation: lease.generation(),
                        session,
                        actor,
                    }
                })
            })
        } else {
            None
        };
        if let Some(PeriodicDamageAttribution {
            character,
            lease_generation: lease,
            session,
            ..
        }) = identity
        {
            let mark = match contributors.high_water(character) {
                Some(mark) if mark.0 > lease || (mark.0 == lease && mark.1 != session) => None,
                Some(mark) if mark.0 == lease && mark.1 == session => Some(mark),
                _ => Some((lease, session, 0, 0)),
            };
            contributors.record(character, damage, ordinal, mark, last_damage_at_ms);
            if summon {
                contributors.record_summon(character, damage);
            }
        }
        Ok(identity)
    }

    /// One real slot mutation installs consumed store state and physical HP.
    pub fn commit_creature_periodic_turn(
        &mut self,
        prepared: PreparedCreaturePeriodicTurn,
    ) -> Result<CreaturePeriodicReceipt, CarrierError> {
        if self.actor_spell_reserved(prepared.before.actor)
            || !self.owner_fence()?.accepts_stamp(prepared.stamp)
            || self.companion_snapshot(prepared.before.actor)? != prepared.before
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        if let Some(observation) = &prepared.health_events.native {
            self.validate_native_health_change_observation(observation)?;
        }
        if let Some(master) = prepared.before.state.master {
            self.carrier
                .player_slot_index(&self.continuity, master.actor.0, master.session)?;
        }
        let index = self
            .carrier
            .validate_ref(&self.continuity, prepared.before.actor.0)?;
        if self.carrier.slots.get(index) != Some(&prepared.original_slot) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        // Only this turn's own events need capacity: every pending reservation
        // reserved its own when it was staged, and neither store gives capacity
        // back. Both helpers scan every slot, so calling them with nothing to add
        // made a creature periodic pass quadratic in the creature count.
        if !prepared.health_events.blood.is_empty() {
            self.carrier
                .reserve_cloak_blood_capacity(&prepared.health_events.blood)?;
        }
        if prepared.native_death.is_some() {
            self.carrier
                .reserve_native_death_capacity(prepared.native_death.as_slice())?;
        }
        let Slot::CreatureOccupied {
            health,
            companion,
            committed,
            spell_combat,
            target_identity,
            damage_contributors,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature);
        };
        // All receipt admission and allocation happened in the retained successor.
        let next = Box::new(prepared.after);
        if let Some(next_committed) = prepared.lethal_committed {
            *committed = next_committed;
        }
        committed.next_ordinal = prepared.next_ordinal;
        *damage_contributors = prepared.damage_contributors;
        *health = prepared.health_after;
        spell_combat.encounter_rebirth = prepared.encounter_rebirth;
        spell_combat.moonsnow = prepared.moonsnow;
        spell_combat.activity_boss_forms = prepared.activity_boss_forms;
        committed.conditions = prepared.conditions_after;
        if prepared.health_after == 0 {
            committed.conditions.die();
        }
        let blood = prepared
            .health_events
            .install(spell_combat, committed, target_identity);
        *companion = Some(next);
        self.carrier.install_cloak_blood_events(blood);
        self.carrier
            .install_native_death_events(prepared.native_death);
        Ok(CreaturePeriodicReceipt {
            impacts: prepared.impacts,
            actor: prepared.before.actor,
            health_before: prepared.before.health,
            health_after: prepared.health_after,
            ticks: prepared.ticks,
        })
    }
}

/// DoT and agony use the same red-health transition and burst protection as direct hits.
fn settle_moonsnow_periodic_damage(
    revival: &mut super::moonsnow::Revival,
    health: &mut i64,
    maximum: i64,
    damage: i64,
) -> bool {
    match revival.cancel_damage(damage, *health, maximum) {
        Some((stage, restored)) => {
            *revival = stage;
            *health = restored;
            true
        }
        None => false,
    }
}

fn periodic_element_key(
    element: oteryn_gameplay_domain::domain::condition::DotElement,
) -> &'static str {
    use oteryn_gameplay_domain::domain::condition::DotElement;
    match element {
        DotElement::Poison => "earth",
        DotElement::Fire => "fire",
        DotElement::Energy => "energy",
        DotElement::Bleeding => "physical",
        DotElement::Drown => "drowning",
        DotElement::Freezing => "ice",
        DotElement::Dazzled => "holy",
        DotElement::Cursed => "death",
    }
}
/// ORIGIN_CONDITION has neither armor/defense nor critical/fatal/pierce draws.
/// Attributed ticks additionally require the real live source owner; absence
/// of that qualification cannot silently turn a known caster into no attacker.
fn finish_unattributed_condition_tick(
    target: &CompanionSnapshot,
    tick: &ConditionTick<ExactActorRef>,
    amount: u32,
    now_us: u64,
) -> Result<i64, CarrierError> {
    finish_condition_tick_with_received(target, tick, amount, now_us, None)
        .map(|(_, damage)| damage)
}
fn finish_condition_tick_with_received(
    target: &CompanionSnapshot,
    tick: &ConditionTick<ExactActorRef>,
    amount: u32,
    now_us: u64,
    received_override: Option<u32>,
) -> Result<(i64, i64), CarrierError> {
    use oteryn_gameplay_domain::domain::condition::{ConditionValues, ConflictKey};
    if tick.provenance.source.is_some() || tick.provenance.lineage.is_some() {
        return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
    }
    let TickKind::Damage { element, .. } = tick.kind else {
        return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
    };
    let key = periodic_element_key(element);
    let policy = &target.state.policy;
    if !policy.flags.attackable || policy.damage_immunities.iter().any(|v| v == key) {
        return Ok((0, 0));
    }
    let mut value = i64::from(amount);
    let mut received_percent = 100;
    if let Some(attributes) = target
        .state
        .conditions
        .active_at(ConflictKey::Attributes, now_us)
        && let ConditionValues::Attributes {
            incoming_reduction_percent,
            ..
        } = attributes.definition().values()
    {
        received_percent = 100 - incoming_reduction_percent;
        value = (value as f64 * f64::from(received_percent) / 100.0).trunc() as i64;
    }
    if let Some(current) = received_override {
        if current > 100 {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        received_percent = current;
        value = (i64::from(amount) as f64 * f64::from(current) / 100.0).trunc() as i64;
    }
    let mitigation = policy
        .mitigation
        .ok_or(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)?;
    if mitigation.denominator == 0 || mitigation.numerator < 0 {
        return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
    }
    let mitigation =
        ((mitigation.numerator as f64 / mitigation.denominator as f64) as f32).min(30.0);
    // Source int32 * float happens before promotion by the double /100 literal.
    value = (value as f64 - f64::from(value as f32 * mitigation) / 100.0).trunc() as i64;
    if let Some(resistance) = policy.resistances.iter().find(|v| v.damage_type == key) {
        if resistance.percent.denominator == 0 {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let sensitivity =
            100.0 - resistance.percent.numerator as f64 / resistance.percent.denominator as f64;
        let result = (value as f64 * sensitivity / 100.0).round();
        if !result.is_finite() || result >= i64::MAX as f64 {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::DamageOverflow,
            );
        }
        value = (result as i64).max(0);
    }
    let post_block = value.max(0);
    // Canary combatChangeHealth applies the received buff again after
    // combatBlockHit; ORIGIN_CONDITION is retained through both calls.
    value = (value as f64 * f64::from(received_percent) / 100.0).trunc() as i64;
    Ok((post_block, value.max(0)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    use super::super::runtime_actor_companion::{CreatureExactRatio, CreatureFlags};
    use super::*;
    use oteryn_gameplay_content::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    use {
        oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement},
        oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionDefinition, ConditionSourceKind,
        },
    };
    fn id(n: u8) -> [u8; 16] {
        [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n]
    }
    fn policy(name: &str) -> CompiledCreaturePolicy {
        CompiledCreaturePolicy {
            definition_key: format!("creature:{name}"),
            definition_revision: "test-1".into(),
            display_name: name.into(),
            maximum_health: 812,
            forge_difficulty: None,
            base_speed: 220,
            outfit_look_type: 991,
            object_look_type: None,
            summonable: true,
            convinceable: true,
            mana_cost: Some(250),
            is_familiar: false,
            condition_immunities: Vec::new(),
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            defense: Some(1),
            armor: Some(10),
            mitigation: Some(CreatureExactRatio {
                numerator: 0,
                denominator: 1,
            }),
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        }
    }
    fn owner() -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
        owner_with(policy("rat"))
    }
    fn owner_with(rat: CompiledCreaturePolicy) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
        let world = oteryn_gameplay_foundation::foundation::WorldId::decode(&id(1)).unwrap();
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            oteryn_gameplay_foundation::foundation::ChannelId::decode(&id(2)).unwrap(),
            oteryn_gameplay_foundation::foundation::NodeId::decode(&id(3)).unwrap(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )
        .unwrap();
        let session =
            oteryn_gameplay_foundation::foundation::GameSessionId::decode(&id(4)).unwrap();
        let reserved = runtime.reserve_fresh_session(session).unwrap();
        let actor = runtime.commit_fresh_session(reserved).unwrap();
        runtime.initialize_first_entry_position(actor).unwrap();
        runtime
            .install_companion_policies(
                CompiledCreaturePolicies::from_active_artifact([1; 32], vec![rat]).unwrap(),
            )
            .unwrap();
        (runtime, actor, session)
    }

    fn install_dot(
        runtime: &mut ChannelRuntimeV1,
        creature: ExactActorRef,
        amount: u32,
        repetitions: u32,
    ) {
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        let definition = ConditionDefinition::new(
            "test.source.dot",
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Fire,
                total_min: amount * repetitions,
                total_max: amount * repetitions,
                per_tick: amount,
                interval_ms: 1000,
                delayed: true,
            },
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        after
            .conditions
            .apply(
                &definition,
                None,
                ConditionSourceKind::Field,
                &[],
                &ApplicationFacts {
                    now: 0,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([5; 16]),
                },
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
    }
    fn retired_dot_source(reused: bool) {
        let (mut runtime, source, session) = owner();
        let character = CharacterId::decode(&id(9)).unwrap();
        runtime
            .bind_attacker_lease(source, session, CharacterLease::new(character, 1).unwrap())
            .unwrap();
        let creature = runtime
            .admit_pinned_monster_lab_creature(
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                "creature:rat",
                812,
            )
            .unwrap();
        runtime
            .install_creature_policy(creature, "creature:rat")
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        let definition = ConditionDefinition::new(
            "test.retired-source.dot",
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Fire,
                total_min: 10,
                total_max: 10,
                per_tick: 10,
                interval_ms: 1000,
                delayed: true,
            },
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        after
            .conditions
            .apply(
                &definition,
                Some(source),
                ConditionSourceKind::Field,
                &[],
                &ApplicationFacts {
                    now: 0,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([5; 16]),
                },
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
        runtime.remove_test_actor(source).unwrap();
        if reused {
            let session = GameSessionId::decode(&id(10)).unwrap();
            let reservation = runtime.reserve_fresh_session(session).unwrap();
            let replacement = runtime.commit_fresh_session(reservation).unwrap();
            runtime
                .initialize_first_entry_position(replacement)
                .unwrap();
            runtime
                .bind_attacker_lease(
                    replacement,
                    session,
                    CharacterLease::new(CharacterId::decode(&id(11)).unwrap(), 1).unwrap(),
                )
                .unwrap();
            assert_eq!(replacement.0.actor_local_id, source.0.actor_local_id);
            assert_ne!(replacement, source);
            let context = runtime
                .carrier
                .soul_war_health_context(
                    &runtime.continuity,
                    Some(source),
                    None,
                    Some(1_000),
                    super::super::soul_war_player_source::SoulWarPlayerSourceOrigin::Condition,
                    runtime.content_pin(),
                )
                .unwrap();
            assert!(matches!(
                context.kind,
                super::super::soul_war_health::HealthSourceKind::Null
            ));
            assert!(context.actor.is_none());
        }
        let prepared = runtime
            .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
            .unwrap();
        let receipt = runtime.commit_creature_periodic_turn(prepared).unwrap();
        assert_eq!(receipt.health_before - receipt.health_after, 10);
        assert_eq!(receipt.impacts.len(), 1);
    }
    #[test]
    fn review9_dot_survives_reused_source_slot() {
        retired_dot_source(true);
    }

    #[test]
    fn periodic_damage_dispels_native_and_companion_invisibility_for_dot_and_agony() {
        use super::super::runtime_actor_conditions::{ActorConditionTransition, ConditionSource};
        use oteryn_gameplay_domain::domain::condition::ConditionType;
        use oteryn_simulation_determinism::SemanticTimeMicros;
        for agony in [false, true] {
            let (mut runtime, owner, session) = owner();
            let creature = runtime
                .create_companion(
                    owner,
                    session,
                    "rat",
                    MovementLocalPosition {
                        x: 1,
                        y: 0,
                        floor: 0,
                    },
                    None,
                    None,
                    0,
                )
                .unwrap();
            let root = GameplayDecisionRoot::from_bytes([7; 32]);
            let invisible = ConditionDefinition::new(
                "test.invisible",
                1,
                ConditionValues::Invisible {
                    duration_ms: 10_000,
                },
            )
            .unwrap();
            let facts = ApplicationFacts {
                now: 0,
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([6; 16]),
            };
            let plan = runtime
                .prepare_actor_condition(
                    creature,
                    None,
                    ActorConditionTransition::Apply {
                        definition: &invisible,
                        source: ConditionSource {
                            actor: creature,
                            session: None,
                            kind: ConditionSourceKind::SelfUse,
                        },
                        immunities: &[],
                        facts,
                    },
                    SemanticTimeMicros::from_micros(0),
                )
                .unwrap();
            runtime
                .commit_actor_condition(&plan, SemanticTimeMicros::from_micros(0))
                .unwrap();
            let before = runtime.companion_snapshot(creature).unwrap();
            let mut after = before.state.clone();
            after.conditions = runtime.actor_conditions(creature, None).unwrap().clone();
            let values = if agony {
                ConditionValues::Agony {
                    total_min: 100,
                    total_max: 100,
                    per_tick: 100,
                    interval_ms: 1000,
                    delayed: true,
                }
            } else {
                ConditionValues::DamageOverTime {
                    element: DotElement::Fire,
                    total_min: 100,
                    total_max: 100,
                    per_tick: 100,
                    interval_ms: 1000,
                    delayed: true,
                }
            };
            let damage = ConditionDefinition::new("test.damage", 1, values).unwrap();
            after
                .conditions
                .apply(&damage, None, ConditionSourceKind::Field, &[], &facts)
                .unwrap();
            runtime.compare_companion_state(&before, after).unwrap();
            let prepared = runtime
                .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
                .unwrap();
            assert!(
                runtime
                    .actor_conditions(creature, None)
                    .unwrap()
                    .active_at(ConditionType::Invisible.conflict_key(), 1_000_000)
                    .is_some()
            );
            let receipt = runtime.commit_creature_periodic_turn(prepared).unwrap();
            assert!(receipt.health_after < receipt.health_before);
            assert!(
                runtime
                    .actor_conditions(creature, None)
                    .unwrap()
                    .active_at(ConditionType::Invisible.conflict_key(), 1_000_000)
                    .is_none()
            );
            assert!(
                runtime
                    .companion_snapshot(creature)
                    .unwrap()
                    .state
                    .conditions
                    .active_at(ConditionType::Invisible.conflict_key(), 1_000_000)
                    .is_none()
            );
        }
    }

    #[test]
    fn a_periodic_hit_reveals_a_creature_with_timed_status_invisibility() {
        use super::super::runtime_actor_conditions::{ActorConditionTransition, ConditionSource};
        use oteryn_gameplay_domain::domain::condition::StatusKind;
        use oteryn_simulation_determinism::SemanticTimeMicros;
        let (mut runtime, player, session) = owner();
        let creature = runtime
            .create_companion(
                player,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let invisible = ConditionDefinition::new(
            "test.timed-invisible",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Invisible,
                duration_ms: 10_000,
            },
        )
        .unwrap();
        let now = SemanticTimeMicros::from_micros(0);
        let plan = runtime
            .prepare_actor_condition(
                creature,
                None,
                ActorConditionTransition::Apply {
                    definition: &invisible,
                    source: ConditionSource {
                        actor: creature,
                        session: None,
                        kind: ConditionSourceKind::SelfUse,
                    },
                    immunities: &[],
                    facts: ApplicationFacts {
                        now: 0,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: false,
                        decision_root: &GameplayDecisionRoot::from_bytes([7; 32]),
                        occurrence: DecisionOccurrenceId::from_bytes([6; 16]),
                    },
                },
                now,
            )
            .unwrap();
        runtime.commit_actor_condition(&plan, now).unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after.conditions = runtime.actor_conditions(creature, None).unwrap().clone();
        runtime.compare_companion_state(&before, after).unwrap();
        install_dot(&mut runtime, creature, 100, 1);
        let at = 1_000_000;
        assert!(
            runtime
                .actor_conditions(creature, None)
                .unwrap()
                .invisible_at(at)
        );
        let prepared = runtime
            .stage_creature_periodic_turn(creature, at, TickFacts::default())
            .unwrap();
        let receipt = runtime.commit_creature_periodic_turn(prepared).unwrap();
        assert!(receipt.health_after < receipt.health_before);
        assert!(
            !runtime
                .actor_conditions(creature, None)
                .unwrap()
                .invisible_at(at)
        );
        assert!(
            !runtime
                .companion_snapshot(creature)
                .unwrap()
                .state
                .conditions
                .invisible_at(at)
        );
    }

    #[test]
    fn enrage_periodic_damage_matches_receipt_and_preserves_zero_damage_state() {
        use super::super::soulpit::{SoulpitBossState, SoulpitCreatureTag};
        use oteryn_gameplay_domain::domain::soulpit::{BossAbility, SoulpitStack};
        use oteryn_simulation_determinism::SemanticTimeMicros;
        for (agony, damage) in [
            (false, 1),
            (false, 10),
            (true, 10),
            (false, 1000),
            (true, 1000),
        ] {
            let (mut runtime, owner, session) = owner();
            let creature = runtime
                .create_companion(
                    owner,
                    session,
                    "rat",
                    MovementLocalPosition {
                        x: 1,
                        y: 0,
                        floor: 0,
                    },
                    None,
                    None,
                    0,
                )
                .unwrap();
            let index = runtime
                .carrier
                .validate_ref(&runtime.continuity, creature.0)
                .unwrap();
            let Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } = &mut runtime.carrier.slots[index]
            else {
                unreachable!()
            };
            *health = 30;
            spell_combat.maximum_health = 147;
            spell_combat.soulpit = Some(SoulpitCreatureTag {
                handoff_id: id(7),
                wave: 4,
                monster_id: 7,
                stack: SoulpitStack::Boss,
                is_summon: false,
                boss: Some(SoulpitBossState {
                    ability: BossAbility::Enrage,
                    next_oppressor_at_micros: 0,
                    ordinal: 0,
                }),
            });
            if agony {
                let before = runtime.companion_snapshot(creature).unwrap();
                let mut after = before.state.clone();
                let definition = ConditionDefinition::new(
                    "test.agony",
                    1,
                    ConditionValues::Agony {
                        total_min: damage,
                        total_max: damage,
                        per_tick: damage,
                        interval_ms: 1000,
                        delayed: true,
                    },
                )
                .unwrap();
                after
                    .conditions
                    .apply(
                        &definition,
                        None,
                        ConditionSourceKind::Field,
                        &[],
                        &ApplicationFacts {
                            now: 0,
                            base_speed: 220,
                            mana_shield_capacity: 0,
                            target_reentry_protected: false,
                            source_reentry_protected: false,
                            target_is_player: false,
                            decision_root: &GameplayDecisionRoot::from_bytes([7; 32]),
                            occurrence: DecisionOccurrenceId::from_bytes([5; 16]),
                        },
                    )
                    .unwrap();
                runtime.compare_companion_state(&before, after).unwrap();
            } else {
                install_dot(&mut runtime, creature, damage, 1);
            }
            let ordinal_before = if damage == 1 {
                let Slot::CreatureOccupied {
                    health, committed, ..
                } = &mut runtime.carrier.slots[index]
                else {
                    unreachable!()
                };
                *health = 73;
                let ordinal = committed.next_ordinal;
                let invisible = ConditionDefinition::new(
                    "test.enrage.invisible",
                    1,
                    ConditionValues::Invisible { duration_ms: 3000 },
                )
                .unwrap();
                let now = SemanticTimeMicros::from_micros(0);
                let plan = runtime
                    .prepare_actor_condition(
                        creature,
                        None,
                        ActorConditionTransition::Apply {
                            definition: &invisible,
                            source: ConditionSource {
                                actor: creature,
                                session: None,
                                kind: ConditionSourceKind::SelfUse,
                            },
                            immunities: &[],
                            facts: ApplicationFacts {
                                now: 0,
                                base_speed: 220,
                                mana_shield_capacity: 0,
                                target_reentry_protected: false,
                                source_reentry_protected: false,
                                target_is_player: false,
                                decision_root: &GameplayDecisionRoot::from_bytes([7; 32]),
                                occurrence: DecisionOccurrenceId::from_bytes([6; 16]),
                            },
                        },
                        now,
                    )
                    .unwrap();
                runtime.commit_actor_condition(&plan, now).unwrap();
                assert!(
                    runtime
                        .actor_conditions(creature, None)
                        .unwrap()
                        .invisible_at(1_000_000)
                );
                Some(ordinal)
            } else {
                None
            };
            let turn = runtime
                .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
                .unwrap();
            let receipt = runtime.commit_creature_periodic_turn(turn).unwrap();
            if let Some(ordinal) = ordinal_before {
                assert_eq!(receipt.health_after, 73);
                assert_eq!(receipt.impacts.len(), 1);
                assert_eq!(receipt.impacts[0].damage, 0);
                assert_eq!(receipt.impacts[0].tick_index, 0);
                assert!(
                    runtime
                        .actor_conditions(creature, None)
                        .unwrap()
                        .invisible_at(1_000_000)
                );
                let Slot::CreatureOccupied { committed, .. } = &runtime.carrier.slots[index] else {
                    unreachable!()
                };
                assert_eq!(committed.next_ordinal, ordinal);
                continue;
            }
            if damage == 10 {
                assert_eq!(receipt.health_after, 24, "Enrage resolves each tick once");
                assert_eq!(receipt.impacts.iter().map(|i| i.damage).sum::<u64>(), 6);
                continue;
            }
            assert_eq!(receipt.health_after, 0);
            assert_eq!(receipt.impacts.iter().map(|i| i.damage).sum::<u64>(), 30);
            let mut death = runtime.borrow_combat_death();
            let lethal = death.committed_lethal_receipt(creature).unwrap();
            death.project_committed_lethal(lethal).unwrap();
        }
    }

    #[test]
    fn empty_periodic_turns_preserve_work_stamps_and_the_census_marks_clock_regression() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        assert!(!runtime.has_creature_periodic_state(creature));
        let census = runtime.creature_periodic_census(100);
        assert_eq!(census.len(), 1, "the player is no creature");
        assert_eq!(census[0].actor, creature);
        assert!(!census[0].periodic && census[0].accepts_time);
        let untouched = runtime.companion_snapshot(creature).unwrap();
        let before = runtime.issue_owner_work().unwrap();
        runtime.pass_empty_creature_periodic_turns(3).unwrap();
        assert_eq!(
            runtime.issue_owner_work().unwrap().ordinal().get(),
            before.ordinal().get() + 4
        );
        assert_eq!(runtime.companion_snapshot(creature).unwrap(), untouched);
        // A field turn at 100 moves the creature's own clock; 99 is then in its past.
        runtime
            .apply_creature_periodic_turn_with_sources(
                creature,
                100,
                TickFacts::default(),
                &mut |_, _, _| Ok(None),
            )
            .unwrap();
        assert!(!runtime.creature_periodic_census(99)[0].accepts_time);
        assert!(runtime.creature_periodic_census(100)[0].accepts_time);
    }

    #[test]
    fn stationary_field_control_changes_do_not_reapply_or_reset_ticks() {
        use oteryn_gameplay_foundation::foundation::condition::ConditionLineage;
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let mut field = CreatureFieldEntry {
            definition: ConditionDefinition::new(
                "test.field",
                1,
                ConditionValues::DamageOverTime {
                    element: DotElement::Fire,
                    total_min: 10,
                    total_max: 10,
                    per_tick: 1,
                    interval_ms: 1000,
                    delayed: false,
                },
            )
            .unwrap(),
            source: Some(owner),
            lineage: Some(ConditionLineage {
                source_character: id(9),
                source_session: id(4),
                source_lease_generation: 1,
                source_actor_placement: owner.placement_identity(),
                source_scope_generation: runtime.binding().scope_generation().get(),
                source_content_digest: runtime.content_pin().server_artifact_digest(),
                source_catalog_digest: [1; 32],
                source_creation_command: 1,
            }),
            occurrence: DecisionOccurrenceId::from_bytes([1; 16]),
        };
        runtime
            .commit_creature_field_entry(creature, 0, Some(&field))
            .unwrap();
        assert!(runtime.has_creature_periodic_state(creature));
        assert!(runtime.creature_periodic_census(0)[0].periodic);
        let original = runtime.companion_snapshot(creature).unwrap();
        let source = field.source.take();
        let lineage = field.lineage.take();
        runtime
            .commit_creature_field_entry(creature, 100, Some(&field))
            .unwrap();
        assert_eq!(runtime.companion_snapshot(creature).unwrap(), original);
        field.source = source;
        field.lineage = lineage;
        runtime
            .commit_creature_field_entry(creature, 200, Some(&field))
            .unwrap();
        assert_eq!(runtime.companion_snapshot(creature).unwrap(), original);
    }

    #[test]
    fn stationary_creature_admits_new_and_replaced_fields_once_per_field_identity() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        runtime
            .commit_creature_field_entry(creature, 0, None)
            .unwrap();
        for identity in 1..=2 {
            let definition = ConditionDefinition::new(
                &format!("test.field.{identity}"),
                1,
                ConditionValues::DamageOverTime {
                    element: DotElement::Fire,
                    total_min: 10,
                    total_max: 10,
                    per_tick: 1,
                    interval_ms: 1000,
                    delayed: false,
                },
            )
            .unwrap();
            let field = CreatureFieldEntry {
                definition: definition.clone(),
                source: None,
                lineage: None,
                occurrence: DecisionOccurrenceId::from_bytes([identity; 16]),
            };
            runtime
                .commit_creature_field_entry(creature, u64::from(identity), Some(&field))
                .unwrap();
            let current = runtime.companion_snapshot(creature).unwrap();
            assert!(
                current
                    .state
                    .conditions
                    .instances()
                    .iter()
                    .any(|i| i.definition() == &definition)
            );
            runtime
                .commit_creature_field_entry(creature, u64::from(identity) + 1, Some(&field))
                .unwrap();
            assert_eq!(runtime.companion_snapshot(creature).unwrap(), current);
        }
    }

    #[test]
    fn armed_magnolia_revives_on_first_lethal_periodic_tick_and_dies_after_its_burst() {
        let mut magnolia = policy("rat");
        magnolia.maximum_health = 60_000;
        let (mut runtime, owner, session) = owner_with(magnolia);
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let index = runtime
            .carrier
            .validate_ref(&runtime.continuity, creature.0)
            .unwrap();
        let Slot::CreatureOccupied { spell_combat, .. } = &mut runtime.carrier.slots[index] else {
            unreachable!()
        };
        spell_combat.moonsnow = super::super::moonsnow::Revival::FirstLife;
        install_dot(&mut runtime, creature, 100_000, 3);
        let tick = |runtime: &mut ChannelRuntimeV1, at_us| {
            let prepared = runtime
                .stage_creature_periodic_turn(creature, at_us, TickFacts::default())
                .unwrap();
            runtime.commit_creature_periodic_turn(prepared).unwrap()
        };
        let revived = tick(&mut runtime, 1_000_000);
        assert_eq!(revived.health_after, super::super::moonsnow::REVIVED_HEALTH);
        assert!(runtime.moonsnow_revival_due(creature));
        let owed = tick(&mut runtime, 2_000_000);
        assert_eq!(owed.health_after, super::super::moonsnow::REVIVED_HEALTH);
        runtime.finish_moonsnow_revival(creature);
        let lethal = tick(&mut runtime, 3_000_000);
        assert_eq!(lethal.health_after, 0);
    }

    #[test]
    fn lethal_periodic_tick_evicts_safe_history_and_preserves_original_candidate() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let character = CharacterId::decode(&id(9)).unwrap();
        runtime
            .bind_attacker_lease(owner, session, CharacterLease::new(character, 1).unwrap())
            .unwrap();
        for sequence in 1..=16 {
            runtime
                .commit_source_damage(
                    creature,
                    owner,
                    session,
                    b"test.history",
                    sequence,
                    1,
                    sequence,
                )
                .unwrap();
        }
        install_dot(&mut runtime, creature, 1000, 1);
        let before = runtime.companion_snapshot(creature).unwrap();
        let prepared = runtime
            .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
            .unwrap();
        assert_eq!(runtime.companion_snapshot(creature).unwrap(), before);
        let receipt = runtime.commit_creature_periodic_turn(prepared).unwrap();
        assert_eq!(receipt.health_after, 0);
        let mut owner = runtime.borrow_combat_death();
        let lethal = owner.committed_lethal_receipt(creature).unwrap();
        owner.project_committed_lethal(lethal).unwrap();
    }

    #[test]
    fn player_periodic_dot_and_agony_damage_updates_reward_and_current_session_shares_once() {
        for agony in [false, true] {
            let (mut runtime, owner, session) = owner();
            let creature = runtime
                .create_companion(
                    owner,
                    session,
                    "rat",
                    MovementLocalPosition {
                        x: 1,
                        y: 0,
                        floor: 0,
                    },
                    None,
                    None,
                    0,
                )
                .unwrap();
            let character = CharacterId::decode(&id(9)).unwrap();
            runtime
                .bind_attacker_lease(owner, session, CharacterLease::new(character, 1).unwrap())
                .unwrap();
            let before = runtime.companion_snapshot(creature).unwrap();
            let mut after = before.state.clone();
            let values = if agony {
                ConditionValues::Agony {
                    total_min: 100,
                    total_max: 100,
                    per_tick: 100,
                    interval_ms: 1000,
                    delayed: true,
                }
            } else {
                ConditionValues::DamageOverTime {
                    element: DotElement::Fire,
                    total_min: 100,
                    total_max: 100,
                    per_tick: 100,
                    interval_ms: 1000,
                    delayed: true,
                }
            };
            let definition = ConditionDefinition::new("test.player.dot", 1, values).unwrap();
            let root = GameplayDecisionRoot::from_bytes([7; 32]);
            after
                .conditions
                .apply(
                    &definition,
                    Some(owner),
                    ConditionSourceKind::Player,
                    &[],
                    &ApplicationFacts {
                        now: 0,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: false,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([7; 16]),
                    },
                )
                .unwrap();
            runtime.compare_companion_state(&before, after).unwrap();
            let mut source = |r: &ChannelRuntimeV1, actor: ExactActorRef, _: u64| {
                r.player_control_facts(actor, session)?;
                r.bound_attacker_lease(actor, session)?;
                Ok(Some(100))
            };
            let receipt = runtime
                .apply_creature_periodic_turn_with_sources(
                    creature,
                    1_000_000,
                    TickFacts::default(),
                    &mut source,
                )
                .unwrap();
            let damage = receipt.impacts.iter().map(|i| i.damage).sum::<u64>();
            assert!(damage > 0);
            runtime
                .apply_creature_periodic_turn_with_sources(
                    creature,
                    1_000_000,
                    TickFacts::default(),
                    &mut source,
                )
                .unwrap();
            let view = runtime.borrow_combat_death();
            let shares = view.reward_damage_shares(creature).unwrap();
            assert_eq!(shares.len(), 1);
            assert_eq!(shares[0].character, character);
            assert_eq!(shares[0].total, damage);
            let current = view.current_session_damage_shares(creature).unwrap();
            assert_eq!(current.len(), 1);
            assert_eq!(current[0].total, damage);
        }
    }

    /// Crystal creature.cpp:1205-1250: the ticks of a summon count for its master as its hits do.
    #[test]
    fn the_ticks_of_a_summon_give_its_master_the_share_of_a_summon() {
        let (mut runtime, owner, session) = owner();
        let mut summon = |x| {
            let at = MovementLocalPosition { x, y: 0, floor: 0 };
            runtime
                .create_companion(owner, session, "rat", at, None, None, 0)
                .unwrap()
        };
        let (biter, bitten) = (summon(1), summon(2));
        let character = CharacterId::decode(&id(9)).unwrap();
        runtime
            .bind_attacker_lease(owner, session, CharacterLease::new(character, 1).unwrap())
            .unwrap();
        let before = runtime.companion_snapshot(bitten).unwrap();
        let mut after = before.state.clone();
        let definition = ConditionDefinition::new(
            "test.summon.dot",
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Fire,
                total_min: 100,
                total_max: 100,
                per_tick: 100,
                interval_ms: 1000,
                delayed: true,
            },
        )
        .unwrap();
        after
            .conditions
            .apply(
                &definition,
                Some(biter),
                ConditionSourceKind::Creature,
                &[],
                &ApplicationFacts {
                    now: 0,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &GameplayDecisionRoot::from_bytes([7; 32]),
                    occurrence: DecisionOccurrenceId::from_bytes([7; 16]),
                },
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
        let mut source = |_: &ChannelRuntimeV1, _: ExactActorRef, _: u64| Ok(None);
        let receipt = runtime
            .apply_creature_periodic_turn_with_sources(
                bitten,
                1_000_000,
                TickFacts::default(),
                &mut source,
            )
            .unwrap();
        let damage = receipt.impacts.iter().map(|i| i.damage).sum::<u64>();
        assert!(damage > 0);
        let shares = runtime
            .borrow_combat_death()
            .reward_damage_shares(bitten)
            .unwrap();
        assert_eq!(shares.len(), 1);
        assert_eq!(shares[0].character, character);
        assert_eq!((shares[0].total, shares[0].summon), (damage, damage));
    }

    #[test]
    fn lethal_periodic_projection_retains_original_owner_timestamp() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        install_dot(&mut runtime, creature, 1000, 1);
        let prepared = runtime
            .stage_creature_periodic_turn(creature, 1_234_567, TickFacts::default())
            .unwrap();
        runtime.commit_creature_periodic_turn(prepared).unwrap();
        let mut view = runtime.borrow_combat_death();
        let lethal = view.committed_lethal_receipt(creature).unwrap();
        view.project_committed_lethal(lethal).unwrap();
        assert_eq!(view.projected_death_at_ms(creature).unwrap(), Some(1234));
    }

    #[test]
    fn agony_on_a_creature_ticks_raw_damage_past_mitigation_and_resistance() {
        let mut tough = policy("rat");
        tough.mitigation = Some(CreatureExactRatio {
            numerator: 30,
            denominator: 1,
        });
        let (mut runtime, owner, session) = owner_with(tough);
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        let definition = ConditionDefinition::new(
            "test.source.agony",
            1,
            ConditionValues::Agony {
                total_min: 300,
                total_max: 300,
                per_tick: 100,
                interval_ms: 1000,
                delayed: true,
            },
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        after
            .conditions
            .apply(
                &definition,
                None,
                ConditionSourceKind::Field,
                &[],
                &ApplicationFacts {
                    now: 0,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([5; 16]),
                },
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
        for second in 1..=3 {
            let prepared = runtime
                .stage_creature_periodic_turn(creature, second * 1_000_000, TickFacts::default())
                .unwrap();
            let result = runtime.commit_creature_periodic_turn(prepared).unwrap();
            assert_eq!(result.health_before - result.health_after, 100);
        }
        let current = runtime.companion_snapshot(creature).unwrap();
        assert_eq!(current.health, 512);
        assert!(current.state.conditions.instances().is_empty());
    }
    #[test]
    fn physical_dot_more_than_sixteen_pulses_uses_actual_store_and_refuses_stale_tick_seal() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        install_dot(&mut runtime, creature, 1, 20);
        let first = runtime
            .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
            .unwrap();
        let stale = runtime
            .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
            .unwrap();
        let result = runtime.commit_creature_periodic_turn(first).unwrap();
        assert_eq!((result.health_before, result.health_after), (812, 811));
        assert_eq!(result.ticks.len(), 1);
        assert!(runtime.commit_creature_periodic_turn(stale).is_err());
        for second in 2..=20 {
            let prepared = runtime
                .stage_creature_periodic_turn(creature, second * 1_000_000, TickFacts::default())
                .unwrap();
            runtime.commit_creature_periodic_turn(prepared).unwrap();
        }
        let current = runtime.companion_snapshot(creature).unwrap();
        assert_eq!(current.health, 792);
        assert!(current.state.conditions.instances().is_empty());
    }
    #[test]
    fn actual_periodic_lethal_tick_retains_genuine_corpse_receipt_without_wire_command() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        install_dot(&mut runtime, creature, 1000, 1);
        let prepared = runtime
            .stage_creature_periodic_turn(creature, 1_000_000, TickFacts::default())
            .unwrap();
        let receipt = runtime.commit_creature_periodic_turn(prepared).unwrap();
        assert_eq!(receipt.health_after, 0);
        assert!(
            runtime
                .borrow_combat_death()
                .committed_lethal_receipt(creature)
                .is_ok()
        );
        assert!(
            runtime
                .stage_creature_periodic_turn(creature, 2_000_000, TickFacts::default())
                .is_err()
        );
    }
    #[test]
    fn periodic_source_policy_finisher_uses_mitigation_resistance_and_refuses_unknown() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        install_dot(&mut runtime, creature, 100, 1);
        let mut target = runtime.companion_snapshot(creature).unwrap();
        let tick = target
            .state
            .conditions
            .take_due(1_000_000, TickFacts::default())
            .remove(0);
        let mut policy = (*target.state.policy).clone();
        policy.mitigation = Some(CreatureExactRatio {
            numerator: 10,
            denominator: 1,
        });
        policy.resistances = vec![super::super::runtime_actor_companion::CreatureResistance {
            damage_type: "fire".into(),
            percent: CreatureExactRatio {
                numerator: 50,
                denominator: 1,
            },
        }];
        target.state.policy = std::sync::Arc::new(policy.clone());
        assert_eq!(
            finish_unattributed_condition_tick(&target, &tick, 100, 1_000_000).unwrap(),
            45
        );
        policy.mitigation = None;
        target.state.policy = std::sync::Arc::new(policy.clone());
        assert!(finish_unattributed_condition_tick(&target, &tick, 100, 1_000_000).is_err());
        policy.healing_from_damage =
            vec![super::super::runtime_actor_companion::CreatureResistance {
                damage_type: "fire".into(),
                percent: CreatureExactRatio {
                    numerator: 300,
                    denominator: 1,
                },
            }];
        policy.mitigation = Some(CreatureExactRatio {
            numerator: 10,
            denominator: 1,
        });
        target.state.policy = std::sync::Arc::new(policy.clone());
        assert_eq!(
            finish_unattributed_condition_tick(&target, &tick, 100, 1_000_000).unwrap(),
            45,
            "actual source-free condition damage ignores healingMap without attacker"
        );
        policy.damage_immunities.push("fire".into());
        target.state.policy = std::sync::Arc::new(policy);
        assert_eq!(
            finish_unattributed_condition_tick(&target, &tick, 100, 1_000_000).unwrap(),
            0
        );
        let mut known_source = tick;
        known_source.provenance.source = Some(owner);
        assert!(
            finish_unattributed_condition_tick(&target, &known_source, 100, 1_000_000).is_err()
        );
    }
}

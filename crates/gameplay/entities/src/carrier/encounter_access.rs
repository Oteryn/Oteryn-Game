//! Generic owner operations used by encounter rules in the runtime layer.
use super::*;
use crate::SourceStepCommitProof;
#[path = "encounter_defenders.rs"]
mod encounter_defenders;
pub use encounter_defenders::EncounterDefenders;

pub type EncounterHealProjection = (Vec<(ExactActorRef, String, u64, u64)>, Vec<usize>);

/// Native encounter prepared under the exclusive owner borrow. Dropping it
/// leaves the original carrier intact, including movements and actor slots.
pub struct StagedQuestEncounter<'owner, T> {
    runtime: &'owner mut ChannelRuntimeV1,
    carrier: ChannelActorCarrier,
    output: (Vec<MovementPositionSnapshot>, T),
}

/// A dropped command releases its actor fences immediately. Recycle its detached
/// free-list prefix at an owner boundary, preserving burned IDs.
#[derive(Debug, Clone)]
pub(super) struct ReservedEncounterSlots {
    owner: std::sync::Weak<()>,
    occupied: Vec<usize>,
    vacant: Vec<(u32, u64)>,
}

impl PartialEq for ReservedEncounterSlots {
    fn eq(&self, other: &Self) -> bool {
        self.owner.ptr_eq(&other.owner)
            && self.occupied == other.occupied
            && self.vacant == other.vacant
    }
}

impl Eq for ReservedEncounterSlots {}

impl ChannelActorCarrier {
    pub(super) fn encounter_slot_reserved(&self, index: usize) -> bool {
        self.encounter_reservation
            .as_ref()
            .is_some_and(|held| held.owner.strong_count() != 0 && held.occupied.contains(&index))
    }

    pub(super) fn reclaim_abandoned_encounter_slots(&mut self) {
        if self
            .encounter_reservation
            .as_ref()
            .is_some_and(|held| held.owner.strong_count() == 0)
        {
            self.release_encounter_slots(false);
        }
    }

    fn release_encounter_slots(&mut self, restaging: bool) {
        if let Some(held) = self.encounter_reservation.take() {
            for (index, original_generation) in held.vacant.into_iter().rev() {
                self.slots[index as usize] = Slot::VacantReusable {
                    generation: if restaging {
                        original_generation
                    } else {
                        original_generation + 1
                    },
                    next_free: self.free_head,
                };
                self.free_head = Some(index);
            }
        }
    }
}

pub struct ReservedQuestEncounter {
    binding: ScopeRuntimeAssignmentBinding,
    activation: u64,
    owner: std::sync::Arc<()>,
}

impl ChannelRuntimeV1 {
    pub fn reclaim_abandoned_quest_encounter(&mut self) {
        self.carrier.reclaim_abandoned_encounter_slots();
    }
}

impl ReservedQuestEncounter {
    /// Repeat the native room checks against the live world with the exact reserved
    /// spawn identities at the free head. Roll back the generation claims on refusal.
    pub fn publish(
        &self,
        runtime: &mut ChannelRuntimeV1,
        publish: impl FnOnce(&mut ChannelRuntimeV1) -> bool,
    ) -> bool {
        if runtime.owner_fence().is_err()
            || runtime.binding() != self.binding
            || runtime.content_pin().activation_sequence() != self.activation
            || !runtime
                .carrier
                .encounter_reservation
                .as_ref()
                .is_some_and(|held| held.owner.ptr_eq(&std::sync::Arc::downgrade(&self.owner)))
        {
            return false;
        }
        let before = runtime.carrier.clone();
        runtime.carrier.release_encounter_slots(true);
        if publish(runtime) {
            return true;
        }
        runtime.carrier = before;
        false
    }
}

#[derive(Debug)]
struct EncounterArea {
    participants: Vec<ExactActorRef>,
    low: MovementLocalPosition,
    high: MovementLocalPosition,
}

impl EncounterArea {
    fn overlaps(&self, other: &Self) -> bool {
        self.participants
            .iter()
            .any(|actor| other.participants.contains(actor))
            || (self.low.floor == other.low.floor
                && self.low.x <= other.high.x
                && other.low.x <= self.high.x
                && self.low.y <= other.high.y
                && other.low.y <= self.high.y)
    }
}

/// The runtime retains the identities to retire even if the delivery is cancelled.
#[derive(Debug, Clone)]
pub(super) struct EncounterSpawnClaim {
    lifetime: std::sync::Weak<EncounterArea>,
    actors: Vec<ExactActorRef>,
}
impl PartialEq for EncounterSpawnClaim {
    fn eq(&self, other: &Self) -> bool {
        self.actors == other.actors && self.lifetime.ptr_eq(&other.lifetime)
    }
}
impl Eq for EncounterSpawnClaim {}

pub struct EncounterSpawnReservation {
    area: Arc<EncounterArea>,
    actors: Vec<ExactActorRef>,
    binding: ScopeRuntimeAssignmentBinding,
}

impl ChannelActorCarrier {
    pub(super) fn release_abandoned_encounter_spawns(&mut self) {
        let mut index = 0;
        while index < self.encounter_spawn_claims.len() {
            if self.encounter_spawn_claims[index].lifetime.strong_count() == 0 {
                let claim = self.encounter_spawn_claims.swap_remove(index);
                for actor in claim.actors {
                    self.return_encounter_slot(actor, false);
                }
            } else {
                index += 1;
            }
        }
    }

    fn return_encounter_slot(&mut self, actor: ExactActorRef, for_replay: bool) {
        let raw = actor.actor_local_id() - 1;
        if matches!(self.slots[raw as usize], Slot::CreatureReserved {generation, ..}
            if generation == actor.actor_local_generation())
        {
            self.slots[raw as usize] = Slot::VacantReusable {
                generation: actor.actor_local_generation() - u64::from(for_replay),
                next_free: self.free_head,
            };
            self.free_head = Some(raw);
            self.unindex_occupied(raw);
        }
    }
}

impl EncounterSpawnReservation {
    pub fn actors(&self) -> &[ExactActorRef] {
        &self.actors
    }

    pub fn cancel(self, runtime: &mut ChannelRuntimeV1) {
        drop(self);
        runtime.carrier.release_abandoned_encounter_spawns();
    }

    /// Replay the encounter against the current owner. Only this synchronous turn
    /// may allocate the reserved identities. On refusal their generations retire.
    pub fn publish<R>(
        self,
        runtime: &mut ChannelRuntimeV1,
        install: impl FnOnce(&mut ChannelRuntimeV1, &[ExactActorRef]) -> R,
    ) -> Result<R, CarrierError> {
        runtime.owner_fence()?;
        if runtime.binding() != self.binding {
            return Err(CarrierError::PlanConflict);
        }
        let token = Arc::downgrade(&self.area);
        let claims = &runtime.carrier.encounter_spawn_claims;
        if !claims.iter().any(|claim| claim.lifetime.ptr_eq(&token)) {
            return Err(CarrierError::PlanConflict);
        }
        for actor in &self.actors {
            let index = (actor.actor_local_id() - 1) as usize;
            if !matches!(runtime.carrier.slots[index], Slot::CreatureReserved { generation, .. }
                if generation == actor.actor_local_generation())
            {
                return Err(CarrierError::PlanConflict);
            }
        }
        // Dropping a different USE can release other slots. Keep its reservation
        // alive for this turn so the allocator takes our replay slots in order.
        let _live_claims: Vec<_> = claims
            .iter()
            .filter_map(|claim| claim.lifetime.upgrade())
            .collect();
        runtime.carrier.release_abandoned_encounter_spawns();
        runtime
            .carrier
            .encounter_spawn_claims
            .retain(|claim| !claim.lifetime.ptr_eq(&token));
        for actor in self.actors.iter().rev() {
            runtime.carrier.return_encounter_slot(*actor, true);
        }
        let replay = ReplaySlots {
            runtime,
            actors: &self.actors,
        };
        Ok(install(replay.runtime, replay.actors))
    }
}

/// A refused or unwound replay must still retire every exposed identity.
struct ReplaySlots<'a> {
    runtime: &'a mut ChannelRuntimeV1,
    actors: &'a [ExactActorRef],
}
impl Drop for ReplaySlots<'_> {
    fn drop(&mut self) {
        for actor in self.actors {
            let index = (actor.actor_local_id() - 1) as usize;
            if let Slot::VacantReusable { generation, .. } = &mut self.runtime.carrier.slots[index]
            {
                *generation = (*generation).max(actor.actor_local_generation());
            }
        }
    }
}

impl<T> StagedQuestEncounter<'_, T> {
    pub fn reserve_spawns(
        self,
        owner: ExactActorRef,
        session: GameSessionId,
        actors: Vec<ExactActorRef>,
        participants: Vec<ExactActorRef>,
        low: MovementLocalPosition,
        high: MovementLocalPosition,
    ) -> Result<EncounterSpawnReservation, CarrierError> {
        let runtime = self.runtime;
        runtime.owner_fence()?;
        let area = Arc::new(EncounterArea {
            participants,
            low,
            high,
        });
        if runtime
            .carrier
            .encounter_spawn_claims
            .iter()
            .filter_map(|claim| claim.lifetime.upgrade())
            .any(|held| area.overlaps(&held))
        {
            return Err(CarrierError::PlanConflict);
        }
        runtime
            .carrier
            .encounter_spawn_claims
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        let mut claimed = Vec::new();
        claimed
            .try_reserve(actors.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        let reserved = actors.iter().try_for_each(|actor| {
            let index = runtime.carrier.validate_ref(&runtime.continuity, actor.0)?;
            let slot = &self.carrier.slots[index];
            if !matches!(slot, Slot::CreatureOccupied { generation, .. } if *generation == actor.actor_local_generation())
                || !matches!(runtime.carrier.slots[index], Slot::VacantReusable { .. })
            {
                return Err(CarrierError::PlanConflict);
            }
            runtime.carrier.reserve_planned_creature_slot(
                &runtime.continuity, *actor, owner, session, &mut Some(Box::new(slot.clone())),
            )?;
            claimed.push(*actor);
            Ok(())
        });
        if let Err(error) = reserved {
            for actor in claimed {
                runtime.carrier.return_encounter_slot(actor, false);
            }
            return Err(error);
        }
        runtime
            .carrier
            .encounter_spawn_claims
            .push(EncounterSpawnClaim {
                lifetime: Arc::downgrade(&area),
                actors: claimed,
            });
        Ok(EncounterSpawnReservation {
            area,
            actors,
            binding: runtime.binding(),
        })
    }
}

impl<'owner, T> StagedQuestEncounter<'owner, T> {
    pub(super) fn new(
        runtime: &'owner mut ChannelRuntimeV1,
        carrier: ChannelActorCarrier,
        output: (Vec<MovementPositionSnapshot>, T),
    ) -> Self {
        Self {
            runtime,
            carrier,
            output,
        }
    }

    /// Keep an identity used by a durable write retired even if staging is dropped.
    /// Only the generation advances in the live carrier; the slot remains vacant.
    pub fn retain_spawn_generation(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let index = self
            .carrier
            .validate_ref(&self.runtime.continuity, actor.0)?;
        let Slot::VacantReusable { generation, .. } = &mut self.runtime.carrier.slots[index] else {
            return Err(CarrierError::PlanConflict);
        };
        let staged_generation = actor.actor_local_generation();
        if generation.checked_add(1) != Some(staged_generation) {
            return Err(CarrierError::PlanConflict);
        }
        *generation = staged_generation;
        Ok(())
    }

    pub fn prepared(&self) -> &T {
        &self.output.1
    }

    /// Observe the original owner before the staged replacement is published.
    pub fn retains_creature(&self, actor: ExactActorRef) -> bool {
        self.runtime.contains_live_creature(actor) || self.runtime.corpse_projection_pinned(actor)
    }

    pub fn reserve(self) -> Result<ReservedQuestEncounter, CarrierError> {
        let binding = self.runtime.binding();
        let activation = self.runtime.content_pin().activation_sequence();
        let live = &mut self.runtime.carrier;
        if live.encounter_reservation.is_some() {
            return Err(CarrierError::PlanConflict);
        }
        let occupied = live
            .occupied
            .iter()
            .map(|&slot| slot as usize)
            .filter(|&index| live.slots[index] != self.carrier.slots[index])
            .collect();
        let mut vacant = Vec::new();
        let mut head = live.free_head;
        while let Some(index) = head {
            let Slot::CreatureOccupied { generation, .. } = &self.carrier.slots[index as usize]
            else {
                break;
            };
            let Slot::VacantReusable {
                generation: original,
                next_free,
            } = live.slots[index as usize]
            else {
                return Err(CarrierError::PlanConflict);
            };
            if original.checked_add(1) != Some(*generation) {
                return Err(CarrierError::PlanConflict);
            }
            vacant.push((index, original));
            head = next_free;
        }
        let owner = std::sync::Arc::new(());
        live.free_head = head;
        live.encounter_reservation = Some(ReservedEncounterSlots {
            owner: std::sync::Arc::downgrade(&owner),
            occupied,
            vacant,
        });
        Ok(ReservedQuestEncounter {
            binding,
            activation,
            owner,
        })
    }

    pub fn publish(
        self,
    ) -> (
        &'owner mut ChannelRuntimeV1,
        (Vec<MovementPositionSnapshot>, T),
    ) {
        self.runtime.carrier = self.carrier;
        (self.runtime, self.output)
    }
}

/// Runtime-owned encounter state. The carrier calls these at the existing damage,
/// heal and corpse-publication boundaries, while holding the same owner borrow.
pub trait EncounterHooks: std::fmt::Debug + Send + Sync + std::any::Any {
    fn clone_hooks(&self) -> Box<dyn EncounterHooks>;
    fn eq_hooks(&self, other: &dyn EncounterHooks) -> bool;
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    fn contains(&self, actor: ExactActorRef) -> bool;
    /// Hooks installed by the current phase owner may handle a melee or staged spell
    /// commit whose carrier has already checked its caller and target generations.
    fn supports_local_damage(&self, _: ExactActorRef) -> bool {
        false
    }
    fn linked_members(&self, _: ExactActorRef) -> Option<[ExactActorRef; 4]> {
        None
    }
    #[allow(clippy::too_many_arguments)]
    fn damage(
        &self,
        carrier: &mut ChannelActorCarrier,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
        command: OwnerDamageCommand<'_>,
        attacker: Option<AttackerCommand>,
        fail: bool,
        pin: Option<&ChannelContentPin>,
        max_sub_ordinal: Option<u16>,
        now_ms: Option<u64>,
    ) -> Option<Result<OwnerDamageResult, CarrierError>>;
    fn projected_death(&mut self, actor: ExactActorRef, death: CreatureDeathOccurrenceKey);
    fn expand_heals(
        &self,
        runtime: &ChannelRuntimeV1,
        requests: &[(ExactActorRef, String, u64, u64)],
    ) -> Result<EncounterHealProjection, CarrierError>;
}

impl Clone for Box<dyn EncounterHooks> {
    fn clone(&self) -> Self {
        self.clone_hooks()
    }
}
impl PartialEq for dyn EncounterHooks {
    fn eq(&self, other: &Self) -> bool {
        self.eq_hooks(other)
    }
}
impl Eq for dyn EncounterHooks {}

impl ChannelRuntimeV1 {
    /// Bind an exact roster to one health pool for the lifetime of those actors.
    /// The caller stages this with the encounter spawn under the runtime lock.
    pub fn link_encounter_health(&mut self, actors: &[ExactActorRef]) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let health = actors
            .first()
            .and_then(|actor| self.live_creature_health(*actor));
        if !(2..=16).contains(&actors.len())
            || health.is_none()
            || actors.iter().enumerate().any(|(index, actor)| {
                actors[..index].contains(actor)
                    || self.live_creature_health(*actor) != health
                    || self.carrier.linked_encounter_roster(*actor).is_some()
                    || self
                        .encounter_hooks()
                        .is_some_and(|hooks| hooks.contains(*actor))
            })
        {
            return Err(CarrierError::PlanConflict);
        }
        let mut groups = std::mem::take(&mut self.carrier.linked_encounter_health);
        groups.retain(|group| {
            group
                .iter()
                .any(|actor| self.contains_live_creature(*actor))
        });
        if groups.len() >= 64 {
            self.carrier.linked_encounter_health = groups;
            return Err(CarrierError::CapacityExceeded);
        }
        groups.push(actors.to_vec());
        self.carrier.linked_encounter_health = groups;
        Ok(())
    }
}

impl ChannelActorCarrier {
    pub(super) fn linked_encounter_roster(&self, actor: ExactActorRef) -> Option<&[ExactActorRef]> {
        self.linked_encounter_health
            .iter()
            .find(|group| group.contains(&actor))
            .map(Vec::as_slice)
    }
}

/// Multiple registered encounter rule owners can coexist on the same channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct EncounterHookSet(Vec<Box<dyn EncounterHooks>>);

impl EncounterHooks for EncounterHookSet {
    fn clone_hooks(&self) -> Box<dyn EncounterHooks> {
        Box::new(self.clone())
    }
    fn eq_hooks(&self, other: &dyn EncounterHooks) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn contains(&self, actor: ExactActorRef) -> bool {
        self.0.iter().any(|hook| hook.contains(actor))
    }
    fn supports_local_damage(&self, actor: ExactActorRef) -> bool {
        self.0
            .iter()
            .find(|hook| hook.contains(actor))
            .is_some_and(|hook| hook.supports_local_damage(actor))
    }
    fn linked_members(&self, actor: ExactActorRef) -> Option<[ExactActorRef; 4]> {
        self.0.iter().find_map(|hook| hook.linked_members(actor))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "existing encounter damage hook signature"
    )]
    fn damage(
        &self,
        carrier: &mut ChannelActorCarrier,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
        command: OwnerDamageCommand<'_>,
        attacker: Option<AttackerCommand>,
        fail: bool,
        pin: Option<&ChannelContentPin>,
        max_sub_ordinal: Option<u16>,
        now_ms: Option<u64>,
    ) -> Option<Result<OwnerDamageResult, CarrierError>> {
        self.0
            .iter()
            .find(|hook| hook.contains(ExactActorRef(actor)))?
            .damage(
                carrier,
                continuity,
                actor,
                command,
                attacker,
                fail,
                pin,
                max_sub_ordinal,
                now_ms,
            )
    }

    fn projected_death(&mut self, actor: ExactActorRef, death: CreatureDeathOccurrenceKey) {
        for hook in &mut self.0 {
            if hook.contains(actor) {
                hook.projected_death(actor, death);
            }
        }
    }

    fn expand_heals(
        &self,
        runtime: &ChannelRuntimeV1,
        requests: &[(ExactActorRef, String, u64, u64)],
    ) -> Result<EncounterHealProjection, CarrierError> {
        let mut requests = requests.to_vec();
        let mut indexes: Vec<_> = (0..requests.len()).collect();
        for hook in &self.0 {
            let (expanded, projection) = hook.expand_heals(runtime, &requests)?;
            for index in &mut indexes {
                *index = *projection.get(*index).ok_or(CarrierError::PlanConflict)?;
            }
            requests = expanded;
        }
        Ok((requests, indexes))
    }
}

impl ChannelActorCarrier {
    pub fn encounter_native_summon_role(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor: ExactActorRef,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        self.validate_summon_actor(continuity, actor)?;
        Ok(self.native_summons.child(actor).map(|link| link.parent))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_encounter_single_damage(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
        command: OwnerDamageCommand<'_>,
        attacker: Option<AttackerCommand>,
        fail: bool,
        max_sub_ordinal: Option<u16>,
        now_ms: Option<u64>,
    ) -> Result<OwnerDamageResult, CarrierError> {
        let (index, next, result) = self.prepare_creature_damage_inner_bounded(
            continuity,
            actor,
            command,
            attacker,
            fail,
            max_sub_ordinal,
            false,
            now_ms,
            false,
        )?;
        if let Some(next) = next {
            self.slots[index] = next;
        }
        Ok(result)
    }

    pub fn encounter_slots(&self) -> &[Slot] {
        &self.slots
    }
    pub fn encounter_actor_index(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
    ) -> Result<usize, CarrierError> {
        self.validate_ref(continuity, actor)
    }
    pub fn encounter_scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (self.runtime_scope, self.scope_generation)
    }
    pub fn encounter_is_native_summon(&self, actor: ExactActorRef) -> bool {
        self.is_native_summon(actor)
    }

    /// Stage all physical slots before publication. The rule owner rechecks its
    /// group and result invariants after staging; no write precedes that check.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_encounter_damage_batch<const N: usize, E: From<CarrierError>>(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actors: [ExactActorRef; N],
        keys: [&[u8]; N],
        command: OwnerDamageCommand<'_>,
        attacker: Option<AttackerCommand>,
        fail: bool,
        max_sub_ordinal: Option<u16>,
        now_ms: Option<u64>,
        validate: impl FnOnce(&Self, &[usize; N], &[OwnerDamageResult; N]) -> Result<(), E>,
    ) -> Result<[OwnerDamageResult; N], E> {
        let mut indexes = [0; N];
        let mut staged: [Option<Slot>; N] = std::array::from_fn(|_| None);
        let mut results = [OwnerDamageResult {
            applied: false,
            health_before: 0,
            health_after: 0,
        }; N];
        for i in 0..N {
            let (index, next, result) = self.prepare_creature_damage_inner_bounded(
                continuity,
                actors[i].0,
                OwnerDamageCommand {
                    target: keys[i],
                    occurrence: command.occurrence,
                    binding: command.binding,
                    damage: command.damage,
                },
                attacker,
                fail,
                max_sub_ordinal,
                false,
                now_ms,
                false,
            )?;
            indexes[i] = index;
            staged[i] = next;
            results[i] = result;
        }
        validate(self, &indexes, &results)?;
        for (index, next) in indexes.into_iter().zip(staged) {
            if let Some(next) = next {
                self.slots[index] = next;
            }
        }
        Ok(results)
    }
}

impl ChannelRuntimeV1 {
    /// Bind or release a phase threshold on the current live incarnation. A
    /// value at maximum health protects the actor without changing its HP.
    pub fn set_encounter_damage_floor(
        &mut self,
        actor: ExactActorRef,
        floor: Option<i64>,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::CreatureTargetMismatch);
        };
        if *health == 0
            || floor.is_some_and(|floor| !(1..=spell_combat.maximum_health).contains(&floor))
        {
            return Err(CarrierError::InvalidCreatureHealth);
        }
        spell_combat.encounter_damage_floor = floor;
        Ok(())
    }

    /// Bounded temporary reflection from a native encounter form.
    pub fn set_encounter_reflection(
        &mut self,
        actor: ExactActorRef,
        percent: u32,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::CreatureTargetMismatch);
        };
        if *health == 0 || percent > 100 {
            return Err(CarrierError::PlanConflict);
        }
        spell_combat.encounter_reflection_percent = percent;
        Ok(())
    }

    pub fn encounter_reflection(&self, actor: ExactActorRef) -> u32 {
        self.encounter_actor_index(actor)
            .ok()
            .and_then(|index| match self.encounter_slot(index) {
                Slot::CreatureOccupied { spell_combat, .. } => {
                    Some(spell_combat.encounter_reflection_percent)
                }
                _ => None,
            })
            .unwrap_or(0)
    }

    /// Restore the current live form without recycling damage contribution or identity.
    pub fn restore_encounter_creature_health(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let index = self.encounter_actor_index(actor)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::CreatureTargetMismatch);
        };
        if *health <= 0 {
            return Err(CarrierError::CreatureNotActionable);
        }
        *health = spell_combat.maximum_health;
        Ok(())
    }

    /// Clear stale room creatures in the same carrier transaction as a new admission.
    pub fn with_cleared_encounter_room<T, E>(
        &mut self,
        creatures: &[ExactActorRef],
        admit: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<Result<T, E>, CarrierError> {
        self.owner_fence()?;
        let before = self.carrier.clone();
        for &actor in creatures {
            if !self.contains_live_creature(actor) {
                self.carrier = before;
                return Err(CarrierError::PlanConflict);
            }
            if let Err(error) = self.remove_encounter_actor(actor) {
                self.carrier = before;
                return Err(error);
            }
        }
        let result = admit(self);
        if result.is_err() {
            self.carrier = before;
        }
        Ok(result)
    }

    /// One source lever publishes all relocations, native monsters and its map
    /// projection together. Failed admission or projection restores the carrier.
    pub fn commit_quest_encounter_entry<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        project: impl FnOnce() -> bool,
    ) -> Result<Vec<MovementPositionSnapshot>, CarrierError> {
        self.quest_encounter_entry(players, monsters, project, true)
    }

    /// The same bounded carrier transaction for a source party rite that has
    /// no summoned monsters. Encounter admission keeps its nonempty-monster gate.
    pub fn commit_source_steps_and_project<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        project: impl FnOnce() -> bool,
    ) -> Result<Vec<MovementPositionSnapshot>, CarrierError> {
        if !(1..=8).contains(&players.len()) {
            return Err(CarrierError::PlanConflict);
        }
        self.commit_quest_relocation(players, project)
    }

    /// Validate the complete encounter admission while retaining the exclusive owner borrow.
    /// No actor, movement revision, slot generation or projection escapes this preview.
    pub fn preflight_quest_encounter_entry<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
    ) -> Result<(), CarrierError> {
        self.quest_encounter_entry(players, monsters, || true, false)
            .map(|_| ())
    }

    /// Preview a phased encounter whose first monsters are spawned by its scheduler.
    /// The preview always restores the carrier, including all player positions.
    pub fn preflight_quest_encounter_with_phase<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
    ) -> Result<(), CarrierError> {
        self.quest_encounter_with_phase(players, monsters, |_, _, _| Ok(()), || true, false, true)
            .map(|_| ())
    }

    pub fn commit_quest_encounter_entry_with_roster<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        project: impl FnOnce() -> bool,
    ) -> Result<(Vec<MovementPositionSnapshot>, Vec<ExactActorRef>), CarrierError> {
        self.quest_encounter_with_phase(
            players,
            monsters,
            |_, actors, _| Ok(actors.to_vec()),
            project,
            true,
            false,
        )
    }
    pub fn commit_quest_encounter_with_phase<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(&mut Self, &[ExactActorRef]) -> Result<T, CarrierError>,
        project: impl FnOnce() -> bool,
    ) -> Result<(Vec<MovementPositionSnapshot>, T), CarrierError> {
        self.quest_encounter_with_phase(
            players,
            monsters,
            |runtime, actors, _| bind(runtime, actors),
            project,
            true,
            true,
        )
    }
    /// Prepare the actor projection before the source lever's durable publish decision.
    pub fn stage_quest_encounter_with_phase<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(&mut Self, &[ExactActorRef]) -> Result<T, CarrierError>,
    ) -> Result<StagedQuestEncounter<'_, T>, CarrierError> {
        if players.is_empty() {
            return Err(CarrierError::PlanConflict);
        }
        self.stage_quest_entry(
            players,
            monsters,
            |runtime, actors, _| bind(runtime, actors),
            true,
            16,
        )
    }

    /// Stage a native wave for a source that leaves its admitted players in place.
    pub fn stage_quest_encounter_in_place<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(&mut Self, &[ExactActorRef]) -> Result<T, CarrierError>,
    ) -> Result<StagedQuestEncounter<'_, T>, CarrierError> {
        if !players.is_empty() || monsters.is_empty() || monsters.len() > 8 {
            return Err(CarrierError::PlanConflict);
        }
        self.stage_quest_entry(
            players,
            monsters,
            |runtime, actors, _| bind(runtime, actors),
            true,
            16,
        )
    }

    /// Admit a rectangular group's entire owner census instead of a fixed station list.
    pub fn commit_quest_group_encounter<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(&mut Self, &[ExactActorRef]) -> Result<T, CarrierError>,
        project: impl FnOnce() -> bool,
    ) -> Result<(Vec<MovementPositionSnapshot>, T), CarrierError> {
        let capacity = self.actor_slot_capacity();
        let staged = self.stage_quest_entry(
            players,
            monsters,
            |runtime, actors, _| bind(runtime, actors),
            false,
            capacity,
        )?;
        if !project() {
            return Err(CarrierError::PlanConflict);
        }
        Ok(staged.publish().1)
    }

    /// Build the participant-bound defender owner before the map CAS; every failure rolls back.
    pub fn commit_quest_encounter_entry_with_defenders<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        project: impl FnOnce() -> bool,
    ) -> Result<(Vec<MovementPositionSnapshot>, EncounterDefenders), CarrierError> {
        if !(1..=8).contains(&players.len()) || !(1..=8).contains(&monsters.len()) {
            return Err(CarrierError::PlanConflict);
        }
        let mut participants = Vec::new();
        participants
            .try_reserve(players.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        participants.extend(players.iter().map(|proof| proof.parts().0));
        self.commit_quest_encounter_prepared(
            players,
            monsters,
            |positions, actors| {
                Ok((
                    positions,
                    EncounterDefenders::from_admission(participants, actors)?,
                ))
            },
            project,
        )
    }

    fn commit_quest_encounter_prepared<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        prepare: impl FnOnce(
            Vec<MovementPositionSnapshot>,
            Vec<ExactActorRef>,
        ) -> Result<T, CarrierError>,
        project: impl FnOnce() -> bool,
    ) -> Result<T, CarrierError> {
        self.quest_encounter_with_phase(
            players,
            monsters,
            |_, actors, positions| prepare(positions.to_vec(), actors.to_vec()),
            project,
            true,
            false,
        )
        .map(|(_, prepared)| prepared)
    }
    fn quest_encounter_entry<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        project: impl FnOnce() -> bool,
        publish: bool,
    ) -> Result<Vec<MovementPositionSnapshot>, CarrierError> {
        self.quest_encounter_with_phase(
            players,
            monsters,
            |_, _, _| Ok(()),
            project,
            publish,
            false,
        )
        .map(|(positions, ())| positions)
    }
    fn quest_encounter_with_phase<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(
            &mut Self,
            &[ExactActorRef],
            &[MovementPositionSnapshot],
        ) -> Result<T, CarrierError>,
        project: impl FnOnce() -> bool,
        publish: bool,
        deferred_spawns: bool,
    ) -> Result<(Vec<MovementPositionSnapshot>, T), CarrierError> {
        if players.is_empty() {
            return Err(CarrierError::PlanConflict);
        }
        let staged = self.stage_quest_entry(players, monsters, bind, deferred_spawns, 16)?;
        if !project() {
            return Err(CarrierError::PlanConflict);
        }
        Ok(if publish {
            staged.publish().1
        } else {
            staged.output
        })
    }

    fn stage_quest_entry<P: SourceStepCommitProof, T>(
        &mut self,
        players: Vec<P>,
        monsters: &[(&str, i64, MovementLocalPosition)],
        bind: impl FnOnce(
            &mut Self,
            &[ExactActorRef],
            &[MovementPositionSnapshot],
        ) -> Result<T, CarrierError>,
        deferred_spawns: bool,
        maximum_players: usize,
    ) -> Result<StagedQuestEncounter<'_, T>, CarrierError> {
        self.carrier.reclaim_abandoned_encounter_slots();
        if (players.is_empty() && !deferred_spawns)
            || (players.is_empty() && monsters.is_empty())
            || players.len() > maximum_players
            || (!deferred_spawns && monsters.is_empty())
            || monsters.len() > 16
        {
            return Err(CarrierError::PlanConflict);
        }
        for proof in &players {
            proof.validate_current(self)?;
        }
        let mut snapshots = Vec::new();
        snapshots
            .try_reserve(players.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        // Only the carrier changes below; policy registry/content/owner binding stay borrowed.
        // The exclusive runtime owner prevents an observer from seeing these staged slots.
        self.carrier.release_abandoned_encounter_spawns();
        let before = self.carrier.clone();
        let result = (|| {
            let mut actors = Vec::new();
            actors
                .try_reserve(monsters.len())
                .map_err(|_| CarrierError::AllocationFailed)?;
            for (key, health, at) in monsters {
                let actor = self.admit_encounter_actor(key, *health, *at)?;
                self.install_creature_policy(actor, key)?;
                actors.push(actor);
            }
            for proof in players {
                snapshots.push(self.commit_source_step(proof)?);
            }
            let phase = bind(self, &actors, &snapshots)?;
            Ok((snapshots, phase))
        })();
        let carrier = std::mem::replace(&mut self.carrier, before);
        Ok(StagedQuestEncounter {
            runtime: self,
            carrier,
            output: result?,
        })
    }

    /// Publish a bounded group relocation and its source map projection together.
    /// Failed current proofs or projection restore every player's original position.
    pub fn commit_quest_relocation<P: SourceStepCommitProof>(
        &mut self,
        players: Vec<P>,
        project: impl FnOnce() -> bool,
    ) -> Result<Vec<MovementPositionSnapshot>, CarrierError> {
        self.owner_fence()?;
        if players.len() > self.actor_slot_capacity() {
            return Err(CarrierError::PlanConflict);
        }
        for proof in &players {
            proof.validate_current(self)?;
        }
        let mut snapshots = Vec::new();
        snapshots
            .try_reserve(players.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        let before = self.carrier.clone();
        let result = (|| {
            for proof in players {
                snapshots.push(self.commit_source_step(proof)?);
            }
            if !project() {
                return Err(CarrierError::PlanConflict);
            }
            Ok(snapshots)
        })();
        if result.is_err() {
            self.carrier = before;
        }
        result
    }

    /// A source switch may spawn native creatures without moving any player.
    /// All admission/policy changes roll back together if any slot cannot commit.
    /// This does not relax the player proofs required by party encounter entry.
    pub fn commit_quest_creature_spawn(
        &mut self,
        monsters: &[(&str, i64, MovementLocalPosition)],
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.commit_quest_creature_spawn_with_projection(monsters, || true)
    }

    /// Publish a bounded spawn and its already observed world readset together.
    /// A stale or refused map projection restores every staged actor and policy.
    /// Starting health may be reduced; maximum health remains the native policy's.
    pub fn commit_quest_creature_spawn_with_projection(
        &mut self,
        monsters: &[(&str, i64, MovementLocalPosition)],
        project: impl FnOnce() -> bool,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.commit_quest_creature_wave(monsters, None, false, project)
    }

    /// Commit a new phase roster and optional live actor replacement in one owner turn.
    pub fn commit_quest_creature_wave(
        &mut self,
        monsters: &[(&str, i64, MovementLocalPosition)],
        replace: Option<ExactActorRef>,
        linked_health: bool,
        project: impl FnOnce() -> bool,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.quest_creature_spawn(monsters, replace, linked_health, project, true)
    }

    /// Check the same native spawn admission without retaining actors.
    pub fn preflight_quest_creature_spawn(
        &mut self,
        monsters: &[(&str, i64, MovementLocalPosition)],
    ) -> Result<(), CarrierError> {
        self.quest_creature_spawn(monsters, None, false, || true, false)
            .map(|_| ())
    }

    fn quest_creature_spawn(
        &mut self,
        monsters: &[(&str, i64, MovementLocalPosition)],
        replace: Option<ExactActorRef>,
        linked_health: bool,
        project: impl FnOnce() -> bool,
        publish: bool,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        if monsters.is_empty() || monsters.len() > 8 {
            return Err(CarrierError::PlanConflict);
        }
        let mut actors = Vec::new();
        actors
            .try_reserve(monsters.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        let before = self.carrier.clone();
        let result = (|| {
            if let Some(actor) = replace {
                if !self.contains_live_creature(actor) {
                    return Err(CarrierError::CreatureNotActionable);
                }
                self.remove_encounter_actor(actor)?;
            }
            for (key, health, at) in monsters {
                let maximum = self.companion_policy(key)?.maximum_health;
                if *health <= 0 || *health > maximum {
                    return Err(CarrierError::InvalidCreatureHealth);
                }
                let actor = self.admit_encounter_actor(key, maximum, *at)?;
                self.install_creature_policy(actor, key)?;
                let index = self.encounter_actor_index(actor)?;
                let Slot::CreatureOccupied {
                    health: current, ..
                } = &mut self.carrier.slots[index]
                else {
                    return Err(CarrierError::NotCreature);
                };
                *current = *health;
                actors.push(actor);
            }
            if linked_health {
                self.link_encounter_health(&actors)?;
            }
            if !project() {
                return Err(CarrierError::PlanConflict);
            }
            Ok(actors)
        })();
        if !publish || result.is_err() {
            self.carrier = before;
        }
        result
    }

    pub fn encounter_owner_scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (
            self.binding.runtime_scope,
            self.continuity.current_generation,
        )
    }
    pub fn encounter_parts(&self) -> (&ChannelActorCarrier, &NamespaceContinuityGuard) {
        (&self.carrier, &self.continuity)
    }

    pub fn encounter_parts_mut(&mut self) -> (&mut ChannelActorCarrier, &NamespaceContinuityGuard) {
        (&mut self.carrier, &self.continuity)
    }

    /// As [`Self::encounter_parts_mut`], plus the pinned Content for owner checks made during the
    /// write. The pin is `Clone` only in test builds, so production borrows it.
    pub fn encounter_parts_with_content_mut(
        &mut self,
    ) -> (
        &mut ChannelActorCarrier,
        &NamespaceContinuityGuard,
        &oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    ) {
        (&mut self.carrier, &self.continuity, &self.content)
    }

    pub fn encounter_hooks(&self) -> Option<&dyn EncounterHooks> {
        self.carrier.encounter_hooks.as_deref()
    }

    /// Install the runtime's hooks at encounter registration, before its first
    /// actor mutation. Temporarily splitting the state keeps the owner exclusive.
    pub fn with_encounter_hooks<T: EncounterHooks + Default, R, E: From<CarrierError>>(
        &mut self,
        operation: impl FnOnce(&mut Self, &mut T) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut hooks = self
            .carrier
            .encounter_hooks
            .take()
            .unwrap_or_else(|| Box::<T>::default());
        if !hooks.as_any().is::<T>() && !hooks.as_any().is::<EncounterHookSet>() {
            hooks = Box::new(EncounterHookSet(vec![hooks]));
        }
        let result = if let Some(set) = hooks.as_any_mut().downcast_mut::<EncounterHookSet>() {
            if let Some(state) = set
                .0
                .iter_mut()
                .find_map(|hook| hook.as_any_mut().downcast_mut::<T>())
            {
                operation(self, state)
            } else {
                let mut state = T::default();
                let result = operation(self, &mut state);
                if result.is_ok() {
                    set.0.push(Box::new(state));
                }
                result
            }
        } else if let Some(state) = hooks.as_any_mut().downcast_mut::<T>() {
            operation(self, state)
        } else {
            Err(CarrierError::PlanConflict.into())
        };
        self.carrier.encounter_hooks = Some(hooks);
        result
    }

    pub(super) fn expand_encounter_heals(
        &self,
        requests: &[(ExactActorRef, String, u64, u64)],
    ) -> Result<EncounterHealProjection, CarrierError> {
        if let Some(hooks) = self.encounter_hooks() {
            return hooks.expand_heals(self, requests);
        }
        let mut expanded = Vec::new();
        expanded.try_reserve(64).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::AllocationFailed
        })?;
        let mut map = Vec::new();
        map.try_reserve(requests.len()).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::AllocationFailed
        })?;
        for (n, (actor, key, max, draw)) in requests.iter().enumerate() {
            if *max == 0 || *max > i64::MAX as u64 || *draw > i64::MAX as u64 {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureHealth,
                );
            }
            if requests[..n].iter().any(|r| r.0 == *actor) {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            if expanded.len() >= 64 {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::AllocationFailed,
                );
            }
            map.push(expanded.len());
            expanded.push((*actor, key.clone(), *max, *draw));
        }
        Ok((expanded, map))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn admit_encounter_fixture_actor(
        &mut self,
        state: ActorState,
        key: &str,
        health: i64,
        at: Option<LocalPosition>,
    ) -> Result<ActorRef, CarrierError> {
        let actor = self
            .carrier
            .admit_creature(&self.continuity, state, key, health)?;
        if let Some(at) = at {
            self.carrier.initialize_position(
                &self.continuity,
                actor,
                self.pinned_position_context(),
                at,
            )?;
        }
        Ok(actor)
    }

    pub fn encounter_actor_index(&self, actor: ExactActorRef) -> Result<usize, CarrierError> {
        self.carrier.validate_ref(&self.continuity, actor.0)
    }

    pub fn encounter_slot(&self, index: usize) -> &Slot {
        &self.carrier.slots[index]
    }

    pub fn encounter_slots(&self) -> &[Slot] {
        &self.carrier.slots
    }

    pub fn encounter_player_controlled(&self, index: usize) -> bool {
        matches!(&self.carrier.slots[index], Slot::Occupied { lifecycle, .. } if lifecycle.control_loss.is_none())
    }

    pub fn read_encounter_position(
        &self,
        actor: ExactActorRef,
    ) -> Result<PositionSnapshot, CarrierError> {
        self.carrier.read_position(&self.continuity, actor.0)
    }

    pub fn encounter_position_context(&self) -> PreProductionPositionContext {
        self.pinned_position_context()
    }

    pub fn encounter_death_is_current(&self, key: CreatureDeathOccurrenceKey) -> bool {
        self.carrier
            .validate_ref(&self.continuity, key.actor)
            .is_ok()
            && self
                .carrier
                .corpse_projections
                .iter()
                .any(|p| p.occurrence.death_key() == Ok(key))
    }

    /// Publish an encounter's half-open vulnerability interval on an exact
    /// actor. An empty interval shields it until the next owner update.
    pub fn set_encounter_vulnerability(
        &mut self,
        actor: ExactActorRef,
        interval: std::ops::Range<u64>,
    ) -> Result<(), CarrierError> {
        self.set_encounter_damage_window(actor, interval, 0)
    }

    /// Publish an exact actor's vulnerability interval and its damage floor.
    pub fn set_encounter_damage_window(
        &mut self,
        actor: ExactActorRef,
        interval: std::ops::Range<u64>,
        minimum_health: i64,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if interval.start > interval.end || minimum_health < 0 {
            return Err(CarrierError::PlanConflict);
        }
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        match &mut self.carrier.slots[index] {
            Slot::CreatureOccupied {
                health,
                spell_combat,
                ..
            } if *health > 0 => {
                spell_combat.encounter_vulnerability_ms = Some((interval, minimum_health));
                Ok(())
            }
            _ => Err(CarrierError::CreatureTargetMismatch),
        }
    }

    pub fn remove_encounter_actor(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        self.carrier.remove(&self.continuity, actor.0).map(|_| ())
    }

    /// Admission and position initialization under the owner's actual pin. A failed
    /// initialization retires the just-admitted generation before returning its error.
    pub fn admit_encounter_actor(
        &mut self,
        key: &str,
        health: i64,
        at: MovementLocalPosition,
    ) -> Result<ExactActorRef, CarrierError> {
        let context = self.pinned_position_context();
        let created = self
            .carrier
            .admit_creature(&self.continuity, ActorState(0), key, health)?;
        if let Err(error) = self.carrier.initialize_position(
            &self.continuity,
            created,
            context,
            LocalPosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
        ) {
            self.carrier.remove(&self.continuity, created)?;
            return Err(error);
        }
        Ok(ExactActorRef(created))
    }

    pub fn assert_encounter_slot_unreserved(&self, index: usize) -> Result<(), CarrierError> {
        self.carrier.assert_slot_spell_unreserved(index)
    }

    /// The caller finishes all rule checks and allocations before consuming a prey.
    /// Removal remains the native administrative path, including intrinsic children.
    pub fn commit_encounter_consumption(
        &mut self,
        prey: ExactActorRef,
        consumer: ExactActorRef,
        health_after: i64,
    ) -> Result<(), CarrierError> {
        let index = self.carrier.validate_ref(&self.continuity, consumer.0)?;
        if !matches!(&self.carrier.slots[index], Slot::CreatureOccupied { generation, .. }
            if *generation == consumer.actor_local_generation())
        {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
            );
        }
        self.carrier.remove(&self.continuity, prey.0)?;
        if let Slot::CreatureOccupied { health, .. } = &mut self.carrier.slots[index] {
            *health = health_after;
        } else {
            unreachable!("same owner work item preserves consumer slot")
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, PartialEq, Eq)]
pub struct EncounterFixtureSnapshot(Box<[Slot]>);

#[cfg(any(test, feature = "test-support"))]
impl ChannelRuntimeV1 {
    pub fn advance_encounter_fixture_actor_generation(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<(), CarrierError> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        if let Slot::CreatureOccupied { generation, .. } = &mut self.carrier.slots[index] {
            *generation += 1;
            Ok(())
        } else {
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature)
        }
    }

    pub fn encounter_fixture_summon_progress(&self) -> (usize, u64) {
        (
            self.carrier.native_summons.len(),
            self.carrier.native_summons.retire_cursor,
        )
    }

    pub fn set_encounter_fixture_retire_cursor(&mut self, cursor: u64) {
        self.carrier.native_summons.retire_cursor = cursor;
    }
    pub fn replace_encounter_fixture_content(&mut self, content: ChannelContentPin) {
        self.content = content;
    }
    #[allow(clippy::expect_used)]
    pub fn read_encounter_fixture_health(&self, actor: ExactActorRef) -> i64 {
        let index = self
            .encounter_actor_index(actor)
            .expect("valid native fixture operation must succeed");
        match self.encounter_slot(index) {
            Slot::CreatureOccupied { health, .. } => Some(*health),
            _ => None,
        }
        .expect("fixture requires native creature")
    }
    pub fn encounter_fixture_snapshot(&self) -> EncounterFixtureSnapshot {
        EncounterFixtureSnapshot(self.carrier.slots.clone())
    }

    pub fn encounter_fixture_death_counts(&self) -> (usize, usize) {
        (
            self.carrier.corpse_projections.len(),
            self.carrier.death_reward_occurrences.len(),
        )
    }

    pub fn encounter_fixture_advance(
        &mut self,
        generation: ScopeOwnershipGeneration,
    ) -> Result<(), CarrierError> {
        self.continuity.advance(PreProductionContinuityGrant {
            runtime_scope: self.binding.runtime_scope,
            scope_generation: generation,
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CreatureSelfHealRegistration {
    pub fn encounter_fixture_bounds(&self) -> (i64, i64, i64) {
        (self.max_health, self.minimum, self.maximum)
    }
    pub fn encounter_fixture_change_server(&mut self) {
        self.server[0] ^= 1;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CreatureSelfHealLedger {
    pub fn encounter_fixture_entries_len(&self) -> usize {
        self.entries.len()
    }
    pub fn encounter_fixture_sequence(&self, actor: ExactActorRef, key: &str) -> Option<u64> {
        self.entries.get(actor, key).map(|entry| entry.sequence)
    }
}

#[cfg(test)]
#[path = "encounter_roster_tests.rs"]
mod encounter_roster_tests;

/// A lethal hit can queue one exact, authored successor in the same damage receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RebirthGuard {
    pub anchor: ExactActorRef,
    pub heal: i64,
    pub started_ms: Option<u64>,
}

impl RebirthGuard {
    /// Return the replacement HP for a canceled lethal hit, and stage its
    /// one-shot clock in the caller's prepared receipt.
    pub(super) fn intercept(
        &mut self,
        carrier: &ChannelActorCarrier,
        continuity: &NamespaceContinuityGuard,
        health: i64,
        maximum: i64,
        damage: i64,
        now_ms: u64,
    ) -> Result<Option<i64>, CarrierError> {
        if damage < health {
            return Ok(None);
        }
        if self.started_ms.is_some() {
            return Ok(Some(health));
        }
        let anchor = carrier.validate_ref(continuity, self.anchor.0)?;
        if !matches!(
            carrier.slots[anchor],
            Slot::CreatureOccupied { health: 1.., .. }
        ) {
            return Err(CarrierError::PlanConflict);
        }
        self.started_ms = Some(now_ms);
        Ok(Some(self.heal.min(maximum)))
    }
}

impl ChannelRuntimeV1 {
    /// Arm the boss against an exact live companion, or disarm after the last companion.
    pub fn arm_encounter_rebirth(
        &mut self,
        boss: ExactActorRef,
        guard: Option<(ExactActorRef, i64)>,
    ) -> Result<(), CarrierError> {
        if guard.is_some_and(|(anchor, heal)| {
            boss == anchor || heal <= 0 || !self.contains_live_creature(anchor)
        }) {
            return Err(CarrierError::PlanConflict);
        }
        let index = self.encounter_actor_index(boss)?;
        let Slot::CreatureOccupied {
            spell_combat,
            health: 1..,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::CreatureNotActionable);
        };
        spell_combat.encounter_rebirth = guard.map(|(anchor, heal)| RebirthGuard {
            anchor,
            heal,
            started_ms: None,
        });
        Ok(())
    }

    pub fn encounter_rebirth_started(&self, boss: ExactActorRef) -> Option<u64> {
        let index = self.encounter_actor_index(boss).ok()?;
        let Slot::CreatureOccupied {
            spell_combat,
            health: 1..,
            ..
        } = &self.carrier.slots[index]
        else {
            return None;
        };
        spell_combat.encounter_rebirth.as_ref()?.started_ms
    }

    /// Replace a companion and move its boss as one encounter owner operation.
    pub fn commit_encounter_rebirth_step(
        &mut self,
        boss: ExactActorRef,
        boss_destination: MovementLocalPosition,
        retire: Option<ExactActorRef>,
        replacement: Option<(&str, MovementLocalPosition)>,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        let before = self.carrier.clone();
        let result = (|| {
            let position = self.read_movement_actor_position(boss)?;
            self.borrow_movement_position().commit_creature_relocation(
                boss,
                position,
                boss_destination,
            )?;
            if let Some(retire) = retire {
                self.remove_encounter_actor(retire)?;
            }
            replacement
                .map(|(key, at)| {
                    let health = self.companion_policy(key)?.maximum_health;
                    let actor = self.admit_encounter_actor(key, health, at)?;
                    self.install_creature_policy(actor, key)?;
                    Ok(actor)
                })
                .transpose()
        })();
        if result.is_err() {
            self.carrier = before;
        }
        result
    }
}

#[cfg(test)]
mod rebirth_tests {
    use super::*;

    #[test]
    fn rebirth_lethal_commit_is_replay_safe_and_terminal_after_disarm() -> Result<(), CarrierError>
    {
        let id = |tag| [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world = WorldId::decode(&id(1)).map_err(|_| CarrierError::PlanConflict)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|_| CarrierError::PlanConflict)?,
            NodeId::decode(&id(3)).map_err(|_| CarrierError::PlanConflict)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )?;
        let at = MovementLocalPosition {
            x: 100,
            y: 100,
            floor: 7,
        };
        let boss = runtime.admit_encounter_actor("fixture:rebirth-boss", 20, at)?;
        let anchor = runtime.admit_encounter_actor(
            "fixture:anchor",
            10,
            MovementLocalPosition { x: 101, ..at },
        )?;
        runtime.arm_encounter_rebirth(boss, Some((anchor, 15)))?;
        let command = |occurrence, binding| OwnerDamageCommand {
            target: b"fixture:rebirth-boss",
            occurrence,
            binding,
            damage: 20,
        };
        let intercepted = runtime
            .borrow_exact_actor_commit_at(100)
            .commit_damage(boss, command(b"first", b"first\0rebirth"))?;
        assert_eq!(intercepted.health_after, 15);
        assert_eq!(runtime.encounter_rebirth_started(boss), Some(100));
        assert!(
            runtime
                .borrow_combat_death()
                .committed_lethal_receipt(boss)
                .is_err()
        );
        let replay = runtime
            .borrow_exact_actor_commit_at(101)
            .commit_damage(boss, command(b"first", b"first\0rebirth"))?;
        assert!(!replay.applied);
        assert_eq!(runtime.encounter_rebirth_started(boss), Some(100));

        runtime.arm_encounter_rebirth(boss, None)?;
        let terminal = runtime
            .borrow_exact_actor_commit_at(102)
            .commit_damage(boss, command(b"terminal", b"terminal\0rebirth"))?;
        assert_eq!(terminal.health_after, 0);
        assert!(
            runtime
                .borrow_combat_death()
                .committed_lethal_receipt(boss)
                .is_ok()
        );
        Ok(())
    }
}

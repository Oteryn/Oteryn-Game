//! Vulnerability projection on the existing carrier encounter damage hook.
use oteryn_gameplay_entities::carrier::encounter_access::{
    EncounterHealProjection, EncounterHooks,
};
use oteryn_gameplay_entities::carrier::{ChannelActorCarrier, NamespaceContinuityGuard};
use oteryn_gameplay_entities::*;

const MAX_PROTECTED_ACTORS: usize = 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DamageGates {
    actors: Vec<DamageGate>,
    scales: Vec<(ExactActorRef, u8)>,
    linked: Vec<LinkedLife>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DamageGate {
    actor: ExactActorRef,
    deadline_ms: u64,
    minimum_health: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkedLife {
    actors: [ExactActorRef; 4],
    key: &'static str,
}

pub(super) fn release(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    percent: u8,
) -> Result<(), CarrierError> {
    runtime.owner_fence()?;
    runtime.with_encounter_hooks::<DamageGates, _, CarrierError>(|runtime, gates| {
        gates
            .scales
            .retain(|(a, _)| *a != actor && runtime.contains_live_creature(*a));
        if percent < 100 {
            if gates.scales.len() >= MAX_PROTECTED_ACTORS {
                return Err(CarrierError::CapacityExceeded);
            }
            gates.scales.push((actor, percent));
        }
        gates.actors.retain(|gate| gate.actor != actor);
        Ok(())
    })
}

pub(super) fn link_life(
    runtime: &mut ChannelRuntimeV1,
    actors: [ExactActorRef; 4],
    key: &'static str,
) -> Result<(), CarrierError> {
    runtime.owner_fence()?;
    let health = runtime
        .live_creature_health(actors[0])
        .ok_or(CarrierError::NotCreature)?;
    for (i, &actor) in actors.iter().enumerate() {
        if actors[..i].contains(&actor)
            || !runtime.matches_live_creature_identity(actor, key.as_bytes())
            || runtime.live_creature_health(actor) != Some(health)
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
    }
    runtime.with_encounter_hooks::<DamageGates, _, CarrierError>(|runtime, gates| {
        gates.linked.retain(|group| {
            group
                .actors
                .iter()
                .any(|a| runtime.contains_live_creature(*a))
        });
        if gates.linked.len() >= MAX_PROTECTED_ACTORS / 4 {
            return Err(CarrierError::CapacityExceeded);
        }
        if gates
            .linked
            .iter()
            .any(|group| group.actors.iter().any(|a| actors.contains(a)))
        {
            return Err(CarrierError::PlanConflict);
        }
        gates.linked.push(LinkedLife { actors, key });
        Ok(())
    })
}

/// A source stop form cannot be killed while the shared phase owner is preparing
/// its replacement. Recycled slots are different actors and inherit no protection.
pub fn protect(
    runtime: &mut ChannelRuntimeV1,
    actors: &[ExactActorRef],
) -> Result<(), CarrierError> {
    runtime.owner_fence()?;
    if actors.len() > MAX_PROTECTED_ACTORS
        || actors
            .iter()
            .any(|actor| !runtime.contains_live_creature(*actor))
    {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    runtime.with_encounter_hooks::<DamageGates, _, CarrierError>(|runtime, gates| {
        gates
            .actors
            .retain(|gate| runtime.contains_live_creature(gate.actor));
        if gates.actors.len().saturating_add(actors.len()) > MAX_PROTECTED_ACTORS {
            return Err(CarrierError::CapacityExceeded);
        }
        gates
            .actors
            .try_reserve(actors.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        for actor in actors {
            if !gates.contains(*actor) {
                gates.actors.push(DamageGate {
                    actor: *actor,
                    deadline_ms: 0,
                    minimum_health: 0,
                });
            }
        }
        Ok(())
    })
}

/// A deadline is compared by the native damage caller. Untimed damage stays protected.
pub fn open_until(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    deadline_ms: u64,
    minimum_health: i64,
) -> Result<(), CarrierError> {
    runtime.with_encounter_hooks::<DamageGates, _, CarrierError>(|runtime, gates| {
        if !runtime.contains_live_creature(actor) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let gate = gates
            .actors
            .iter_mut()
            .find(|gate| gate.actor == actor)
            .ok_or(CarrierError::PlanConflict)?;
        gate.deadline_ms = deadline_ms;
        gate.minimum_health = minimum_health;
        Ok(())
    })
}

/// Release only this encounter's exact protected incarnations.
pub fn unprotect(
    runtime: &mut ChannelRuntimeV1,
    actors: &[ExactActorRef],
) -> Result<(), CarrierError> {
    runtime.owner_fence()?;
    runtime.with_encounter_hooks::<DamageGates, _, CarrierError>(|_, gates| {
        gates.actors.retain(|gate| !actors.contains(&gate.actor));
        Ok(())
    })
}

impl EncounterHooks for DamageGates {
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
        self.actors.iter().any(|gate| gate.actor == actor)
            || self.scales.iter().any(|(a, _)| *a == actor)
            || self
                .linked
                .iter()
                .any(|group| group.actors.contains(&actor))
    }
    fn blocks_staged_damage(&self, actor: ExactActorRef, now_ms: Option<u64>) -> bool {
        self.actors
            .iter()
            .any(|gate| gate.actor == actor && now_ms.is_none_or(|now| now >= gate.deadline_ms))
    }
    fn minimum_health(&self, actor: ExactActorRef) -> i64 {
        self.actors
            .iter()
            .find(|gate| gate.actor == actor)
            .map_or(0, |gate| gate.minimum_health)
    }
    fn supports_local_damage(&self, actor: ExactActorRef) -> bool {
        self.scales.iter().any(|(a, _)| *a == actor) || self.linked_members(actor).is_some()
    }
    fn linked_members(&self, actor: ExactActorRef) -> Option<[ExactActorRef; 4]> {
        self.linked
            .iter()
            .find(|group| group.actors.contains(&actor))
            .map(|group| group.actors)
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "existing native carrier damage hook ABI"
    )]
    fn damage(
        &self,
        carrier: &mut ChannelActorCarrier,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
        mut command: OwnerDamageCommand<'_>,
        attacker: Option<AttackerCommand>,
        fail: bool,
        _: Option<&ChannelContentPin>,
        max_sub_ordinal: Option<u16>,
        now_ms: Option<u64>,
    ) -> Option<Result<OwnerDamageResult, CarrierError>> {
        let exact = ExactActorRef(actor);
        // Refusal grants no damage receipt or contribution and changes no health. Every
        // normal, spell and periodic damage path uses this same physical owner hook.
        if self.blocks_staged_damage(exact, now_ms) {
            return Some(Err(CarrierError::PlanConflict));
        }
        if let Some((_, scale)) = self.scales.iter().find(|(a, _)| *a == exact) {
            if command.damage > 0 && (*scale == 0 || command.damage == 1) {
                return Some((|| {
                    let index = carrier.encounter_actor_index(continuity, actor)?;
                    let oteryn_gameplay_entities::carrier::Slot::CreatureOccupied {
                        generation,
                        target_identity,
                        health,
                        ..
                    } = &carrier.encounter_slots()[index]
                    else {
                        return Err(CarrierError::NotCreature);
                    };
                    if *generation != exact.actor_local_generation()
                        || target_identity.as_ref() != command.target
                        || *health <= 0
                    {
                        return Err(CarrierError::CreatureTargetMismatch);
                    }
                    Ok(OwnerDamageResult {
                        applied: false,
                        health_before: *health,
                        health_after: *health,
                    })
                })());
            }
            command.damage = (i128::from(command.damage) * i128::from(*scale) / 100) as i64;
            return Some(carrier.commit_encounter_single_damage(
                continuity,
                actor,
                command,
                attacker,
                fail,
                max_sub_ordinal,
                now_ms,
            ));
        }
        let group = self
            .linked
            .iter()
            .find(|group| group.actors.contains(&exact))?;
        Some((|| {
            if command.target != group.key.as_bytes() {
                return Err(CarrierError::CreatureTargetMismatch);
            }
            let selected = group
                .actors
                .iter()
                .position(|a| *a == exact)
                .ok_or(CarrierError::CreatureTargetMismatch)?;
            let result = carrier.commit_encounter_damage_batch(
                continuity,
                group.actors,
                [group.key.as_bytes(); 4],
                command,
                attacker,
                fail,
                max_sub_ordinal,
                now_ms,
                |_, _, results| {
                    if results.iter().any(|value| *value != results[selected]) {
                        return Err(CarrierError::PlanConflict);
                    }
                    Ok::<_, CarrierError>(())
                },
            )?;
            Ok(result[selected])
        })())
    }
    fn projected_death(&mut self, _: ExactActorRef, _: CreatureDeathOccurrenceKey) {}
    fn expand_heals(
        &self,
        runtime: &ChannelRuntimeV1,
        requests: &[(ExactActorRef, String, u64, u64)],
    ) -> Result<EncounterHealProjection, CarrierError> {
        if requests.len() > 64 {
            return Err(CarrierError::AllocationFailed);
        }
        if requests
            .iter()
            .enumerate()
            .any(|(i, (actor, _, maximum, draw))| {
                *maximum == 0
                    || *maximum > i64::MAX as u64
                    || *draw > i64::MAX as u64
                    || requests[..i].iter().any(|other| other.0 == *actor)
            })
        {
            return Err(CarrierError::PlanConflict);
        }
        let mut expanded = Vec::with_capacity(requests.len());
        let mut result_indexes = Vec::with_capacity(requests.len());
        for (actor, key, max, draw) in requests {
            if !expanded.iter().any(|(a, _, _, _)| a == actor) {
                if let Some(group) = self
                    .linked
                    .iter()
                    .find(|group| group.actors.contains(actor))
                {
                    for &member in &group.actors {
                        if !runtime.matches_live_creature_identity(member, key.as_bytes()) {
                            return Err(CarrierError::CreatureTargetMismatch);
                        }
                        expanded.push((member, key.clone(), *max, *draw));
                    }
                } else {
                    expanded.push((*actor, key.clone(), *max, *draw));
                }
            }
            if expanded.len() > 64 {
                return Err(CarrierError::AllocationFailed);
            }
            result_indexes.push(
                expanded
                    .iter()
                    .position(|(a, _, _, _)| a == actor)
                    .ok_or(CarrierError::CreatureTargetMismatch)?,
            );
        }
        Ok((expanded, result_indexes))
    }
}

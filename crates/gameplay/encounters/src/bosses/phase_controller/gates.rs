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
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DamageGate {
    actor: ExactActorRef,
    deadline_ms: u64,
    minimum_health: i64,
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

/// Re-open damage for this exact actor generation after the source releases it.
pub fn unprotect_live(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Result<(), CarrierError> {
    runtime.owner_fence()?;
    if !runtime.contains_live_creature(actor) {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    unprotect(runtime, &[actor])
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
    #[allow(
        clippy::too_many_arguments,
        reason = "existing native carrier damage hook ABI"
    )]
    fn damage(
        &self,
        _: &mut ChannelActorCarrier,
        _: &NamespaceContinuityGuard,
        actor: ActorRef,
        _: OwnerDamageCommand<'_>,
        _: Option<AttackerCommand>,
        _: bool,
        _: Option<&ChannelContentPin>,
        _: Option<u16>,
        now_ms: Option<u64>,
    ) -> Option<Result<OwnerDamageResult, CarrierError>> {
        // Refusal grants no damage receipt or contribution and changes no health. Every
        // normal, spell and periodic damage path uses this same physical owner hook.
        self.blocks_staged_damage(ExactActorRef(actor), now_ms)
            .then_some(Err(CarrierError::PlanConflict))
    }
    fn projected_death(&mut self, _: ExactActorRef, _: CreatureDeathOccurrenceKey) {}
    fn expand_heals(
        &self,
        _: &ChannelRuntimeV1,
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
        Ok((requests.to_vec(), (0..requests.len()).collect()))
    }
}

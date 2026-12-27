type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/boreth.json",
    x: (i32,i32),
    y: (i32,i32),
    floor: i16,
    target: Key,
    creature: Key,
}

use oteryn_gameplay_entities::carrier::Slot;
use oteryn_gameplay_entities::*;
pub trait BorethCarrierExt {
    #[allow(clippy::too_many_arguments)]
    fn commit_boreth_death(
        &mut self,
        ledger: &mut BorethDeathLedger,
        boreth: ExactActorRef,
    ) -> Result<BorethDeathResult, CarrierError>;
}
// Append beside native physical runtime_actor_carrier owner. No generic interpreter.
#[derive(Debug, Default)]
pub struct BorethDeathLedger {
    entries: Vec<CreatureDeathOccurrenceKey>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorethDeathResult {
    pub newly_committed: bool,
    pub removed: Vec<ExactActorRef>,
}
impl BorethCarrierExt for ChannelRuntimeV1 {
    /// Pinned Crystal 00ce02a5 BorethDeath: remove all exact Plaguethrower monsters in
    /// x32936..32944,y31474..31482,floor1; no caller role/name/position or reward authority.
    fn commit_boreth_death(
        &mut self,
        ledger: &mut BorethDeathLedger,
        boreth: ExactActorRef,
    ) -> Result<BorethDeathResult, CarrierError> {
        let owner = self.borrow_combat_death();
        if owner.creature_target_identity(boreth)? != FACTS.creature.as_bytes() {
            return Err(CarrierError::NotCreature);
        }
        let (death, _) = owner.projected_death(boreth)?;
        ledger
            .entries
            .retain(|key| self.encounter_death_is_current(*key));
        if ledger.entries.contains(&death) {
            return Ok(BorethDeathResult {
                newly_committed: false,
                removed: Vec::new(),
            });
        }
        let context = self.encounter_position_context();
        let mut removed = Vec::new();
        removed
            .try_reserve(self.encounter_slots().len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        for (i, slot) in self.encounter_slots().iter().enumerate() {
            if let Slot::CreatureOccupied {
                generation,
                target_identity,
                health,
                position: Some(p),
                ..
            } = slot
                && *health > 0
                && target_identity.as_ref() == FACTS.target.as_bytes()
                && p.context == context
                && p.position.floor == FACTS.floor
                && (FACTS.x.0..=FACTS.x.1).contains(&p.position.x)
                && (FACTS.y.0..=FACTS.y.1).contains(&p.position.y)
            {
                removed.push(ExactActorRef(ActorRef::from_scoped_owner_parts(
                    self.binding().runtime_scope(),
                    self.binding().scope_generation(),
                    ActorLocalId(
                        u32::try_from(i + 1)
                            .map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
                    ),
                    ActorLocalGeneration(*generation),
                )));
            }
        }
        // Preflight every fallible bound/ref/allocation before first physical owner mutation.
        ledger
            .entries
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        for actor in &removed {
            let index = self.encounter_actor_index(*actor)?;
            u32::try_from(index).map_err(|_| CarrierError::CapacityArithmeticOverflow)?;
        }
        for actor in &removed {
            self.remove_encounter_actor(*actor)?;
        }
        ledger.entries.push(death);
        Ok(BorethDeathResult {
            newly_committed: true,
            removed,
        })
    }
}

#[cfg(test)]
#[path = "native_death_tests.rs"]
mod tests;

//! Channel-owned reservations and provenance for ADM creature placements.
use super::*;
use crate::carrier::native_encounter::EncounterSpawnError;

pub const OPERATOR_SPAWN_MAX: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperatorSpawnActor {
    pub actor: ExactActorRef,
    pub at: MovementLocalPosition,
    index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingOperatorSpawn {
    id: [u8; 16],
    actors: Vec<OperatorSpawnActor>,
}

impl PendingOperatorSpawn {
    pub(super) fn reserves(&self, at: LocalPosition) -> bool {
        self.actors
            .iter()
            .any(|actor| (actor.at.x, actor.at.y, actor.at.floor) == (at.x, at.y, at.floor))
    }

    pub(super) fn contains_actor(&self, actor: ExactActorRef) -> bool {
        self.actors.iter().any(|placement| placement.actor == actor)
    }
}

impl ChannelRuntimeV1 {
    pub fn pending_operator_spawn(&self) -> Option<[u8; 16]> {
        self.carrier.operator_spawn.as_ref().map(|spawn| spawn.id)
    }

    /// Reserve all actors and positions under one exclusive Channel turn.
    /// They stay outside the live actor index until the durable outcome is known.
    pub fn reserve_operator_spawn(
        &mut self,
        spawn_id: [u8; 16],
        creature: &str,
        positions: &[MovementLocalPosition],
    ) -> Result<Vec<OperatorSpawnActor>, EncounterSpawnError> {
        use EncounterSpawnError as E;

        self.owner_fence().map_err(E::Native)?;
        if WorldId::decode(&spawn_id).is_err()
            || positions.is_empty()
            || positions.len() > OPERATOR_SPAWN_MAX
        {
            return Err(E::Native(CarrierError::InvalidSpawnDefinition));
        }
        if self.carrier.operator_spawn.is_some() {
            return Err(E::Native(CarrierError::PlanConflict));
        }
        let policy = self.companion_policy(creature).map_err(E::Native)?;
        if policy.definition_key.as_str() != creature
            || policy.is_familiar
            || policy.reward_boss == Some(true)
        {
            return Err(E::Native(CarrierError::InvalidSpawnDefinition));
        }
        let alive = self.carrier.occupied.iter().filter(|slot| {
            matches!(self.carrier.slots[**slot as usize], Slot::CreatureOccupied { ref committed, .. } if committed.operator_spawn_id.is_some())
        }).count();
        if alive + positions.len() > OPERATOR_SPAWN_MAX {
            return Err(E::Native(CarrierError::CapacityExceeded));
        }
        let content = self.content_pin().server_artifact_digest();
        let mut actors = Vec::with_capacity(positions.len());
        let placed = (|| {
            for at in positions {
                let actor = self.admit_native_masterless_at(
                    creature,
                    policy.definition_revision.as_str(),
                    content,
                    *at,
                    |_, _| Some(true),
                )?;
                // Nothing outside this turn has seen this actor or any exact reference.
                let index = actor.actor_local_id() - 1;
                actors.push(OperatorSpawnActor {
                    actor,
                    at: *at,
                    index,
                });
                let Slot::CreatureOccupied {
                    committed,
                    spell_combat,
                    ..
                } = &mut self.carrier.slots[index as usize]
                else {
                    return Err(E::Native(CarrierError::InvalidSpawnDefinition));
                };
                if spell_combat.native_death_events.is_some()
                    || spell_combat.soul_war_health.is_some()
                    || spell_combat.mirror_births.is_some()
                {
                    return Err(E::Native(CarrierError::InvalidSpawnDefinition));
                }
                committed.operator_spawn_id = Some(spawn_id);
            }
            Ok(())
        })();
        if let Err(error) = placed {
            for placement in actors {
                self.carrier.unindex_occupied(placement.index);
                self.carrier.release_operator_slot(placement);
            }
            return Err(error);
        }
        for placement in &actors {
            self.carrier.unindex_occupied(placement.index);
        }
        self.carrier.operator_spawn = Some(PendingOperatorSpawn {
            id: spawn_id,
            actors: actors.clone(),
        });
        Ok(actors)
    }

    /// Turn a durable placement into live actors, or release an authoritative
    /// pre-commit refusal. An ambiguous outcome leaves the reservation held.
    pub fn finish_operator_spawn(
        &mut self,
        id: [u8; 16],
        committed: bool,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let Some(spawn) = self.carrier.operator_spawn.take_if(|spawn| spawn.id == id) else {
            return Ok(());
        };
        for placement in spawn.actors {
            if committed {
                self.carrier.occupied.push(placement.index);
            } else {
                self.carrier.release_operator_slot(placement);
            }
        }
        Ok(())
    }

    pub fn operator_spawn_id(&self, actor: ExactActorRef) -> Option<[u8; 16]> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0).ok()?;
        match &self.carrier.slots[index] {
            Slot::CreatureOccupied {
                generation,
                committed,
                ..
            } if *generation == actor.0.actor_local_generation.0 => committed.operator_spawn_id,
            _ => None,
        }
    }

    /// Lethal combat may remove the actor but cannot mint a corpse or reward.
    pub fn remove_dead_operator_creature(&mut self, actor: ExactActorRef) {
        let Ok(index) = self.carrier.validate_ref(&self.continuity, actor.0) else {
            return;
        };
        if matches!(
            self.carrier.slots[index],
            Slot::CreatureOccupied { health: 0, .. }
        ) && self.operator_spawn_id(actor).is_some()
        {
            let _ = self.carrier.remove(&self.continuity, actor.0);
        }
    }
}

impl ChannelActorCarrier {
    pub(super) fn occupied_or_operator_reserved(&self) -> usize {
        self.occupied.len()
            + self
                .operator_spawn
                .as_ref()
                .map_or(0, |spawn| spawn.actors.len())
    }

    fn release_operator_slot(&mut self, placement: OperatorSpawnActor) {
        self.slots[placement.index as usize] = Slot::VacantReusable {
            generation: placement.actor.0.actor_local_generation.0,
            next_free: self.free_head,
        };
        self.free_head = Some(placement.index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carrier::raid_spawn::tests::runtime;

    #[test]
    fn operator_batch_is_hidden_until_commit_and_leaves_no_reward_projection()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut runtime = runtime(1)?;
        let spawn = *runtime.binding().world_id().as_bytes();
        let first = MovementLocalPosition {
            x: 2,
            y: 0,
            floor: 7,
        };
        let second = MovementLocalPosition {
            x: 3,
            y: 0,
            floor: 7,
        };
        let key = "creature:rat";
        assert!(
            runtime
                .reserve_operator_spawn(spawn, key, &[first, first])
                .is_err()
        );
        assert!(runtime.positioned_actor_census()?.is_empty());
        assert!(runtime.native_summon_cell_free(first));

        let prepared = runtime
            .reserve_operator_spawn(spawn, key, &[first, second])
            .map_err(|error| format!("{error:?}"))?;
        assert!(runtime.positioned_actor_census()?.is_empty());
        assert!(!runtime.native_summon_cell_free(first));
        assert!(runtime.operator_spawn_id(prepared[0].actor).is_none());
        runtime.finish_operator_spawn(spawn, false)?;
        assert!(runtime.native_summon_cell_free(first));
        assert!(runtime.positioned_actor_census()?.is_empty());

        let prepared = runtime
            .reserve_operator_spawn(spawn, key, &[first, second])
            .map_err(|error| format!("{error:?}"))?;
        runtime.finish_operator_spawn(spawn, true)?;
        runtime.finish_operator_spawn(spawn, true)?;
        assert_eq!(runtime.positioned_actor_census()?.len(), 2);
        let actor = prepared[0].actor;
        assert_eq!(runtime.operator_spawn_id(actor), Some(spawn));
        assert!(runtime.check_mount_taming_subject(actor, key).is_err());
        runtime
            .commit_monster_lab_damage(actor, b"adm-operator-lethal", 20)
            .map_err(|error| format!("{error:?}"))?;
        assert!(matches!(
            runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor),
            Err(CarrierError::SummonHasNoRewards)
        ));
        runtime.remove_dead_operator_creature(actor);
        assert!(runtime.native_summon_cell_free(first));
        assert_eq!(runtime.positioned_actor_census()?.len(), 1);
        Ok(())
    }
}

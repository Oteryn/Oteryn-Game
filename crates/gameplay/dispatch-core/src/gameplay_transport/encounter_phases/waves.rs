//! Authored waves advance through the existing native death and map owners.

use super::BundleCollisionIndexExt;
use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::MapFacts;
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterWave;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterWaveSequence;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[derive(Debug)]
pub struct WaveFight {
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: crate::foundation::ScopeOwnershipGeneration,
    deadline: u64,
    exit: MovementLocalPosition,
    waves: std::vec::IntoIter<EncounterWave>,
    actors: Vec<ExactActorRef>,
    projected: Vec<ExactActorRef>,
    linked_health: bool,
    morph: Option<oteryn_gameplay_quests::quest::world_callbacks::EncounterCreatureMorph>,
    participants: Vec<(ExactActorRef, GameSessionId)>,
}

impl WaveFight {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        sequence: &EncounterWaveSequence,
        actors: &[ExactActorRef],
        participants: &[(ExactActorRef, GameSessionId)],
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        for wave in &sequence.waves {
            for monster in &wave.monsters {
                runtime.companion_policy(&monster.creature)?;
                if !placement(cells, runtime, local(monster.position)) {
                    return Err(CarrierError::PlanConflict);
                }
            }
            if let Some(morph) = &wave.morph {
                runtime.companion_policy(&morph.creature)?;
                if !placement(cells, runtime, local(morph.tile)) {
                    return Err(CarrierError::PlanConflict);
                }
            }
        }
        let (scope, generation) = runtime.encounter_owner_scope();
        Ok(Self {
            scope,
            generation,
            deadline: now_us
                .checked_add(u64::from(sequence.timeout_seconds) * 1_000_000)
                .ok_or(CarrierError::CapacityArithmeticOverflow)?,
            exit: local(sequence.exit),
            waves: sequence.waves.clone().into_iter(),
            actors: actors.to_vec(),
            projected: Vec::with_capacity(16),
            linked_health: false,
            morph: None,
            participants: participants.to_vec(),
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == (self.scope, self.generation)
            && runtime.owner_fence().is_ok()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.actors.contains(&actor)
    }

    pub(super) fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.waves.len() == 0 && self.contains(actor)
    }

    pub fn projected_death(&mut self, actor: ExactActorRef) -> bool {
        if self.contains(actor) && !self.projected.contains(&actor) {
            self.projected.push(actor);
            true
        } else {
            false
        }
    }

    pub fn victors(&self) -> Option<&[(ExactActorRef, GameSessionId)]> {
        (self.waves.len() == 0 && self.projected.len() == self.actors.len())
            .then_some(self.participants.as_slice())
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        room: &Encounter,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        if self.victors().is_some() {
            return Ok(false);
        }
        if now_us >= self.deadline
            || !self.participants.iter().any(|&(actor, session)| {
                !states.is_dead(actor)
                    && runtime.player_control_facts(actor, session).is_ok()
                    && runtime.read_actor_position(actor).is_ok_and(|position| {
                        super::super::quest_callbacks::room_contains(room, position.position())
                    })
            })
        {
            self.eject(runtime, states, cells, room)?;
            for &actor in &self.actors {
                if runtime.contains_live_creature(actor) {
                    runtime.remove_encounter_actor(actor)?;
                }
            }
            return Ok(false);
        }
        if let Some(morph) = &self.morph {
            // The exact encounter actor must reach the retained source tile.
            // A death before contact still closes the wave through native death.
            let actor = self.actors[0];
            let at = local(morph.tile);
            if runtime.contains_live_creature(actor)
                && runtime.read_actor_position(actor)?.position() == at
            {
                let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                    cells.index()
                else {
                    return Err(CarrierError::PlanConflict);
                };
                let map = index.map();
                let tile = crate::map::overlay::TilePos {
                    x: morph.tile.x,
                    y: morph.tile.y,
                    floor: morph.tile.floor,
                };
                let base = map
                    .overlay
                    .base()
                    .tile(tile.x, tile.y, tile.floor)
                    .ok_or(CarrierError::PlanConflict)?;
                let mut matches = base
                    .ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .enumerate()
                    .filter_map(|(ordinal, (id, _))| {
                        let ordinal = u8::try_from(ordinal).ok()?;
                        let key = placement_key(tile, ordinal)?;
                        let entry = map.facts.base_entry(tile, ordinal, *id)?;
                        (entry.appearance_id == morph.appearance && !map.facts.base_hidden(key))
                            .then_some((key, entry))
                    });
                let (key, entry) = matches.next().ok_or(CarrierError::PlanConflict)?;
                if matches.next().is_some() {
                    return Err(CarrierError::PlanConflict);
                }
                let revision = map.facts.object_revision(key);
                let removal = QuestCallbackProjection::TimedRemoval {
                    due: self.deadline,
                    restore: entry,
                };
                let health = runtime.companion_policy(&morph.creature)?.maximum_health;
                self.actors = runtime.commit_quest_creature_wave(
                    &[(&morph.creature, health, at)],
                    Some(actor),
                    false,
                    || {
                        map.facts.apply_quest_callback(
                            key,
                            revision,
                            entry,
                            &[],
                            &[],
                            false,
                            Some(&removal),
                        )
                    },
                )?;
                self.morph = None;
                return Ok(true);
            }
        }
        if self.linked_health
            && !self.projected.is_empty()
            && self
                .actors
                .iter()
                .all(|actor| !runtime.contains_live_creature(*actor))
        {
            // The donor retires the rest of the linked group on the first
            // projected death. Keep the real corpse long enough for settlement.
            for &actor in &self.actors {
                if !self.projected.contains(&actor) && runtime.encounter_actor_index(actor).is_ok()
                {
                    runtime.remove_encounter_actor(actor)?;
                }
            }
            self.projected.clone_from(&self.actors);
        }
        if self.projected.len() != self.actors.len() {
            return Ok(true);
        }
        let Some(next) = self.waves.as_slice().first() else {
            return Ok(false);
        };
        let monsters = next
            .monsters
            .iter()
            .map(|monster| {
                let at = local(monster.position);
                if !placement(cells, runtime, at) {
                    return Err(CarrierError::PlanConflict);
                }
                let health = runtime.companion_policy(&monster.creature)?.maximum_health;
                Ok((monster.creature.as_str(), health, at))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.actors =
            runtime.commit_quest_creature_wave(&monsters, None, next.linked_health, || true)?;
        self.projected.clear();
        self.linked_health = next.linked_health;
        self.morph = next.morph.clone();
        self.waves.next();
        Ok(true)
    }

    fn eject(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        room: &Encounter,
    ) -> Result<(), CarrierError> {
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err(CarrierError::PlanConflict);
        };
        let doors = crate::map::floor::BundleDoors(&index.map().facts);
        let mut proofs = Vec::new();
        for &(actor, session) in &self.participants {
            if states.is_dead(actor) || runtime.player_control_facts(actor, session).is_err() {
                continue;
            }
            let expected = runtime.read_actor_position(actor)?;
            if super::super::quest_callbacks::room_contains(room, expected.position()) {
                proofs.push(
                    crate::map::floor::prepare_quest_encounter_ejection(
                        runtime, cells, actor, session, expected, self.exit, &doors,
                    )
                    .map_err(|_| CarrierError::PlanConflict)?,
                );
            }
        }
        runtime.commit_quest_relocation(proofs, || true)?;
        Ok(())
    }
}

fn local(position: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(position.x),
        y: i32::from(position.y),
        floor: -i16::from(position.floor),
    }
}

//! The Monster, Crystal 201189f8 the_monster_fight.lua:1–235.
use super::*;
use crate::map::overlay::TilePos;
use oteryn_gameplay_encounters::bosses::phase_controller::{
    Plan, Role, staged_damage::StagedDamage,
};
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_quests::quest::world_callbacks::cradle as source;

const BOSS: &str = "oteryn:creature.the_monster";
const ANTENNA: &str = "oteryn:creature.antenna";
const DOCTOR: &str = "oteryn:creature.doctor_marrow";
const CONTAINER: &str = "oteryn:creature.alchemist_container";
const BARS: u16 = 2184;
const GOO: u16 = 42075;
const CONTAINER_SHELL: u16 = 39949;
const ROLES: [Role; 5] = [
    Role {
        creature: BOSS,
        after: 0,
    },
    Role {
        creature: ANTENNA,
        after: 0,
    },
    Role {
        creature: ANTENNA,
        after: 0,
    },
    Role {
        creature: ANTENNA,
        after: 0,
    },
    Role {
        creature: ANTENNA,
        after: 0,
    },
];
const POSTS: [(u16, u16); 10] = [
    (33834, 32585),
    (33840, 32585),
    (33845, 32587),
    (33845, 32595),
    (33840, 32597),
    (33834, 32597),
    (33829, 32595),
    (33829, 32592),
    (33829, 32590),
    (33829, 32587),
];
const CAGE: TilePos = TilePos {
    x: 33844,
    y: 32591,
    floor: -12,
};

#[derive(Debug)]
pub(super) struct MonsterFight {
    phase: StagedDamage,
    containers: [Option<ExactActorRef>; POSTS.len()],
    pending: Vec<(usize, MovementLocalPosition, u64)>,
    shells: [Option<TilePos>; POSTS.len()],
    puddles: Vec<(TilePos, u64)>,
    next_spawn: u64,
    deadline: u64,
    victory_exit: Option<u64>,
    bars: bool,
    released: bool,
    shields: u8,
}

impl MonsterFight {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        actors: &[ExactActorRef],
        cells: &crate::content::NativeEntryMovementCells,
        now: u64,
    ) -> Result<Self, CarrierError> {
        let [boss, a, b, c, d, doctor] = actors else {
            return Err(CarrierError::PlanConflict);
        };
        let facts = facts(cells)?;
        for item in [BARS, GOO, CONTAINER_SHELL] {
            if facts
                .movement_item_facts(item)
                .is_none_or(|item| item.pickupable)
            {
                return Err(CarrierError::PlanConflict);
            }
        }
        if !runtime.matches_live_creature_identity(*doctor, DOCTOR.as_bytes()) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        runtime.companion_policy(CONTAINER)?;
        let phase = StagedDamage::bind(
            runtime,
            Plan {
                roles: &ROLES,
                terminal: 1,
            },
            players,
            &[*boss, *a, *b, *c, *d],
            *doctor,
            PHASE.threshold,
        )?;
        runtime.set_encounter_movement_locked(*boss, true)?;
        runtime.set_encounter_damage_rule(
            *boss,
            EncounterDamageRule::Reduction {
                percent: PHASE.shields * PHASE.shield_percent,
            },
        )?;
        Ok(Self {
            phase,
            containers: [None; POSTS.len()],
            pending: Vec::new(),
            shells: [None; POSTS.len()],
            puddles: Vec::new(),
            next_spawn: now.saturating_add(PHASE.cycle_us),
            deadline: now.saturating_add(PHASE.attempt_us),
            victory_exit: None,
            bars: false,
            released: false,
            shields: PHASE.shields,
        })
    }

    pub(super) fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.is_current(runtime)
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.phase.contains(actor) || self.containers.contains(&Some(actor))
    }

    pub(super) fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.phase.terminal() == actor
    }

    pub(super) fn victors<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&'a [(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.phase.victors(runtime)
    }

    pub(super) fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        if !self.is_current(runtime) {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        if let Some(index) = self.containers.iter().position(|slot| *slot == Some(actor)) {
            let (_, at) = runtime.borrow_combat_death().projected_death(actor)?;
            let died = runtime
                .borrow_combat_death()
                .projected_death_at_ms(actor)?
                .unwrap_or(0);
            self.containers[index] = None;
            self.pending.push((index, at, died));
            return Ok(true);
        }
        self.phase.projected_death(runtime, actor)
    }

    pub(super) fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        room: &Encounter,
        owner: u64,
        now: u64,
    ) -> Result<bool, CarrierError> {
        let map = facts(cells)?;
        let census = runtime.positioned_melee_census()?;
        let players: Vec<_> = census
            .iter()
            .copied()
            .filter(|(actor, at, session)| {
                session.is_some()
                    && !states.is_dead(*actor)
                    && super::super::quest_callbacks::room_contains(room, at.position())
            })
            .collect();
        if self.victors(runtime)?.is_some() {
            self.victory_exit
                .get_or_insert(now.saturating_add(PHASE.victory_us));
            self.clear(runtime, map, owner)?;
        }
        let due = self.victory_exit.unwrap_or(self.deadline);
        if players.is_empty() || now >= due {
            super::eject(runtime, cells, players, source::EXIT)?;
            self.clear(runtime, map, owner)?;
            return Ok(false);
        }
        if self.victory_exit.is_some() {
            return Ok(true);
        }

        if !self.bars && !self.released {
            project(map, owner, CAGE, BARS, true, false)?;
            self.bars = true;
        }
        let boss = self.phase.terminal();
        if !self.released {
            self.phase.arm(runtime)?;
        }
        if !self.released && self.phase.gate_reached(runtime) {
            runtime.assert_actor_spell_unreserved(boss)?;
            project(map, owner, CAGE, BARS, true, true)?;
            self.bars = false;
            self.phase
                .open(runtime, self.shields * PHASE.shield_percent)?;
            runtime.set_encounter_movement_locked(boss, false)?;
            self.released = true;
        }

        self.puddles.retain(|&(at, expires)| {
            now < expires || project(map, owner, at, GOO, false, true).is_err()
        });

        for (index, death, died_ms) in self.pending.drain(..) {
            if let (Ok(x), Ok(y)) = (u16::try_from(death.x), u16::try_from(death.y))
                && super::super::quest_callbacks::room_contains(room, death)
            {
                let tile = TilePos {
                    x,
                    y,
                    floor: CAGE.floor,
                };
                if project(map, owner, tile, CONTAINER_SHELL, true, false).is_ok() {
                    self.shells[index] = Some(tile);
                }
            }
            let expires = if died_ms == 0 {
                now
            } else {
                died_ms.saturating_mul(1_000)
            }
            .saturating_add(PHASE.puddle_us);
            if now >= expires || self.puddles.len() >= POSTS.len() * 2 {
                continue;
            }
            // Crystal's first qualifying neighbour in north/east/south/west order.
            for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                let at = MovementLocalPosition {
                    x: death.x + dx,
                    y: death.y + dy,
                    floor: death.floor,
                };
                if !super::super::quest_callbacks::room_contains(room, at)
                    || !placement(cells, runtime, at)
                    || census.iter().any(|(_, pos, _)| pos.position() == at)
                {
                    continue;
                }
                let (Ok(x), Ok(y)) = (u16::try_from(at.x), u16::try_from(at.y)) else {
                    continue;
                };
                let at = TilePos {
                    x,
                    y,
                    floor: CAGE.floor,
                };
                if !self.puddles.iter().any(|&(p, _)| p == at)
                    && project(map, owner, at, GOO, false, false).is_ok()
                {
                    self.puddles.push((at, expires));
                }
                break;
            }
        }

        if now >= self.next_spawn {
            let late = now.saturating_sub(self.next_spawn) % PHASE.cycle_us;
            self.next_spawn = now.saturating_add(PHASE.cycle_us - late);
            let health = runtime.companion_policy(CONTAINER)?.maximum_health;
            for (index, ((x, y), slot)) in POSTS.into_iter().zip(&mut self.containers).enumerate() {
                if slot.is_some_and(|actor| {
                    runtime.contains_live_creature(actor)
                        || runtime.retains_corpse_projection(actor)
                }) {
                    continue;
                }
                let at = local_tile(TilePos {
                    x,
                    y,
                    floor: CAGE.floor,
                });
                if census.iter().any(|(_, pos, _)| pos.position() == at) {
                    continue;
                }
                if let Some(shell) = self.shells[index] {
                    if project(map, owner, shell, CONTAINER_SHELL, true, true).is_err() {
                        continue;
                    }
                    self.shells[index] = None;
                }
                if placement(cells, runtime, at)
                    && let Ok(actors) =
                        runtime.commit_quest_creature_spawn(&[(CONTAINER, health, at)])
                {
                    *slot = actors.first().copied();
                }
            }
        }
        Ok(true)
    }

    pub(super) fn step(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &crate::map::facts::BundleFacts,
        owner: u64,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        now: u64,
    ) {
        if !self.released
            || !self.contains_terminal(actor)
            || !self.is_current(runtime)
            || runtime.assert_actor_spell_unreserved(actor).is_err()
        {
            return;
        }
        let Some(i) = self
            .puddles
            .iter()
            .position(|&(pos, expires)| local_tile(pos) == at && now < expires)
        else {
            return;
        };
        let (pos, _) = self.puddles[i];
        if project(map, owner, pos, GOO, false, true).is_ok() {
            self.puddles.swap_remove(i);
            if self.shields > 0 {
                self.shields -= 1;
                let _ = runtime.set_encounter_damage_rule(
                    actor,
                    EncounterDamageRule::Reduction {
                        percent: self.shields * PHASE.shield_percent,
                    },
                );
                // Crystal utils_definitions.hpp: CONST_ME_ORANGE_ENERGY_SPARK.
                map.emit_movement_effect(pos, PHASE.effect);
            }
        }
    }

    pub(super) fn clear(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &crate::map::facts::BundleFacts,
        owner: u64,
    ) -> Result<(), CarrierError> {
        self.phase.retire(runtime)?;
        for slot in &mut self.containers {
            if let Some(actor) = *slot
                && runtime.contains_live_creature(actor)
            {
                runtime.remove_encounter_actor(actor)?;
            }
            *slot = None;
        }
        self.clear_terrain(map, owner)
    }

    pub(super) fn clear_terrain(
        &mut self,
        map: &crate::map::facts::BundleFacts,
        owner: u64,
    ) -> Result<(), CarrierError> {
        if self.bars {
            project(map, owner, CAGE, BARS, true, true)?;
            self.bars = false;
        }
        while let Some(&(at, _)) = self.puddles.last() {
            project(map, owner, at, GOO, false, true)?;
            self.puddles.pop();
        }
        for shell in &mut self.shells {
            if let Some(at) = *shell {
                project(map, owner, at, CONTAINER_SHELL, true, true)?;
                *shell = None;
            }
        }
        self.pending.clear();
        Ok(())
    }
}

pub(super) fn facts(
    cells: &crate::content::NativeEntryMovementCells,
) -> Result<&crate::map::facts::BundleFacts, CarrierError> {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err(CarrierError::PlanConflict);
    };
    Ok(&index.map().facts)
}

fn local_tile(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

fn project(
    map: &crate::map::facts::BundleFacts,
    owner: u64,
    at: TilePos,
    item: u16,
    solid: bool,
    remove: bool,
) -> Result<(), CarrierError> {
    if map.project_encounter_item(owner, at, item, solid, remove) {
        Ok(())
    } else {
        Err(CarrierError::PlanConflict)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseContent {
    cycle_us: u64,
    puddle_us: u64,
    attempt_us: u64,
    victory_us: u64,
    shields: u8,
    threshold: u8,
    shield_percent: u8,
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static PHASE: std::sync::LazyLock<PhaseContent> = std::sync::LazyLock::new(|| {
    let content: PhaseContent = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/cradle-phases.json"
    ))
    .expect("invalid encounters/cradle-phases content");
    assert!(
        content.cycle_us > 0
            && (1..100).contains(&content.threshold)
            && u16::from(content.shields) * u16::from(content.shield_percent) <= 100
    );
    content
});

#[test]
fn load_phase_content() {
    assert!(PHASE.puddle_us > 0 && PHASE.attempt_us > 0);
}

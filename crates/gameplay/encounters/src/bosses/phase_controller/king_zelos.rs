//! Crystal 201189f8: actions_king_zelos_lever.lua and grave_danger_king_zelos.lua.
use super::{NativePhaseOwner, Plan, Role, gates};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    OwnerDamageCommand,
};

use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

pub const ATTEMPT_US: u64 = 24 * 60 * 1_000_000;
pub const EXIT: MovementLocalPosition = at(32172, 31918, 8);
const RITUAL_MS: u64 = 6 * 60 * 1_000;
const RESURRECTION_MS: u64 = 30_000;
const ADD_TICK_MS: u64 = 10_000;
const FETTER_WAVE_MS: u64 = 20_000;
const FETTER_CAP: usize = 6;
const MAGNOR: &str = "oteryn:creature.magnor_mournbringer";
const NARGOL: &str = "oteryn:creature.nargol_the_impaler";
const REWAR: &str = "oteryn:creature.rewar_the_bloody";
const RED: &str = "oteryn:creature.the_red_knight";
const KING: &str = "oteryn:creature.king_zelos";
const SHARD: &str = "oteryn:creature.shard_of_magnor";
const MASS: &str = "oteryn:creature.regenerating_mass";
const BLOOD: &str = "oteryn:creature.vampiric_blood";
const FETTER: &str = "oteryn:creature.fetter";
const SOLDIER: &str = "oteryn:creature.risen_soldier";
const MAGNOR_ROLE: usize = 0;
const NARGOL_ROLE: usize = 1;
const REWAR_ROLE: usize = 2;
const RED_ROLE: usize = 3;
const KING_ROLE: usize = 4;
const DIRECT_KNIGHT_ROLES: u64 = (1 << REWAR_ROLE) | (1 << RED_ROLE);

const fn at(x: i32, y: i32, floor: i16) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

const NARGOL_POST: MovementLocalPosition = at(33423, 31529, 13);
const RED_POST: MovementLocalPosition = at(33423, 31562, 13);
const REWAR_POST: MovementLocalPosition = at(33463, 31562, 13);
const KING_POST: MovementLocalPosition = at(33443, 31545, 13);
pub const LEGACY_EXIT: MovementLocalPosition = at(33442, 31548, 13);
pub const GATE: MovementLocalPosition = at(33443, 31532, 13);
pub const ARRIVAL: MovementLocalPosition = at(33443, 31540, 13);
const ROLES: [Role; 5] = [
    Role {
        creature: MAGNOR,
        after: 0,
    },
    Role {
        creature: NARGOL,
        after: 0,
    },
    Role {
        creature: REWAR,
        after: 0,
    },
    Role {
        creature: RED,
        after: 0,
    },
    Role {
        creature: KING,
        after: 0,
    },
];

fn near(left: MovementLocalPosition, right: MovementLocalPosition, range: u32) -> bool {
    left.floor == right.floor
        && left.x.abs_diff(right.x) <= range
        && left.y.abs_diff(right.y) <= range
}

#[derive(Debug)]
enum Split {
    Original,
    Pending(MovementLocalPosition),
    Shards {
        actors: Box<[ExactActorRef; 4]>,
        dead: u8,
    },
    Finished,
}

#[derive(Debug)]
enum Resurrection {
    Original,
    Pending,
    Mass { actor: ExactActorRef, due_ms: u64 },
    Finished,
}

#[derive(Debug)]
pub struct KingZelosEncounter {
    owner: NativePhaseOwner,
    started_ms: u64,
    finished_ms: Option<u64>,
    last_knight_death_ms: u64,
    opened: bool,
    split: Split,
    resurrection: Resurrection,
    fetters: Vec<ExactActorRef>,
    blood: Vec<ExactActorRef>,
    soldiers: Vec<ExactActorRef>,
    next_fetters_ms: Option<u64>,
    rewar_shielded: bool,
    next_adds_ms: u64,
    shard_explosions: Vec<(ExactActorRef, MovementLocalPosition)>,
}

impl KingZelosEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        participants: &[(ExactActorRef, GameSessionId)],
        actors: &[ExactActorRef],
        now_ms: u64,
    ) -> Result<Self, CarrierError> {
        let mut owner = NativePhaseOwner::bind(
            runtime,
            Plan {
                roles: &ROLES,
                terminal: 1 << KING_ROLE,
            },
            participants,
        )?;
        let mut soldiers = Vec::new();
        for &actor in actors {
            if let Some(role) = ROLES
                .iter()
                .position(|r| runtime.matches_live_creature_identity(actor, r.creature.as_bytes()))
            {
                owner.attach(runtime, role, actor)?;
            } else if runtime.matches_live_creature_identity(actor, SOLDIER.as_bytes()) {
                soldiers.push(actor);
            } else {
                return Err(CarrierError::CreatureTargetMismatch);
            }
        }
        if owner.actors.iter().any(Option::is_none) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        for role in [RED_ROLE, KING_ROLE] {
            gates::release(
                runtime,
                owner.actors[role].ok_or(CarrierError::CreatureTargetMismatch)?,
                0,
            )?;
        }
        Ok(Self {
            owner,
            started_ms: now_ms,
            finished_ms: None,
            last_knight_death_ms: now_ms,
            opened: false,
            split: Split::Original,
            resurrection: Resurrection::Original,
            fetters: Vec::new(),
            blood: Vec::new(),
            soldiers,
            next_fetters_ms: None,
            rewar_shielded: false,
            next_adds_ms: now_ms.saturating_add(ADD_TICK_MS),
            shard_explosions: Vec::new(),
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.owner.current(runtime).is_ok()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.owner.actors.contains(&Some(actor))
            || matches!(self.split, Split::Shards { ref actors, .. } if actors.contains(&actor))
            || matches!(self.resurrection, Resurrection::Mass { actor: mass, .. } if mass == actor)
            || self.blood.contains(&actor)
            || self.fetters.contains(&actor)
    }

    pub fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.owner.actors[KING_ROLE] == Some(actor)
    }

    pub fn gate_destination(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        tile: MovementLocalPosition,
        now_ms: u64,
    ) -> Option<Option<MovementLocalPosition>> {
        (tile == GATE && self.is_current(runtime)).then(|| {
            (self.opened
                && !self.exit_due(now_ms)
                && self.owner.participants.contains(&(actor, session)))
            .then_some(ARRIVAL)
        })
    }

    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.owner.victors(runtime)
    }

    pub fn take_shard_explosions(&mut self) -> Vec<(ExactActorRef, MovementLocalPosition)> {
        std::mem::take(&mut self.shard_explosions)
    }

    pub fn exit_due(&self, now_ms: u64) -> bool {
        now_ms >= self.started_ms.saturating_add(ATTEMPT_US / 1000)
            || self
                .finished_ms
                .is_some_and(|at| now_ms >= at.saturating_add(60_000))
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now_ms: u64,
    ) -> Result<bool, CarrierError> {
        self.owner.current(runtime)?;
        let (_, position) = runtime.borrow_combat_death().projected_death(actor)?;
        let death_ms = runtime
            .borrow_combat_death()
            .projected_death_at_ms(actor)?
            .unwrap_or(now_ms);
        if let Some(role) = self.owner.actors.iter().position(|a| *a == Some(actor)) {
            if role == KING_ROLE && (!self.opened || self.exit_due(death_ms)) {
                return Err(CarrierError::PlanConflict);
            }
            let changed = self.owner.projected_death(runtime, actor)?;
            if changed {
                match role {
                    MAGNOR_ROLE => self.split = Split::Pending(position),
                    NARGOL_ROLE => self.resurrection = Resurrection::Pending,
                    KING_ROLE => self.finished_ms = Some(death_ms),
                    _ => self.last_knight_death_ms = self.last_knight_death_ms.max(death_ms),
                }
            }
            return Ok(changed);
        }
        if let Split::Shards { actors, dead } = &mut self.split
            && let Some(index) = actors.iter().position(|a| *a == actor)
            && *dead & (1 << index) == 0
        {
            *dead |= 1 << index;
            self.shard_explosions.push((actor, position));
            self.last_knight_death_ms = self.last_knight_death_ms.max(death_ms);
        }
        if matches!(self.resurrection, Resurrection::Mass { actor: mass, due_ms } if mass == actor && death_ms < due_ms)
        {
            self.resurrection = Resurrection::Finished;
            self.last_knight_death_ms = self.last_knight_death_ms.max(death_ms);
        }
        Ok(true)
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_ms: u64,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.owner.current(runtime)?;
        if self.finished_ms.is_some() {
            return Ok(());
        }
        if let Split::Pending(position) = self.split {
            let spots = nearby_cells(runtime, position, 2, &map_admits)
                .take(4)
                .collect::<Vec<_>>();
            let [a, b, c, d] = spots.as_slice() else {
                return Err(CarrierError::PlanConflict);
            };
            let health = runtime.companion_policy(SHARD)?.maximum_health;
            let before = runtime.encounter_parts().0.clone();
            let spawn = (|| {
                let actors: [ExactActorRef; 4] = runtime
                    .commit_quest_creature_spawn(&[
                        (SHARD, health, *a),
                        (SHARD, health, *b),
                        (SHARD, health, *c),
                        (SHARD, health, *d),
                    ])?
                    .try_into()
                    .map_err(|_| CarrierError::PlanConflict)?;
                gates::link_life(runtime, actors, SHARD)?;
                Ok::<_, CarrierError>(actors)
            })();
            match spawn {
                Ok(actors) => {
                    self.split = Split::Shards {
                        actors: Box::new(actors),
                        dead: 0,
                    }
                }
                Err(error) => {
                    *runtime.encounter_parts_mut().0 = before;
                    return Err(error);
                }
            }
        }
        if let Split::Shards { ref actors, dead } = self.split {
            for (index, actor) in (**actors).into_iter().enumerate() {
                if dead & (1 << index) == 0 && project_side_death(runtime, actor)? {
                    self.projected_death(runtime, actor, now_ms)?;
                    if !runtime.corpse_projection_pinned(actor) {
                        runtime.remove_encounter_actor(actor)?;
                    }
                }
            }
            if matches!(self.split, Split::Shards { dead: 15, .. }) {
                self.split = Split::Finished;
            }
        }
        match self.resurrection {
            Resurrection::Pending => {
                let actor = spawn(runtime, MASS, NARGOL_POST, &map_admits)?;
                self.resurrection = Resurrection::Mass {
                    actor,
                    due_ms: now_ms.saturating_add(RESURRECTION_MS),
                };
            }
            Resurrection::Mass { actor, due_ms } => {
                if project_side_death(runtime, actor)? {
                    self.projected_death(runtime, actor, now_ms)?;
                }
                if matches!(self.resurrection, Resurrection::Finished) || now_ms < due_ms {
                    return self.advance_ritual(runtime, now_ms, &map_admits);
                }
                let before = runtime.encounter_parts().0.clone();
                let result = (|| {
                    runtime.remove_encounter_actor(actor)?;
                    spawn(runtime, NARGOL, NARGOL_POST, &map_admits)
                })();
                match result {
                    Ok(actor) => {
                        self.owner.actors[NARGOL_ROLE] = Some(actor);
                        self.owner.progress.dead &= !(1 << NARGOL_ROLE);
                        self.resurrection = Resurrection::Original;
                    }
                    Err(error) => {
                        *runtime.encounter_parts_mut().0 = before;
                        return Err(error);
                    }
                }
            }
            _ => {}
        }
        self.advance_ritual(runtime, now_ms, &map_admits)
    }

    fn advance_ritual(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_ms: u64,
        map_admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.advance_adds(runtime, now_ms, map_admits)?;
        if !self.opened
            && matches!(self.split, Split::Finished)
            && matches!(self.resurrection, Resurrection::Finished)
            && self.owner.progress.dead() & DIRECT_KNIGHT_ROLES == DIRECT_KNIGHT_ROLES
        {
            gates::release(
                runtime,
                self.owner.actors[KING_ROLE].ok_or(CarrierError::CreatureTargetMismatch)?,
                ritual_damage_percent(self.started_ms, self.last_knight_death_ms),
            )?;
            self.opened = true;
        }
        Ok(())
    }

    fn advance_adds(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_ms: u64,
        map_admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        let add_tick = (now_ms >= self.next_adds_ms).then_some(self.next_adds_ms);
        if let Some(red) =
            self.owner.actors[RED_ROLE].filter(|a| runtime.contains_live_creature(*a))
        {
            let red_position = runtime.read_actor_position(red)?.position();
            for &blood in &self.blood {
                let Ok((_, death_at)) = runtime.borrow_combat_death().projected_death(blood) else {
                    continue;
                };
                if near(red_position, death_at, 1) {
                    let occurrence = format!(
                        "grave-blood:{:x?}:{}",
                        blood.placement_identity(),
                        blood.actor_local_generation()
                    );
                    let binding = format!("{occurrence}\0drowning");
                    let draw = occurrence_draw(runtime, blood, "king-zelos-drowning", 0)?;
                    let damage = 20_000 + (draw % 5_001) as i64;
                    gates::release(runtime, red, 100)?;
                    let result = runtime
                        .borrow_exact_actor_commit_at_us(now_ms.saturating_mul(1000))
                        .commit_damage(
                            red,
                            OwnerDamageCommand {
                                target: RED.as_bytes(),
                                occurrence: occurrence.as_bytes(),
                                binding: binding.as_bytes(),
                                damage,
                            },
                        );
                    if runtime.contains_live_creature(red) {
                        gates::release(runtime, red, 0)?;
                    }
                    result?;
                    if project_side_death(runtime, red)? {
                        self.projected_death(runtime, red, now_ms)?;
                        break;
                    }
                }
            }
            self.blood.retain(|a| runtime.contains_live_creature(*a));
            if let Some(tick) = add_tick
                && self.blood.len() < 3
                && runtime.contains_live_creature(red)
            {
                let draw = occurrence_draw(runtime, red, "king-zelos-blood-position", tick)?;
                let spot = at(
                    RED_POST.x + (draw % 9) as i32 - 4,
                    RED_POST.y + (draw / 9 % 9) as i32 - 4,
                    RED_POST.floor,
                );
                if map_admits(runtime, spot) && runtime.native_summon_cell_free(spot) {
                    self.blood.push(spawn(runtime, BLOOD, spot, map_admits)?);
                }
            }
        }
        if let Some(rewar) =
            self.owner.actors[REWAR_ROLE].filter(|a| runtime.contains_live_creature(*a))
        {
            self.fetters.retain(|a| runtime.contains_live_creature(*a));
            self.update_rewar_shield(runtime, rewar, map_admits)?;
            if self.next_fetters_ms.is_none()
                && self.owner.participants.iter().any(|(a, s)| {
                    runtime.player_control_facts(*a, *s).is_ok()
                        && runtime
                            .read_actor_position(*a)
                            .is_ok_and(|p| near(p.position(), REWAR_POST, 8))
                })
            {
                self.next_fetters_ms = Some(now_ms);
            }
            if let Some(due) = self.next_fetters_ms.filter(|due| now_ms >= *due) {
                let mut spots = [
                    at(33461, 31562, 13),
                    at(33465, 31562, 13),
                    at(33463, 31560, 13),
                    at(33463, 31564, 13),
                ];
                let draw = occurrence_draw(runtime, rewar, "king-zelos-fetter-wave", due)?;
                spots.rotate_left((draw % 4) as usize);
                let want = FETTER_CAP.saturating_sub(self.fetters.len()).min(2);
                for spot in spots
                    .into_iter()
                    .filter(|p| map_admits(runtime, *p) && runtime.native_summon_cell_free(*p))
                    .take(want)
                    .collect::<Vec<_>>()
                {
                    self.fetters.push(spawn(runtime, FETTER, spot, map_admits)?);
                    self.update_rewar_shield(runtime, rewar, map_admits)?;
                }
                self.next_fetters_ms = Some(now_ms.saturating_add(FETTER_WAVE_MS));
            }
        }
        self.soldiers.retain(|a| runtime.contains_live_creature(*a));
        if add_tick.is_some()
            && self
                .soldiers
                .iter()
                .filter(|a| {
                    runtime
                        .read_actor_position(**a)
                        .is_ok_and(|p| near(p.position(), KING_POST, 9))
                })
                .count()
                < 3
        {
            let spot = nearby_cells(runtime, KING_POST, 4, map_admits).next();
            if let Some(spot) = spot {
                self.soldiers
                    .push(spawn(runtime, SOLDIER, spot, map_admits)?);
            }
        }
        if add_tick.is_some() {
            self.next_adds_ms = now_ms.saturating_add(ADD_TICK_MS);
        }
        Ok(())
    }

    fn update_rewar_shield(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        rewar: ExactActorRef,
        map_admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        let shielded = !self.fetters.is_empty();
        if self.rewar_shielded == shielded {
            return Ok(());
        }
        // Either the centre, form and damage policy all publish, or the next
        // owner turn retries the same transition against the same actor.
        let before = runtime.encounter_parts().0.clone();
        let transition = (|| {
            Self::move_rewar_to_center(runtime, rewar, map_admits)?;
            let snapshot = runtime.companion_snapshot(rewar)?;
            let form = if shielded {
                "oteryn:creature.rewar_the_bloody_inv"
            } else {
                REWAR
            };
            let change = runtime.prepare_creature_profile_transformation(&snapshot, form)?;
            runtime.commit_creature_profile_transformation(change)?;
            gates::release(runtime, rewar, if shielded { 0 } else { 100 })
        })();
        if let Err(error) = transition {
            *runtime.encounter_parts_mut().0 = before;
            return Err(error);
        }
        self.rewar_shielded = shielded;
        Ok(())
    }

    fn move_rewar_to_center(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        map_admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        let from = runtime.read_actor_position(actor)?;
        if from.position() != REWAR_POST
            && map_admits(runtime, REWAR_POST)
            && runtime.native_summon_cell_free(REWAR_POST)
        {
            runtime
                .borrow_movement_position()
                .commit_creature_relocation(actor, from, REWAR_POST)?;
        }
        Ok(())
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.owner.current(runtime)?;
        let actors = self
            .owner
            .actors
            .iter()
            .flatten()
            .copied()
            .chain(
                self.soldiers
                    .iter()
                    .chain(&self.fetters)
                    .chain(&self.blood)
                    .copied(),
            )
            .chain(
                match &self.split {
                    Split::Shards { actors, .. } => Some(**actors),
                    _ => None,
                }
                .into_iter()
                .flatten(),
            )
            .chain(match self.resurrection {
                Resurrection::Mass { actor, .. } => Some(actor),
                _ => None,
            });
        for actor in actors {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }
}

fn occurrence_draw(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    purpose: &str,
    ordinal: u64,
) -> Result<u64, CarrierError> {
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(&actor.placement_identity()[..8]);
    occurrence[8..].copy_from_slice(&actor.actor_local_generation().to_be_bytes());
    deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
        DecisionOccurrenceId::from_bytes(occurrence),
        purpose,
        ordinal,
    )
    .map_err(|_| CarrierError::PlanConflict)
}

fn ritual_damage_percent(start_ms: u64, completion_ms: u64) -> u8 {
    if completion_ms.saturating_sub(start_ms) > RITUAL_MS {
        50
    } else {
        100
    }
}

fn project_side_death(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Result<bool, CarrierError> {
    let mut deaths = runtime.borrow_combat_death();
    if deaths.projected_death(actor).is_ok() {
        return Ok(true);
    }
    let Ok(receipt) = deaths.committed_lethal_receipt(actor) else {
        return Ok(false);
    };
    deaths.project_committed_lethal(receipt)?;
    Ok(true)
}

fn spawn(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    position: MovementLocalPosition,
    map_admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
) -> Result<ExactActorRef, CarrierError> {
    if !map_admits(runtime, position) || !runtime.native_summon_cell_free(position) {
        return Err(CarrierError::PlanConflict);
    }
    let maximum = runtime.companion_policy(key)?.maximum_health;
    runtime
        .commit_quest_creature_spawn(&[(key, maximum, position)])?
        .into_iter()
        .next()
        .ok_or(CarrierError::PlanConflict)
}

fn nearby_cells<'a>(
    runtime: &'a ChannelRuntimeV1,
    center: MovementLocalPosition,
    radius: i32,
    map_admits: &'a impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
) -> impl Iterator<Item = MovementLocalPosition> + 'a {
    (0..=radius)
        .flat_map(move |ring| {
            (-ring..=ring).flat_map(move |x| {
                (-ring..=ring)
                    .filter(move |y| x.abs().max(y.abs()) == ring)
                    .map(move |y| at(center.x + x, center.y + y, center.floor))
            })
        })
        .filter(|&p| map_admits(runtime, p) && runtime.native_summon_cell_free(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn king_zelos_ritual_penalty_starts_after_six_minutes() {
        let start = 23_000;
        assert_eq!(ritual_damage_percent(start, start + RITUAL_MS), 100);
        assert_eq!(ritual_damage_percent(start, start + RITUAL_MS + 1), 50);
    }
}

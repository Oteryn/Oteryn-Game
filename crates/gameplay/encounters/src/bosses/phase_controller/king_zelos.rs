//! Crystal 201189f8: actions_king_zelos_lever.lua and grave_danger_king_zelos.lua.
use super::{NativePhaseOwner, Plan, Role, gates};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    OwnerDamageCommand,
};

pub const ATTEMPT_US: u64 = 24 * 60 * 1_000_000;
// Crystal 201189f8 actions_king_zelos_lever.lua and grave_danger_king_zelos.lua.
// Dispatch uses these coordinates by value. The fixed numeric JSON array
// is also a Rust array expression, so these bindings can remain const.
const POINTS: [[i32; 3]; 4] =
    include!("../../../../../../content/encounters/bosses/king-zelos-passages.json");
const fn point(index: usize) -> MovementLocalPosition {
    let [x, y, z] = POINTS[index];
    assert!(z >= 0 && z <= 15);
    let floor = z as i16;
    at(x, y, floor)
}
#[test]
fn public_points_are_distinct_json_triples() -> Result<(), serde_json::Error> {
    let points: [[i32; 3]; 4] = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/king-zelos-passages.json"
    ))?;
    assert_eq!(points, POINTS);
    assert_eq!(
        points
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    Ok(())
}
pub const EXIT: MovementLocalPosition = point(0);
const RITUAL_MS: u64 = 6 * 60 * 1_000;
const RESURRECTION_MS: u64 = 30_000;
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

static NARGOL_POST: std::sync::LazyLock<MovementLocalPosition> = std::sync::LazyLock::new(|| {
    let (x, y, floor) = DATA.nargol_post;
    at(x, y, floor)
});

static RED_POST: std::sync::LazyLock<MovementLocalPosition> = std::sync::LazyLock::new(|| {
    let (x, y, floor) = DATA.red_post;
    at(x, y, floor)
});

static REWAR_POST: std::sync::LazyLock<MovementLocalPosition> = std::sync::LazyLock::new(|| {
    let (x, y, floor) = DATA.rewar_post;
    at(x, y, floor)
});

static KING_POST: std::sync::LazyLock<MovementLocalPosition> = std::sync::LazyLock::new(|| {
    let (x, y, floor) = DATA.king_post;
    at(x, y, floor)
});

pub const LEGACY_EXIT: MovementLocalPosition = point(1);
pub const GATE: MovementLocalPosition = point(2);
pub const ARRIVAL: MovementLocalPosition = point(3);
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleRow<'a> {
    creature: &'a str,
    after: u64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    roles: [RoleRow<'a>; 5],
    nargol_post: (i32, i32, i16),
    red_post: (i32, i32, i16),
    rewar_post: (i32, i32, i16),
    king_post: (i32, i32, i16),
    fetters: [(i32, i32, i16); 4],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/king-zelos.json"
    ))
    .expect("invalid embedded king-zelos")
});
static ROLES: std::sync::LazyLock<[Role; 5]> = std::sync::LazyLock::new(|| {
    DATA.roles.each_ref().map(|row| Role {
        creature: row.creature,
        after: row.after,
    })
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.roles.len(), 5);
    assert!(DATA.roles.iter().enumerate().all(|(i, row)| {
        !DATA.roles[..i]
            .iter()
            .any(|other| other.creature == row.creature)
    }));
    assert_eq!(DATA.fetters.len(), 4);
    assert!(
        DATA.fetters
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.fetters[..i].iter().any(|other| other == row))
    );
}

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
    next_fetters_ms: u64,
    rewar_shielded: bool,
    next_blood_ms: u64,
    next_soldier_ms: u64,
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
                roles: &*ROLES,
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
            next_fetters_ms: now_ms,
            rewar_shielded: false,
            next_blood_ms: now_ms.saturating_add(10_000),
            next_soldier_ms: now_ms.saturating_add(15_000),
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
                let actor = spawn(runtime, MASS, *NARGOL_POST, &map_admits)?;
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
                    spawn(runtime, ROLES[1].creature, *NARGOL_POST, &map_admits)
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
        if let Some(red) =
            self.owner.actors[RED_ROLE].filter(|a| runtime.contains_live_creature(*a))
        {
            let at = runtime.read_actor_position(red)?.position();
            for &blood in &self.blood {
                let Ok((_, death_at)) = runtime.borrow_combat_death().projected_death(blood) else {
                    continue;
                };
                if near(at, death_at, 1) {
                    let occurrence = format!(
                        "grave-blood:{:x?}:{}",
                        blood.placement_identity(),
                        blood.actor_local_generation()
                    );
                    let binding = format!("{occurrence}\0drowning");
                    gates::release(runtime, red, 100)?;
                    let result = runtime
                        .borrow_exact_actor_commit_at_us(now_ms.saturating_mul(1000))
                        .commit_damage(
                            red,
                            OwnerDamageCommand {
                                target: ROLES[3].creature.as_bytes(),
                                occurrence: occurrence.as_bytes(),
                                binding: binding.as_bytes(),
                                damage: 22_500,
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
            if now_ms >= self.next_blood_ms && self.blood.len() < 3 {
                let spot = nearby_cells(runtime, *RED_POST, 4, map_admits).next();
                if let Some(spot) = spot {
                    self.blood.push(spawn(runtime, BLOOD, spot, map_admits)?);
                }
                self.next_blood_ms = now_ms.saturating_add(10_000);
            }
        }
        if let Some(rewar) =
            self.owner.actors[REWAR_ROLE].filter(|a| runtime.contains_live_creature(*a))
        {
            self.fetters.retain(|a| runtime.contains_live_creature(*a));
            self.update_rewar_shield(runtime, rewar, map_admits)?;
            if now_ms >= self.next_fetters_ms
                && self.owner.participants.iter().any(|(a, s)| {
                    runtime.player_control_facts(*a, *s).is_ok()
                        && runtime
                            .read_actor_position(*a)
                            .is_ok_and(|p| near(p.position(), *REWAR_POST, 8))
                })
            {
                let spots = DATA.fetters.map(|(x, y, floor)| at(x, y, floor));
                for spot in spots
                    .into_iter()
                    .filter(|p| map_admits(runtime, *p) && runtime.native_summon_cell_free(*p))
                    .take(2)
                    .collect::<Vec<_>>()
                {
                    self.fetters.push(spawn(runtime, FETTER, spot, map_admits)?);
                    self.update_rewar_shield(runtime, rewar, map_admits)?;
                }
                self.next_fetters_ms = now_ms.saturating_add(20_000);
            }
        }
        self.soldiers.retain(|a| runtime.contains_live_creature(*a));
        if now_ms >= self.next_soldier_ms
            && self
                .soldiers
                .iter()
                .filter(|a| {
                    runtime
                        .read_actor_position(**a)
                        .is_ok_and(|p| near(p.position(), *KING_POST, 9))
                })
                .count()
                < 3
        {
            let spot = nearby_cells(runtime, *KING_POST, 4, map_admits).next();
            if let Some(spot) = spot {
                self.soldiers
                    .push(spawn(runtime, SOLDIER, spot, map_admits)?);
            }
            self.next_soldier_ms = now_ms.saturating_add(15_000);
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
                ROLES[2].creature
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
        if from.position() != *REWAR_POST
            && map_admits(runtime, *REWAR_POST)
            && runtime.native_summon_cell_free(*REWAR_POST)
        {
            runtime
                .borrow_movement_position()
                .commit_creature_relocation(actor, from, *REWAR_POST)?;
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

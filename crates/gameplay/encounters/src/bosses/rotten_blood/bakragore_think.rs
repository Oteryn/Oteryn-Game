//! Crystal bakragore.lua:312-611: Bakragore's summons, room tracking and the one-shot echo spawn.
//! Agony stacks and the centre teleport cycle are the shared Chagorz owners (chagorz_think.rs).

type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/rotten-blood-bakragore/mechanics.json",
    bakragore_key: Key,
    mushroom_key: Key,
    pillar_key: Key,
    elder_bloodjaw_key: Key,
    agony_room_centre: (i32,i32,i16),
    agony_room_range_tiles: u16,
    agony_room_default_y_tiles: u16,
    agony_check_interval_ms: u64,
    summon_count_range_tiles: u16,
    summon_offset_tiles: u8,
    summon_floor: u8,
    final_taint_level: u8,
    echo_check_range_tiles: u16,
    teleport_census_range_tiles: u16,
    storage: [Key; 4],
    echo_key: [Key; 4],
    echo_at: [(i32,i32,i16); 4],
    flame_at: [(i32,i32,i16); 4],
    flame_item: [u16; 4],
    flame_reset_item: [u16; 4],
    pillar_at: [(i32,i32,i16); 4],
    pillar_item: [u16; 4],
    pillar_reset_item: [u16; 4],
}

use super::{
    RoomPosition,
    chagorz_think::{CentreTeleport, TeleportCycle},
};

pub const BAKRAGORE_KEY: &str = FACTS.bakragore_key;
pub const MUSHROOM_KEY: &str = FACTS.mushroom_key;
pub const PILLAR_KEY: &str = FACTS.pillar_key;
pub const ELDER_BLOODJAW_KEY: &str = FACTS.elder_bloodjaw_key;
pub const BAKRAGORE_ROOM_CENTRE: RoomPosition = {
    let (x, y, floor) =
        oteryn_gameplay_content::content::native_rotten_blood_callbacks::rooms::BAKRAGORE;
    RoomPosition { x, y, floor }
};
pub const AGONY_ROOM_CENTRE: RoomPosition = {
    let (x, y, floor) = FACTS.agony_room_centre;
    RoomPosition { x, y, floor }
};
pub const AGONY_ROOM_RANGE_TILES: u16 = FACTS.agony_room_range_tiles;
pub const AGONY_ROOM_DEFAULT_Y_TILES: u16 = FACTS.agony_room_default_y_tiles;
pub const AGONY_CHECK_INTERVAL_MS: u64 = FACTS.agony_check_interval_ms;
pub const SUMMON_COUNT_RANGE_TILES: u16 = FACTS.summon_count_range_tiles;
pub const SUMMON_OFFSET_TILES: u8 = FACTS.summon_offset_tiles;
pub const SUMMON_FLOOR: u8 = FACTS.summon_floor;
pub const FINAL_TAINT_LEVEL: u8 = FACTS.final_taint_level;
pub const ECHO_CHECK_RANGE_TILES: u16 = FACTS.echo_check_range_tiles;
pub const TELEPORT_CENSUS_RANGE_TILES: u16 = FACTS.teleport_census_range_tiles;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Essence {
    pub storage: &'static str,
    pub echo_key: &'static str,
    pub echo_at: RoomPosition,
    pub flame_at: RoomPosition,
    pub flame_item: u16,
    pub flame_reset_item: u16,
    pub pillar_at: RoomPosition,
    pub pillar_item: u16,
    pub pillar_reset_item: u16,
}

/// bakragore.lua:369-414, in donor index order.
pub const ESSENCES: [Essence; 4] = [essence(0), essence(1), essence(2), essence(3)];

const fn essence(i: usize) -> Essence {
    const fn at((x, y, floor): (i32, i32, i16)) -> RoomPosition {
        RoomPosition { x, y, floor }
    }
    Essence {
        storage: FACTS.storage[i],
        echo_key: FACTS.echo_key[i],
        echo_at: at(FACTS.echo_at[i]),
        flame_at: at(FACTS.flame_at[i]),
        flame_item: FACTS.flame_item[i],
        flame_reset_item: FACTS.flame_reset_item[i],
        pillar_at: at(FACTS.pillar_at[i]),
        pillar_item: FACTS.pillar_item[i],
        pillar_reset_item: FACTS.pillar_reset_item[i],
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BakragoreEffect {
    StartTeleportCycle,
    /// Passed to the native Item owner; this request alone mints no Item.
    CreateCentreTeleport(CentreTeleport),
    Spawn {
        creature_key: &'static str,
        around: RoomPosition,
        offset_tiles: u8,
    },
    /// Forget agony tracking for every player not listed, then run the shared check over them.
    RunAgonyCheck {
        room_players: Vec<u64>,
    },
    /// Boss storage 88888.
    SetEssenceCount {
        count: u8,
    },
    SpawnEcho {
        creature_key: &'static str,
        at: RoomPosition,
    },
    ResetEssence {
        storage: &'static str,
    },
    TransformItem {
        at: RoomPosition,
        from: u16,
        to: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EchoPlayer {
    pub actor: u64,
    pub position: RoomPosition,
    pub taint_level: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct BakragoreThinkFacts<'a> {
    pub now_ms: u64,
    /// Elapsed source onThink interval; independent of absolute timer time.
    pub interval_ms: u64,
    pub teleport_paused: bool,
    /// Elder Bloodjaw in the source centre spectator box (15 tiles, same floor).
    pub teleport_bloodjaw_present: bool,
    pub boss: RoomPosition,
    pub mechanics_disabled: bool,
    pub bloodjaw_spawn_paused: bool,
    pub bloodjaw_target: u8,
    pub nearby_bloodjaws: u8,
    pub nearby_mushrooms: u8,
    pub nearby_pillars: u8,
    /// Active flags of the four essence storages (> 0), in ESSENCES order.
    pub active_essences: [bool; 4],
    /// Players the caller read on floor 15 around the room (filtered here).
    pub players: &'a [EchoPlayer],
}

pub fn counts_summon(boss: RoomPosition, other: RoomPosition) -> bool {
    boss.in_range(other, SUMMON_COUNT_RANGE_TILES)
}

/// Crystal201189f bakragore.lua:443 passes20 in X and0 in Y.
/// src/map/spectators.cpp:181–184 normalizes0 to the default viewport;
/// src/map/map_const.hpp:20–23 defines its Y extent as6+5=11.
pub fn in_agony_room(position: RoomPosition) -> bool {
    position.floor == AGONY_ROOM_CENTRE.floor
        && position.y.abs_diff(AGONY_ROOM_CENTRE.y) <= u32::from(AGONY_ROOM_DEFAULT_Y_TILES)
        && position.x.abs_diff(AGONY_ROOM_CENTRE.x) <= u32::from(AGONY_ROOM_RANGE_TILES)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BakragoreThinkOwner {
    initialized: bool,
    echoes_checked: bool,
    agony_elapsed_ms: u64,
    teleport: TeleportCycle,
}

impl Default for BakragoreThinkOwner {
    fn default() -> Self {
        Self {
            initialized: false,
            echoes_checked: false,
            agony_elapsed_ms: 0,
            teleport: TeleportCycle::new(BAKRAGORE_ROOM_CENTRE),
        }
    }
}

impl BakragoreThinkOwner {
    pub fn think(&mut self, facts: &BakragoreThinkFacts<'_>) -> Vec<BakragoreEffect> {
        let mut effects = Vec::new();
        if !self.initialized {
            self.teleport.start(facts.now_ms);
            effects.push(BakragoreEffect::StartTeleportCycle);
            self.initialized = true;
        }
        // The source pause branch rearms before reading the centre census.
        let boss_in_centre = facts.teleport_paused
            || BAKRAGORE_ROOM_CENTRE.in_range(facts.boss, TELEPORT_CENSUS_RANGE_TILES);
        if let Some(teleport) = self.teleport.due(
            facts.now_ms,
            boss_in_centre,
            facts.teleport_paused,
            facts.teleport_bloodjaw_present,
        ) {
            effects.push(BakragoreEffect::CreateCentreTeleport(teleport));
        }

        if !facts.mechanics_disabled {
            effects.extend(
                population(&BakragorePopulationFacts {
                    boss: facts.boss,
                    mechanics_disabled: facts.mechanics_disabled,
                    bloodjaw_spawn_paused: facts.bloodjaw_spawn_paused,
                    bloodjaw_target: facts.bloodjaw_target,
                    nearby_bloodjaws: facts.nearby_bloodjaws,
                    nearby_mushrooms: facts.nearby_mushrooms,
                    nearby_pillars: facts.nearby_pillars,
                })
                .into_iter()
                .map(|spawn| BakragoreEffect::Spawn {
                    creature_key: spawn.creature_key,
                    around: spawn.around,
                    offset_tiles: spawn.offset_tiles,
                }),
            );
            self.agony_elapsed_ms = self.agony_elapsed_ms.saturating_add(facts.interval_ms);
            if self.agony_elapsed_ms >= AGONY_CHECK_INTERVAL_MS {
                // Source checkTime resets to zero; it does not carry overshoot.
                self.agony_elapsed_ms = 0;
                effects.push(BakragoreEffect::RunAgonyCheck {
                    room_players: facts
                        .players
                        .iter()
                        .filter(|player| in_agony_room(player.position))
                        .map(|player| player.actor)
                        .collect(),
                });
            }
        }

        if !self.echoes_checked {
            let count = facts
                .active_essences
                .iter()
                .filter(|active| **active)
                .count() as u8;
            effects.push(BakragoreEffect::SetEssenceCount { count });
            if count > 0 {
                let mut nearby_players = facts.players.iter().filter(|player| {
                    BAKRAGORE_ROOM_CENTRE.in_range(player.position, ECHO_CHECK_RANGE_TILES)
                });
                let spawn = nearby_players
                    .next()
                    .is_some_and(|first| first.taint_level >= FINAL_TAINT_LEVEL)
                    && nearby_players.all(|player| player.taint_level >= FINAL_TAINT_LEVEL);
                for (essence, active) in ESSENCES.iter().zip(facts.active_essences) {
                    if !active {
                        continue;
                    }
                    if spawn {
                        effects.push(BakragoreEffect::SpawnEcho {
                            creature_key: essence.echo_key,
                            at: essence.echo_at,
                        });
                    }
                    effects.push(BakragoreEffect::ResetEssence {
                        storage: essence.storage,
                    });
                    effects.push(BakragoreEffect::TransformItem {
                        at: essence.flame_at,
                        from: essence.flame_item,
                        to: essence.flame_reset_item,
                    });
                    effects.push(BakragoreEffect::TransformItem {
                        at: essence.pillar_at,
                        from: essence.pillar_item,
                        to: essence.pillar_reset_item,
                    });
                }
            }
            self.echoes_checked = true;
        }
        effects
    }
}

/// Exact source population inputs; timers, agony and essence state are separate phases.
#[derive(Clone, Copy, Debug)]
pub struct BakragorePopulationFacts {
    pub boss: RoomPosition,
    pub mechanics_disabled: bool,
    pub bloodjaw_spawn_paused: bool,
    pub bloodjaw_target: u8,
    pub nearby_bloodjaws: u8,
    pub nearby_mushrooms: u8,
    pub nearby_pillars: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BakragorePopulationSpawn {
    pub creature_key: &'static str,
    pub around: RoomPosition,
    pub offset_tiles: u8,
}

pub fn population(facts: &BakragorePopulationFacts) -> Vec<BakragorePopulationSpawn> {
    let mut effects = Vec::new();
    if facts.mechanics_disabled {
        return effects;
    }
    if !facts.bloodjaw_spawn_paused {
        add_spawns(
            &mut effects,
            ELDER_BLOODJAW_KEY,
            facts.bloodjaw_target.saturating_sub(facts.nearby_bloodjaws),
            facts.boss,
        );
    }
    add_spawns(
        &mut effects,
        MUSHROOM_KEY,
        SUMMON_FLOOR.saturating_sub(facts.nearby_mushrooms),
        facts.boss,
    );
    add_spawns(
        &mut effects,
        PILLAR_KEY,
        SUMMON_FLOOR.saturating_sub(facts.nearby_pillars),
        facts.boss,
    );
    effects
}

fn add_spawns(
    effects: &mut Vec<BakragorePopulationSpawn>,
    creature_key: &'static str,
    count: u8,
    around: RoomPosition,
) {
    effects.extend((0..count).map(|_| BakragorePopulationSpawn {
        creature_key,
        around,
        offset_tiles: SUMMON_OFFSET_TILES,
    }));
}

#[cfg(test)]
#[path = "bakragore_think_tests.rs"]
mod tests;

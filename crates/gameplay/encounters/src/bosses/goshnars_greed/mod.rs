//! Crystal Goshnar's Greed room: soul chain and Greedbeast/Soul Sphere immunity cycle.
//! See packet W01a-2-greed-souls. Donor closure counters are global per MonsterType.
//! BOSS_RAID0 §6 / D26 explicitly selects independent activity Instances per party;
//! this owner therefore retains source-type sharing inside that isolated activity,
//! not cross-party global Lua state. This is the accepted Instance ownership
//! difference, not a claim that Crystal has per-room closure variables.

type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/soul-war-greed/mechanics.json",
    greedbeast: Key,
    soulsnatcher: Key,
    weak_soul: Key,
    strong_soul: Key,
    powerful_soul: Key,
    soul_sphere: Key,
    goshnars_greed: Key,
    transform_ms: u64,
    sphere_step_ms: u64,
    immune_release_ms: u64,
    greedbeast_kills_for_sphere: u32,
    boss_speed: u16,
    reflect_percent_per_element: u8,
    soulsnatcher_damage_min: u32,
    soulsnatcher_damage_max: u32,
    boss_home: (i32,i32,i16),
    boss_sphere_spot: (i32,i32,i16),
    sphere_spawn: (i32,i32,i16),
    greedbeast_spawn: (i32,i32,i16),
    soulsnatcher_spawn: (i32,i32,i16),
    soul_spawn: (i32,i32,i16),
    buff_defense: i32,
    buff_health: i32,
    spawn_ms: u64,
}

use crate::bosses::rotten_blood::RoomPosition;
use std::collections::BTreeMap;

pub const GREEDBEAST: &str = FACTS.greedbeast;
pub const SOULSNATCHER: &str = FACTS.soulsnatcher;
pub const WEAK_SOUL: &str = FACTS.weak_soul;
pub const STRONG_SOUL: &str = FACTS.strong_soul;
pub const POWERFUL_SOUL: &str = FACTS.powerful_soul;
pub const SOUL_SPHERE: &str = FACTS.soul_sphere;
pub const GOSHNARS_GREED: &str = FACTS.goshnars_greed;
pub const TRANSFORM_MS: u64 = FACTS.transform_ms;
pub const SPHERE_STEP_MS: u64 = FACTS.sphere_step_ms;
pub const IMMUNE_RELEASE_MS: u64 = FACTS.immune_release_ms;
pub const GREEDBEAST_KILLS_FOR_SPHERE: u32 = FACTS.greedbeast_kills_for_sphere;
pub const BOSS_SPEED: u16 = FACTS.boss_speed;
pub const REFLECT_PERCENT_PER_ELEMENT: u8 = FACTS.reflect_percent_per_element;
pub const SOULSNATCHER_DAMAGE_MIN: u32 = FACTS.soulsnatcher_damage_min;
pub const SOULSNATCHER_DAMAGE_MAX: u32 = FACTS.soulsnatcher_damage_max;
pub const BOSS_HOME: RoomPosition = {
    let (x, y, floor) = FACTS.boss_home;
    RoomPosition { x, y, floor }
};
pub const BOSS_SPHERE_SPOT: RoomPosition = {
    let (x, y, floor) = FACTS.boss_sphere_spot;
    RoomPosition { x, y, floor }
};
pub const SPHERE_SPAWN: RoomPosition = {
    let (x, y, floor) = FACTS.sphere_spawn;
    RoomPosition { x, y, floor }
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Deserialize)]
pub enum GreedMinion {
    Greedbeast,
    Soulsnatcher,
    WeakSoul,
    StrongSoul,
    PowerfulSoul,
}

impl GreedMinion {
    pub fn from_creature_key(key: &str) -> Option<Self> {
        match key {
            GREEDBEAST => Some(Self::Greedbeast),
            SOULSNATCHER => Some(Self::Soulsnatcher),
            WEAK_SOUL => Some(Self::WeakSoul),
            STRONG_SOUL => Some(Self::StrongSoul),
            POWERFUL_SOUL => Some(Self::PowerfulSoul),
            _ => None,
        }
    }

    pub const fn creature_key(self) -> &'static str {
        match self {
            Self::Greedbeast => GREEDBEAST,
            Self::Soulsnatcher => SOULSNATCHER,
            Self::WeakSoul => WEAK_SOUL,
            Self::StrongSoul => STRONG_SOUL,
            Self::PowerfulSoul => POWERFUL_SOUL,
        }
    }

    pub const fn spawn_position(self) -> RoomPosition {
        match self {
            Self::Greedbeast => {
                let (x, y, floor) = FACTS.greedbeast_spawn;
                RoomPosition { x, y, floor }
            }
            Self::Soulsnatcher => {
                let (x, y, floor) = FACTS.soulsnatcher_spawn;
                RoomPosition { x, y, floor }
            }
            Self::WeakSoul | Self::StrongSoul | Self::PowerfulSoul => {
                let (x, y, floor) = FACTS.soul_spawn;
                RoomPosition { x, y, floor }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GreedEffect {
    /// Resume the same synchronous Lua callback after actual createMonster feedback.
    FinishBossThink {
        interval_ms: u64,
    },
    TeleportMagic {
        position: RoomPosition,
    },
    SpawnMonster {
        creature_key: &'static str,
        position: RoomPosition,
        forced: bool,
    },
    RemoveMonster {
        instance: u64,
    },
    PlayerHealthLoss {
        actor: u64,
        amount: u32,
    },
    /// Adds 10% reflection to physical, fire, earth, energy, ice, holy, and death.
    BossBuff {
        reflect_percent_per_element: u8,
        defense: i32,
        max_health: i32,
        health: i32,
    },
    BossImmune {
        immune: bool,
    },
    BossTeleport {
        position: RoomPosition,
    },
    BossSpeed {
        speed: u16,
    },
    RemoveSoulSphere {
        instance: Option<u64>,
    },
    SphereMove {
        instance: u64,
        position: RoomPosition,
    },
    BossHealFull,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GreedRefusal {
    InvalidDamageDraw,
    InvalidPlacementDraw,
}

/// Crystal 201189f src/map/map.cpp:257-280: extended placement shuffles
/// the first four offsets separately from the remaining eight, after trying
/// the exact centre. Map/PZ/teleport/sight and occupancy remain owner checks.
pub fn extended_spawn_offsets(
    mut draw_below: impl FnMut(u32) -> u32,
) -> Result<[(i32, i32); 12], GreedRefusal> {
    let mut offsets = DATA.offsets;
    let (first, remaining) = offsets.split_at_mut(4);
    for group in [first, remaining] {
        for index in (1..group.len()).rev() {
            let bound = (index + 1) as u32;
            let selected = draw_below(bound);
            if selected >= bound {
                return Err(GreedRefusal::InvalidPlacementDraw);
            }
            group.swap(index, selected as usize);
        }
    }
    Ok(offsets)
}

#[derive(Clone, Debug, Default)]
pub struct GoshnarsGreedRoom {
    scheduled: Vec<(u64, GreedEffect)>,
    opening_pending: bool,
    // Crystal 201189f weak_soul.lua:92-104 (and the other soul types): the
    // counter belongs to the MonsterType's Lua closure, not an actor incarnation.
    minion_ms: BTreeMap<GreedMinion, u64>,
    sphere_clock: (u64, bool),
    latest_sphere: Option<u64>,
    greedbeast_kills: u32,
    sphere_kills: u32,
    sphere_present: bool,
    immune_cycle: Option<u64>,
}

impl GoshnarsGreedRoom {
    /// Every successful source spawn resets that type's shared closure counter.
    pub fn minion_spawned(&mut self, minion: GreedMinion) {
        self.minion_ms.insert(minion, 0);
    }

    /// Lever `onUseExtra`: schedules the room's three opening greed spawns.
    pub fn lever_pulled(&mut self, now_ms: u64) {
        self.lever_pulled_with_elapsed(now_ms, 0);
    }

    /// Recovered handoff preserves the original use delays, including when the
    /// current process clock is younger than the durable handoff receipt.
    pub fn lever_pulled_with_elapsed(&mut self, now_ms: u64, elapsed_ms: u64) {
        self.begin_fight();
        self.opening_pending = true;
        let start = self.scheduled.len();
        for minion in DATA.opening {
            // Delay data is independent of this process's monotonic epoch.
            self.schedule_greed_spawn(minion, 0);
        }
        for (delay, _) in &mut self.scheduled[start..] {
            *delay = now_ms.saturating_add(delay.saturating_sub(elapsed_ms));
        }
    }

    /// Goshnar's Greed spawn callback: resets room counters and makes the boss immune.
    pub fn boss_spawned(&mut self) -> Vec<GreedEffect> {
        // The lever schedules this fight before its boss spawn callback arrives.
        if !self.opening_pending {
            self.begin_fight();
        }
        self.opening_pending = false;
        self.minion_ms.clear();
        self.sphere_clock = (0, false);
        self.latest_sphere = None;
        self.greedbeast_kills = 0;
        self.sphere_kills = 0;
        self.sphere_present = false;
        self.immune_cycle = None;
        vec![GreedEffect::BossImmune { immune: true }]
    }

    /// Advances one minion callback; `zone_players` are actors inside the boss zone.
    pub fn minion_think(
        &mut self,
        instance: u64,
        minion: GreedMinion,
        interval_ms: u64,
        now_ms: u64,
        zone_players: &[u64],
        mut draw: impl FnMut() -> u32,
    ) -> Result<Vec<GreedEffect>, GreedRefusal> {
        if minion == GreedMinion::Greedbeast {
            // Greedbeast has no think callback in the Crystal donor.
            return Ok(vec![]);
        }

        let mut next = self.clone();
        let elapsed = next
            .minion_ms
            .get(&minion)
            .copied()
            .unwrap_or(0)
            .saturating_add(interval_ms);
        if elapsed != TRANSFORM_MS {
            next.minion_ms.insert(minion, elapsed);
            *self = next;
            return Ok(vec![]);
        }
        next.minion_ms.insert(minion, 0);

        let effects = match minion {
            GreedMinion::WeakSoul => vec![
                GreedEffect::SpawnMonster {
                    creature_key: STRONG_SOUL,
                    position: minion.spawn_position(),
                    forced: false,
                },
                GreedEffect::RemoveMonster { instance },
            ],
            GreedMinion::StrongSoul => vec![
                GreedEffect::SpawnMonster {
                    creature_key: POWERFUL_SOUL,
                    position: minion.spawn_position(),
                    forced: false,
                },
                GreedEffect::RemoveMonster { instance },
            ],
            GreedMinion::PowerfulSoul => {
                next.schedule_greed_spawn(GreedMinion::WeakSoul, now_ms);
                vec![
                    GreedEffect::RemoveMonster { instance },
                    GreedEffect::BossBuff {
                        reflect_percent_per_element: REFLECT_PERCENT_PER_ELEMENT,
                        defense: FACTS.buff_defense,
                        max_health: FACTS.buff_health,
                        health: FACTS.buff_health,
                    },
                ]
            }
            GreedMinion::Soulsnatcher => {
                let mut effects = Vec::with_capacity(zone_players.len() + 1);
                for &actor in zone_players {
                    let amount = draw();
                    if !(SOULSNATCHER_DAMAGE_MIN..=SOULSNATCHER_DAMAGE_MAX).contains(&amount) {
                        return Err(GreedRefusal::InvalidDamageDraw);
                    }
                    effects.push(GreedEffect::PlayerHealthLoss { actor, amount });
                }
                next.schedule_greed_spawn(GreedMinion::Soulsnatcher, now_ms);
                effects.push(GreedEffect::RemoveMonster { instance });
                effects
            }
            GreedMinion::Greedbeast => vec![],
        };
        *self = next;
        Ok(effects)
    }

    pub fn minion_died(&mut self, _instance: u64, minion: GreedMinion, now_ms: u64) {
        if minion == GreedMinion::Greedbeast {
            self.greedbeast_kills += 1;
        }
        self.schedule_greed_spawn(minion, now_ms);
    }

    pub fn sphere_think(
        &mut self,
        instance: u64,
        interval_ms: u64,
        position: RoomPosition,
        west_tile_has_boss: bool,
    ) -> Vec<GreedEffect> {
        let state = &mut self.sphere_clock;
        if state.1 {
            return vec![];
        }
        state.0 += interval_ms;
        if state.0 < SPHERE_STEP_MS {
            return vec![];
        }
        if west_tile_has_boss {
            state.1 = true;
            return vec![GreedEffect::BossHealFull];
        }
        state.0 = 0;
        vec![GreedEffect::SphereMove {
            instance,
            position: RoomPosition {
                x: position.x - 1,
                ..position
            },
        }]
    }

    pub fn sphere_died(&mut self, _instance: u64) {
        self.sphere_kills += 1;
    }

    /// A real successful Soul Sphere spawn resets this type's shared closure
    /// and replaces only the boss callback's latest createdSphere reference.
    pub fn sphere_spawned(&mut self, instance: u64) {
        self.sphere_clock = (0, false);
        self.latest_sphere = Some(instance);
        self.sphere_present = true;
    }

    /// Crystal goshnars_greed.lua:165 gates timeout on successful creation.
    /// Immunity itself survives a failed createMonster attempt.
    pub fn sphere_spawn_failed(&mut self) {
        self.sphere_present = false;
        self.latest_sphere = None;
    }

    pub fn boss_think(&mut self, interval_ms: u64) -> Vec<GreedEffect> {
        let mut effects = Vec::new();
        if self.sphere_kills >= 1 {
            self.sphere_kills = 0;
            effects.extend(self.release_boss());
        }
        if self.greedbeast_kills >= GREEDBEAST_KILLS_FOR_SPHERE {
            self.greedbeast_kills = 0;
            // Lua creates a new sphere without resetting immuneTimeCount.
            // Only release_boss ends the existing type-shared immunity cycle.
            self.immune_cycle.get_or_insert(0);
            effects.extend([
                GreedEffect::BossImmune { immune: true },
                GreedEffect::BossTeleport {
                    position: BOSS_SPHERE_SPOT,
                },
                GreedEffect::BossSpeed { speed: 0 },
                GreedEffect::SpawnMonster {
                    creature_key: SOUL_SPHERE,
                    position: SPHERE_SPAWN,
                    forced: true,
                },
                GreedEffect::FinishBossThink { interval_ms },
            ]);
            return effects;
        }
        effects.extend(self.finish_boss_think(interval_ms));
        effects
    }

    /// Source tests createdSoulSphere only after createMonster actually returned.
    pub fn finish_boss_think(&mut self, interval_ms: u64) -> Vec<GreedEffect> {
        let mut effects = Vec::new();
        if let Some(elapsed) = self.immune_cycle {
            let elapsed = elapsed + interval_ms;
            self.immune_cycle = Some(elapsed);
            if self.sphere_present && elapsed >= IMMUNE_RELEASE_MS {
                effects.extend(self.release_boss());
            }
        }
        effects
    }

    /// Earliest actual scheduled warning or spawn; no synthetic polling deadline.
    pub fn next_due_ms(&self) -> Option<u64> {
        self.scheduled.iter().map(|(due, _)| *due).min()
    }

    /// Removes one actual addEvent callback by original deadline/insertion order.
    /// The consumer retains this DATA before awaiting any current physical read.
    pub fn take_next_due_through(&mut self, through_ms: u64) -> Option<(u64, GreedEffect)> {
        let (index, &(due, _)) = self
            .scheduled
            .iter()
            .enumerate()
            .min_by_key(|(_, (due, _))| *due)?;
        (due <= through_ms).then(|| self.scheduled.remove(index))
    }

    /// Releases due greed-spawn effects in due-time and insertion order.
    pub fn advance(&mut self, now_ms: u64) -> Vec<GreedEffect> {
        self.scheduled.sort_by_key(|(due_ms, _)| *due_ms);
        let ready = self
            .scheduled
            .partition_point(|(due_ms, _)| *due_ms <= now_ms);
        self.scheduled
            .drain(..ready)
            .map(|(_, effect)| effect)
            .collect()
    }

    /// A new fight drops every callback the previous fight still had queued.
    fn begin_fight(&mut self) {
        self.scheduled.clear();
    }

    fn schedule_greed_spawn(&mut self, minion: GreedMinion, now_ms: u64) {
        let position = minion.spawn_position();
        for delay in DATA.teleport_delays_ms {
            self.scheduled
                .push((now_ms + delay, GreedEffect::TeleportMagic { position }));
        }
        self.scheduled.push((
            now_ms + FACTS.spawn_ms,
            GreedEffect::SpawnMonster {
                creature_key: minion.creature_key(),
                position,
                forced: false,
            },
        ));
    }

    fn release_boss(&mut self) -> Vec<GreedEffect> {
        let mut effects = Vec::with_capacity(4);
        if self.sphere_present {
            effects.push(GreedEffect::RemoveSoulSphere {
                instance: self.latest_sphere.take(),
            });
        }
        effects.extend([
            GreedEffect::BossImmune { immune: false },
            GreedEffect::BossTeleport {
                position: BOSS_HOME,
            },
            GreedEffect::BossSpeed { speed: BOSS_SPEED },
        ]);
        self.sphere_present = false;
        self.immune_cycle = None;
        effects
    }
}

#[cfg(test)]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    #[serde(rename = "source")]
    _source: String,
    opening: [GreedMinion; 3],
    offsets: [(i32, i32); 12],
    teleport_delays_ms: [u64; 3],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/soul-war-greed/spawns.json"
    ))
    .expect("invalid embedded spawns")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.opening.len(), 3);
    assert!(DATA.teleport_delays_ms.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(
        DATA.offsets
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        12
    );
    assert!(
        DATA.opening
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.opening[..i].iter().any(|other| other == row))
    );
}

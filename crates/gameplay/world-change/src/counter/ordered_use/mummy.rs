//! Crystal 201189f8 startup/tables/item.lua and horestis_jars.lua. The owner
//! retained only the immediate Horestis spawn and the two executable wall timers.
type Key = &'static str;
crate::content_constants! {
    "../../../../../../content/encounters/world-changes/mummy-mechanics.json",
    key: Key,
    jar: u16,
    broken: u16,
    wall: u16,
    barrier: u16,
    wall_ms: u64,
    barrier_ms: u64,
    boss: Key,
    guard: Key,
    steps: u8,
    chance_denominator: u64,
    failed_cooldown_ms: u64,
    guard_count: u8,
    entry_credits: u8,
    failed: Key,
    cooldown: Key,
    opened: Key,
    explosion: u16,
    death: u16,
    slumbering: Key,
    desecrated: Key,
}

use std::sync::OnceLock;

use serde::Deserialize;

use super::{Death, Rules, State};

pub const EXPLOSION: u16 = FACTS.explosion;
pub const DEATH: u16 = FACTS.death;
pub const FAILED: &str = FACTS.failed;
pub const COOLDOWN: &str = FACTS.cooldown;
pub const OPENED: &str = FACTS.opened;
pub const KEY: &str = FACTS.key;
pub const JAR: u16 = FACTS.jar;
pub const BROKEN: u16 = FACTS.broken;
pub const WALL: u16 = FACTS.wall;
pub const BARRIER: u16 = FACTS.barrier;
pub const WALL_MS: u64 = FACTS.wall_ms;
pub const BARRIER_MS: u64 = FACTS.barrier_ms;
pub const BOSS: &str = FACTS.boss;
pub const GUARD: &str = FACTS.guard;
pub const ENTRY_CREDITS: u8 = FACTS.entry_credits;
pub const RULES: Rules = Rules {
    steps: FACTS.steps,
    chance_denominator: FACTS.chance_denominator,
    failed_cooldown_ms: FACTS.failed_cooldown_ms,
    final_step_guaranteed: false,
    guard_count: FACTS.guard_count,
};

pub type Cell = (i32, i32, i16);

#[derive(Clone, Copy, Deserialize)]
pub struct Placement {
    pub position: [u16; 3],
    pub ordinal: u8,
}

fn spawn_cell([x, y, z]: [u16; 3]) -> Cell {
    (
        i32::from(x),
        i32::from(y),
        i16::try_from(z).unwrap_or(i16::MAX),
    )
}

impl Placement {
    pub fn cell(self) -> Cell {
        let (x, y, z) = spawn_cell(self.position);
        (x, y, -z)
    }
}

#[derive(Deserialize)]
pub struct Bindings {
    pub premium: bool,
    pub keyword: String,
    pub guides: Vec<String>,
    pub undead: Vec<String>,
    pub reward: String,
    pub reward_homes: Vec<Cell>,
    pub entrances: [Entrance; 2],
    pub jars: [Placement; RULES.steps as usize],
    pub walls: [Placement; 4],
    boss: [u16; 3],
    guards: [[u16; 3]; RULES.guard_count as usize],
}

pub fn bindings() -> Option<&'static Bindings> {
    static BINDINGS: OnceLock<Option<Bindings>> = OnceLock::new();
    BINDINGS
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/encounters/world-changes/mummys-curse.json"
            ))
            .ok()
        })
        .as_ref()
}

impl Bindings {
    pub fn homes(&self) -> impl Iterator<Item = (Cell, &'static str)> + '_ {
        std::iter::once((spawn_cell(self.boss), BOSS))
            .chain(self.guards.iter().map(|&at| (spawn_cell(at), GUARD)))
    }

    pub fn death(&self, at: Cell, creature: &str) -> Option<Death> {
        if spawn_cell(self.boss) == at && creature == BOSS {
            return Some(Death::Boss);
        }
        if creature != GUARD {
            return None;
        }
        self.guards
            .iter()
            .position(|&home| spawn_cell(home) == at)
            .and_then(|slot| u8::try_from(slot).ok())
            .map(Death::Guard)
    }
}

pub fn active_spawn(state: State, death: Death) -> bool {
    match death {
        Death::Boss => state.opened_ms.is_some() && !state.boss_defeated,
        Death::Guard(slot) => {
            state.boss_defeated
                && slot < RULES.guard_count
                && state.defeated_guards & (1 << slot) == 0
        }
    }
}

/// (1603 wall, 3514 barrier). Keep the retained closed wall at baseline.
pub fn walls(state: State, now: u64) -> (bool, bool) {
    state.opened_ms.map_or((true, false), |opened| {
        let elapsed = now.saturating_sub(opened);
        (elapsed >= WALL_MS, elapsed >= BARRIER_MS)
    })
}

// Crystal 201189f8 world.otbm, signed bundle floors.
#[derive(Clone, Copy, Deserialize)]
pub struct Entrance {
    pub from: (u16, u16, i8),
    pub to: (u16, u16, i8),
    pub appearance: u16,
    pub ordinal: u8,
}

pub fn entry_route(at: (u16, u16, i8)) -> Option<&'static Entrance> {
    bindings()?.entrances.iter().find(|route| route.from == at)
}

pub fn guide_reply(state: State) -> &'static str {
    if state.boss_defeated {
        FACTS.desecrated
    } else if state.opened_ms.is_some() {
        OPENED
    } else {
        FACTS.slumbering
    }
}

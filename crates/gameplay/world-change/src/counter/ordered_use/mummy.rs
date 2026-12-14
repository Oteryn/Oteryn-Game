//! Crystal 201189f8 startup/tables/item.lua and horestis_jars.lua. The owner
//! retained only the immediate Horestis spawn and the two executable wall timers.
use std::sync::OnceLock;

use serde::Deserialize;

use super::{Death, Rules, State};

pub const KEY: &str = "the_mummy_s_curse";
pub const JAR: u16 = 12511;
pub const BROKEN: u16 = 12506;
pub const WALL: u16 = 1603;
pub const BARRIER: u16 = 3514;
pub const WALL_MS: u64 = 277_000;
pub const BARRIER_MS: u64 = 1_200_000;
pub const BOSS: &str = "oteryn:creature.horestis";
pub const GUARD: &str = "oteryn:creature.honour_guard";
pub const RULES: Rules = Rules {
    steps: 5,
    chance_denominator: 10,
    failed_cooldown_ms: 1_800_000,
    final_step_guaranteed: true,
    guard_count: 4,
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

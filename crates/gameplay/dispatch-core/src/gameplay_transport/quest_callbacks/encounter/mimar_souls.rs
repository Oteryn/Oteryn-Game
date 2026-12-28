//! Mimar's arena routes unchallenged souls to the boss and challenged souls to the tank.

use super::*;
use crate::content::CollisionClass;
use crate::content::LogicalCell;
use crate::content::NativeEntryMovementCells;
use crate::map::floor::CellBlocker;
use oteryn_gameplay_quests::quest::make_believe::MOONSILVER_CUSTODIAN;

fn tank() -> MovementLocalPosition {
    let (x, y, floor) = SOUL_PATH.tank;
    MovementLocalPosition { x, y, floor }
}
fn release_cells() -> [MovementLocalPosition; 2] {
    SOUL_PATH
        .release
        .map(|(x, y, floor)| MovementLocalPosition { x, y, floor })
}

pub struct Roster {
    souls: [ExactActorRef; 2],
    next: u64,
    released: Option<usize>,
}

impl Roster {
    pub fn new(souls: [ExactActorRef; 2], now: u64) -> Self {
        Self {
            souls,
            next: now.saturating_add(SOUL_PATH.soul_step_us),
            released: None,
        }
    }

    pub(super) fn next_due(&self) -> u64 {
        self.next
    }

    pub(super) fn open_custodian_gate(&mut self) {
        self.released.get_or_insert(0);
    }

    pub fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        boss: ExactActorRef,
        creatures: &mut Vec<ExactActorRef>,
        cells: &NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        if self.next > now {
            return;
        }
        self.next = now.saturating_add(SOUL_PATH.soul_step_us);
        if !runtime.contains_live_creature(boss) {
            return;
        }
        let Ok(boss_position) = runtime.read_actor_position(boss) else {
            return;
        };
        for soul in self.souls {
            if !runtime.contains_live_creature(soul) {
                continue;
            }
            let Ok(before) = runtime.read_actor_position(soul) else {
                continue;
            };
            let at = before.position();
            let challenged = runtime
                .creature_combat_facts(soul, now / 1000)
                .ok()
                .and_then(|facts| facts.monster_ai?.challenged_to)
                .and_then(|(actor, _)| runtime.read_actor_position(actor).ok())
                .is_some_and(|target| target.position().floor == tank().floor);
            if challenged {
                if distance(at, tank()) <= 1 && runtime.remove_encounter_actor(soul).is_ok() {
                    emit(map, at);
                }
            } else if distance(at, boss_position.position()) <= 1 {
                if runtime.absorb_mimar_soul(boss, soul).is_ok() {
                    emit(map, at);
                }
            } else if let Some(step) = toward(at, boss_position.position(), runtime, cells, map) {
                let _ = runtime
                    .borrow_movement_position()
                    .commit_creature_relocation(soul, before, step);
            }
        }
        if let Some(released) = self.released.as_mut()
            && let Some(&at) = release_cells().get(*released)
            && arena_cell_free(at, runtime, cells, map)
            && let Ok(policy) = runtime.companion_policy(MOONSILVER_CUSTODIAN)
            && let Ok(actor) =
                runtime.admit_encounter_actor(MOONSILVER_CUSTODIAN, policy.maximum_health, at)
        {
            if runtime
                .install_creature_policy(actor, MOONSILVER_CUSTODIAN)
                .is_ok()
            {
                creatures.push(actor);
                *released += 1;
                emit(map, at);
            } else {
                let _ = runtime.remove_encounter_actor(actor);
            }
        }
    }
}

fn distance(from: MovementLocalPosition, to: MovementLocalPosition) -> u32 {
    if from.floor == to.floor {
        from.x.abs_diff(to.x).max(from.y.abs_diff(to.y))
    } else {
        u32::MAX
    }
}

pub(super) fn arena_cell_free(
    at: MovementLocalPosition,
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    map: &BundleMap,
) -> bool {
    let cell = LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    };
    matches!(
        cells.index().lookup(cells.scope(), cell),
        Ok(CollisionClass::Walkable)
    ) && !CellBlocker::blocks(&map.facts, cell)
        && runtime.native_summon_cell_free(at)
}

fn toward(
    from: MovementLocalPosition,
    goal: MovementLocalPosition,
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    map: &BundleMap,
) -> Option<MovementLocalPosition> {
    let steps = [(0, -1), (-1, 0), (1, 0), (0, 1)];
    let cost =
        |at: MovementLocalPosition| at.x.abs_diff(goal.x).saturating_add(at.y.abs_diff(goal.y));
    steps
        .into_iter()
        .map(|(dx, dy)| MovementLocalPosition {
            x: from.x + dx,
            y: from.y + dy,
            ..from
        })
        .filter(|&at| cost(at) < cost(from) && arena_cell_free(at, runtime, cells, map))
        .min_by_key(|&at| cost(at))
}

fn emit(map: &BundleMap, at: MovementLocalPosition) {
    if let Some(at) = native(at) {
        map.facts.emit_movement_effect(at, SOUL_PATH.effect);
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SoulPath {
    soul_step_us: u64,
    tank: (i32, i32, i16),
    release: [(i32, i32, i16); 2],
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SOUL_PATH: std::sync::LazyLock<SoulPath> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/mimar-souls.json"
    ))
    .expect("invalid mimar-souls content")
});

#[test]
fn loads_soul_path() {
    assert!(SOUL_PATH.release[0] != SOUL_PATH.release[1]);
}

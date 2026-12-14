//! The two Timira water rooms sustain their own native naga rosters.
use super::*;
use crate::content::NativeEntryMovementCells;

const WAVE_INTERVAL_US: u64 = 1_000_000;
const ROGUE: &str = "oteryn:creature.rogue_naga";
const CORRUPT: &str = "oteryn:creature.corrupt_naga";
const PER_SPECIES: usize = 3;
const WATER_ROOM: &str = "oteryn:quest-callback/authored-within-the-tides/timira-lever";
const CORRUPTION_ROOM: &str =
    "oteryn:quest-callback/authored-within-the-tides/timira-corruption-room";

pub(super) struct Wave {
    next_due: u64,
}

impl Wave {
    pub(super) fn for_callback(key: &str, now: u64) -> Option<Self> {
        matches!(key, WATER_ROOM | CORRUPTION_ROOM).then_some(Self {
            next_due: now.saturating_add(WAVE_INTERVAL_US),
        })
    }

    pub(super) fn next_due(&self) -> u64 {
        self.next_due
    }

    pub(super) fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &world_callbacks::Encounter,
        creatures: &mut Vec<ExactActorRef>,
        cells: &NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        if self.next_due > now {
            return;
        }
        // Crystal actions_boss_timira_fight.lua:248–262 adds at most one of
        // each missing species per one-second tick, in the current room.
        self.next_due = now.saturating_add(WAVE_INTERVAL_US);
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        for (species, seed) in [
            (ROGUE, *b"TimiraRogueNagas"),
            (CORRUPT, *b"TimiraCorrupts!!"),
        ] {
            if creatures
                .iter()
                .filter(|actor| runtime.matches_live_creature_identity(**actor, species.as_bytes()))
                .count()
                >= PER_SPECIES
            {
                continue;
            }
            let Ok(policy) = runtime.companion_policy(species) else {
                continue;
            };
            let Some(at) = spawn_cell(runtime, room, cells, map, now, seed) else {
                continue;
            };
            if let Ok(actors) =
                runtime.commit_quest_creature_spawn(&[(species, policy.maximum_health, at)])
            {
                creatures.extend(actors);
            }
        }
    }
}

fn spawn_cell(
    runtime: &ChannelRuntimeV1,
    room: &world_callbacks::Encounter,
    cells: &NativeEntryMovementCells,
    map: &BundleMap,
    now: u64,
    seed: [u8; 16],
) -> Option<MovementLocalPosition> {
    let low = local(room.room_min);
    let high = local(room.room_max);
    let width = u64::try_from(high.x - low.x + 1).ok()?;
    let height = u64::try_from(high.y - low.y + 1).ok()?;
    let count = width.checked_mul(height)?;
    let frame = runtime.content_pin().server_artifact_digest();
    let draw = oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
        frame[..16].try_into().ok()?,
        now,
        seed,
        0,
        count,
    )?;
    (0..count).find_map(|offset| {
        let point = (draw + offset) % count;
        let at = MovementLocalPosition {
            x: low.x + i32::try_from(point % width).ok()?,
            y: low.y + i32::try_from(point / width).ok()?,
            floor: low.floor,
        };
        let cell = LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        };
        (cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
            && runtime.native_summon_cell_free(at)
            && native(at).is_some_and(|tile| {
                !map.facts
                    .quest_callback_blocked(map.overlay.base(), tile, false)
            }))
        .then_some(at)
    })
}

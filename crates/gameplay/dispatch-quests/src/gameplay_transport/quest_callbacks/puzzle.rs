//! Admits, publishes and retires the shared puzzle effects of a callback.

use super::script_actors::move_creature;
use super::scripts::creatures_inside;
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::map::boot::BundleMap;
use crate::map::facts::{TimedSwapOwner, TimedSwapTile};
use crate::map::floor::CellBlocker;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, native, tile};
use oteryn_gameplay_quests::quest::quest_scripts::Area;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, EjectPlayers, Position};

/// Decided before the durable write, so a refused swap spends nothing.
pub fn swap_refused(map: &BundleMap, callback: &Callback) -> bool {
    callback.effects.timed_swap.as_ref().is_some_and(|swap| {
        swap.tiles.iter().any(|replaced| {
            let at = tile(replaced.position);
            map.overlay.base().tile(at.x, at.y, at.floor).is_none()
                || map.facts.house_tile(at)
                || replaced
                    .items
                    .iter()
                    .any(|item| map.facts.movement_item_facts(*item).is_none())
        }) || map.facts.timed_swap_refused(
            &swap.swap,
            callback.effects.timed_swap_close.as_deref(),
            swap.tiles.iter().map(|replaced| tile(replaced.position)),
            swap.refuse_while_open,
        )
    })
}

/// Closes, opens and ejects for one committed callback. Returns whether a new
/// deadline needs the owner's wake.
pub fn publish(
    map: &BundleMap,
    runtime: &mut ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    owner: TimedSwapOwner,
    callback: &Callback,
    now_us: u64,
) -> bool {
    if let Some(name) = &callback.effects.timed_swap_close {
        map.facts.close_timed_swap(name);
    }
    let mut wake = false;
    if let Some(swap) = &callback.effects.timed_swap
        && let Some(due) = now_us.checked_add(u64::from(swap.duration_ms) * 1_000)
    {
        let tiles = swap
            .tiles
            .iter()
            .map(|replaced| TimedSwapTile {
                position: tile(replaced.position),
                items: &replaced.items,
                blocked: replaced.blocked,
            })
            .collect::<Vec<_>>();
        wake = map
            .facts
            .open_timed_swap(map.overlay.base(), &swap.swap, owner, due, &tiles);
        if !wake {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=timed_swap_refused swap={}",
                swap.swap
            ));
        }
    }
    if let Some(eject) = &callback.effects.eject_players {
        eject_players(map, runtime, cells, eject);
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let walkable = |at: MovementLocalPosition| {
            let cell = LogicalCell {
                x: at.x,
                y: at.y,
                z: at.floor.into(),
            };
            cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
                && !doors.blocks(cell)
        };
        eject_creatures(runtime, eject, now_us, walkable);
    }
    wake
}

/// Monsters that may not stay either. One without a free tile stays, like a player.
pub fn eject_creatures(
    runtime: &mut ChannelRuntimeV1,
    eject: &EjectPlayers,
    now_us: u64,
    walkable: impl Fn(MovementLocalPosition) -> bool,
) {
    if !eject.creatures {
        return;
    }
    let area = Area {
        from: eject.minimum,
        to: eject.maximum,
    };
    let landing = local(eject.destination);
    let around = [
        (0, 0),
        (1, 0),
        (0, 1),
        (0, -1),
        (-1, 0),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    for (actor, _, _) in creatures_inside(runtime, &[], &area) {
        let free = around.into_iter().find_map(|(dx, dy)| {
            let at = MovementLocalPosition {
                x: landing.x + dx,
                y: landing.y + dy,
                ..landing
            };
            let to = native(at).map(|to| Position {
                x: to.x,
                y: to.y,
                floor: to.floor,
            })?;
            (!eject.contains(to) && walkable(at) && runtime.native_summon_cell_free(at))
                .then_some(to)
        });
        let Some(to) = free else { continue };
        if let Err(error) = move_creature(runtime, actor, to, None, now_us) {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=quest_creature_ejection_refused reason={error:?}"
            ));
        }
    }
}

/// Each player moves on their own proof; one who cannot be moved stays.
pub fn eject_players(
    map: &BundleMap,
    runtime: &mut ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    eject: &EjectPlayers,
) {
    let Ok(census) = runtime.positioned_melee_census() else {
        return;
    };
    let closed = crate::map::floor::BundleDoors(&map.facts);
    for (actor, expected, session) in census {
        let Some(session) = session else {
            continue;
        };
        if !native(expected.position()).is_some_and(|at| {
            eject.contains(Position {
                x: at.x,
                y: at.y,
                floor: at.floor,
            })
        }) {
            continue;
        }
        let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
            runtime,
            cells,
            actor,
            session,
            expected,
            local(eject.destination),
            &closed,
        ) else {
            continue;
        };
        let _ = runtime.commit_quest_relocation(vec![proof], || true);
    }
}

/// A swap ends when the player who opened it dies or leaves.
pub fn close_orphaned(map: &BundleMap, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) {
    map.facts.close_orphaned_timed_swaps(|(actor, session)| {
        !states.is_dead(actor) && runtime.bound_attacker_lease(actor, session).is_ok()
    });
}

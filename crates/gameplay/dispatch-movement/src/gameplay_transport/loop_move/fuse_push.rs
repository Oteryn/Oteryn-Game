//! Pushing an item that a quest lever put down, such as a barrel of the Dangerous Depths.
//! It has no owner and no durable row, so only the Channel map changes.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::durability::spell_owner_commit::SpellLanePermit;

/// Crystal 201189f8 item.hpp:331 and game.cpp:2054: an item that nobody can pick up goes two
/// tiles at most.
const THROW_RANGE: u32 = 2;

fn in_throw_range(actor: (i32, i32, i16), to: (i32, i32, i16)) -> bool {
    actor.2 == to.2
        && actor.0.abs_diff(to.0) <= THROW_RANGE
        && actor.1.abs_diff(to.1) <= THROW_RANGE
}

fn free_cell(admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>, to: TilePos) -> bool {
    let cells = &admission.movement_cells;
    cells.index().lookup(
        cells.scope(),
        LogicalCell {
            x: i32::from(to.x),
            y: i32::from(to.y),
            z: -i32::from(to.floor),
        },
    ) == Ok(CollisionClass::Walkable)
}

pub(super) async fn push(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    permit: &SpellLanePermit,
    key: u64,
) -> LoopMoveResult {
    let refused = LoopMoveResult::Refused;
    let LoopTarget::Ground(to) = request.target else {
        return refused(LoopMoveRefusal::NotPickupable);
    };
    if request.count.is_some_and(|count| count != 1) || request.slot.is_some() {
        return refused(LoopMoveRefusal::NotSupported);
    }
    let (Some(map), Some(fence)) = (admission.host.bundle_map(), command.item_fence) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let (Ok(x), Ok(y), Ok(floor)) = (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    ) else {
        return refused(LoopMoveRefusal::Blocked);
    };
    let target = TilePos { x, y, floor };
    let index = {
        let runtime = admission.runtime.lock().await;
        pinned_index(&runtime, admission.active_generation)
    };
    let Some(index) = index else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Ok(scene) = loop_ground_in_lane(admission, permit, map.overlay.base(), index).await else {
        return LoopMoveResult::Busy;
    };
    let (mut runtime, states) = ground_teleport::move_guards(admission).await;
    let native = native_for_move(
        &runtime,
        admission.active_generation,
        states.is_dead(actor),
        states.has_pending_spell_commit(actor, command.game_session_id),
    );
    if !native.is_some_and(|native| {
        item_move_current(
            admission,
            &runtime,
            &states,
            actor,
            fence,
            native,
            admission
                .host
                .has_pending_quest_callback(command.game_session_id),
        )
    }) {
        return refused(LoopMoveRefusal::Rejected);
    }
    let Some(at) = super::super::bundle_map_position::bundle_map_position(
        &mut runtime,
        &admission.movement_cells,
        actor,
    )
    .map(|at| (at.at.x, at.at.y, at.at.floor)) else {
        return refused(LoopMoveRefusal::Stale);
    };
    let Some((from, _)) = map.facts.movement_item(key) else {
        return refused(LoopMoveRefusal::Stale);
    };
    let source = (i32::from(from.x), i32::from(from.y), i16::from(from.floor));
    if !in_reach(at, source) || !in_throw_range(at, (to.x, to.y, to.floor)) {
        return LoopMoveResult::TooFar;
    }
    if !free_cell(admission, target)
        || !corpse_throw_clear(&scene, map, source, to)
        || tile_is_full(scene.overlay(), &scene.facts(&map.facts), to)
        || !map.facts.move_movement_item(key, from, target)
    {
        return refused(LoopMoveRefusal::Blocked);
    }
    drop((runtime, states));
    admission
        .states
        .browse_fields
        .committed_move(request.item, Some(to));
    admission.states.loop_ground.invalidate();
    LoopMoveResult::Committed
}

#[cfg(test)]
mod tests {
    use super::in_throw_range;

    #[test]
    fn a_heavy_item_goes_two_tiles_on_one_floor() {
        let actor = (100, 100, -14);
        assert!(in_throw_range(actor, (102, 98, -14)));
        assert!(!in_throw_range(actor, (103, 100, -14)));
        assert!(!in_throw_range(actor, (100, 97, -14)));
        assert!(!in_throw_range(actor, (100, 100, -13)));
    }
}

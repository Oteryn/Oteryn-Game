use super::*;
use crate::content::bundle_spell_tiles::tile_pos;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::map::boot::BundleCollisionIndexExt;

pub(super) fn drop_position(
    base: &WorldBase,
    cells: &NativeEntryMovementCells,
    actor: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<WorldTilePosition, LoopMoveResult> {
    drop_cell(base, actor, to)?;
    Ok(landing(cells, to).unwrap_or(to))
}

pub(super) fn landing(
    cells: &NativeEntryMovementCells,
    to: WorldTilePosition,
) -> Option<WorldTilePosition> {
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return None;
    };
    let source = LogicalCell {
        x: to.x,
        y: to.y,
        z: -i32::from(to.floor),
    };
    let target = crate::map::floor::resolve_teleport_arrival(cells, source).ok()?;
    cells.index().lookup(cells.scope(), source).ok()?;
    let map = index.map();
    let at = tile_pos(target)?;
    // Ground custody stays with this bundle's item owner.
    if map.facts.house_id(tile_pos(source)?).is_some()
        || map.facts.house_id(at).is_some()
        || map.overlay.base().tile(at.x, at.y, at.floor).is_none()
    {
        return None;
    }
    Some(WorldTilePosition {
        x: target.x,
        y: target.y,
        floor: i16::from(at.floor),
    })
}

pub(super) async fn current(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    origin: (i32, i32, i16),
    route: (WorldTilePosition, WorldTilePosition),
) -> bool {
    let mut runtime = admission.runtime.lock().await;
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, fence.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && super::super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
            .is_some_and(|at| (at.at.x, at.at.y, at.at.floor) == origin)
        && landing(admission.movement_cells(), route.0) == Some(route.1)
}

#[cfg(test)]
#[test]
fn ground_teleport_drop_uses_landing_without_extending_reach() {
    use crate::map::boot::{
        boot,
        tests::{floor_items, floor_pins, teleport_bundle},
    };

    let (runtime, _, _) = super::super::actor_spell::tests::runtime_with_player(0xbd);
    let world = runtime.binding().world_id();
    let channel = runtime.binding().channel_id().expect("channel fixture");
    let room = crate::content::qualify_native_entry_room(world).expect("entry room");
    let (bytes, pins) = teleport_bundle();
    let map =
        boot(&bytes, &floor_pins(pins), world, channel, floor_items).expect("teleport bundle");
    let cells = map
        .movement_cells(room.movement_cells())
        .expect("bundle cells");
    let base = map.base();
    let at = |x| WorldTilePosition { x, y: 1, floor: -8 };

    assert_eq!(drop_position(base, &cells, (0, 0, -8), at(0)), Ok(at(5)));
    assert_eq!(
        drop_position(base, &cells, (0, 0, -8), at(3)),
        Err(LoopMoveResult::TooFar)
    );
    assert_eq!(drop_position(base, &cells, (3, 1, -8), at(3)), Ok(at(3)));
    assert_eq!(drop_position(base, &cells, (4, 1, -8), at(4)), Ok(at(4)));
}

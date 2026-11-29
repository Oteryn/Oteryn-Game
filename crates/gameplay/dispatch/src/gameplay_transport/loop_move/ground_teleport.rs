use super::*;
use crate::content::bundle_spell_tiles::tile_pos;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::durability::item_loop_move::LoopMoveReceipt;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::map::boot::BundleCollisionIndexExt;

const MAX_TELEPORT_HOPS: usize = 16;

pub(super) fn drop_position(
    base: &WorldBase,
    cells: &NativeEntryMovementCells,
    actor: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Option<Vec<WorldTilePosition>>, LoopMoveResult> {
    drop_cell(base, actor, to)?;
    route(cells, to)
}

pub(super) fn route(
    cells: &NativeEntryMovementCells,
    entry: WorldTilePosition,
) -> Result<Option<Vec<WorldTilePosition>>, LoopMoveResult> {
    let mut hops = Vec::new();
    let mut from = entry;
    loop {
        let Some(to) = landing(cells, from)? else {
            return Ok((!hops.is_empty()).then_some(hops));
        };
        if hops.len() == MAX_TELEPORT_HOPS || to == entry || hops.contains(&to) {
            // A cycle or a route that exceeds the hop budget leaves the drop at the entry.
            // Some preserves teleport precedence over the entry's other consequences.
            return Ok(Some(Vec::new()));
        }
        hops.push(to);
        from = to;
    }
}

fn landing(
    cells: &NativeEntryMovementCells,
    to: WorldTilePosition,
) -> Result<Option<WorldTilePosition>, LoopMoveResult> {
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Ok(None);
    };
    let blocked = LoopMoveResult::Refused(LoopMoveRefusal::Blocked);
    let source = LogicalCell {
        x: to.x,
        y: to.y,
        z: -i32::from(to.floor),
    };
    let from = tile_pos(source).ok_or(blocked)?;
    let Some(destination) = crate::map::floor::current_teleport(cells, from) else {
        return Ok(None);
    };
    let target = if destination == from {
        source
    } else {
        crate::map::floor::resolve_teleport_arrival(cells, source).map_err(|_| blocked)?
    };
    cells
        .index()
        .lookup(cells.scope(), source)
        .map_err(|_| blocked)?;
    let map = index.map();
    let at = tile_pos(target).ok_or(blocked)?;
    // Ground custody stays with this bundle's item owner.
    if map.facts.house_id(from).is_some()
        || map.facts.house_id(at).is_some()
        || map.overlay.base().tile(at.x, at.y, at.floor).is_none()
    {
        return Err(blocked);
    }
    Ok(Some(WorldTilePosition {
        x: target.x,
        y: target.y,
        floor: i16::from(at.floor),
    }))
}

pub(super) async fn current(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    origin: (i32, i32, i16),
    entry: WorldTilePosition,
    hops: &[WorldTilePosition],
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
        && route(admission.movement_cells(), entry)
            .is_ok_and(|route| route.as_deref() == Some(hops))
}

#[allow(
    clippy::too_many_arguments,
    reason = "forward the fenced move and qualified hops"
)]
pub(super) async fn commit(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &SpellLanePermit,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    weights: &impl ItemLoopContent,
    request: LoopMoveRequest,
    slot: Option<u32>,
    hops: &[WorldTilePosition],
) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, crate::durability::DurabilityError> {
    let hops: Vec<_> = hops
        .iter()
        .map(|at| ground_cell(at.x, at.y, at.floor))
        .collect();
    admission
        .root
        .commit_item_loop_teleport(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            weights,
            request,
            slot,
            &hops,
        )
        .await
}

#[cfg(test)]
#[test]
fn ground_teleport_drop_uses_landing_without_extending_reach() -> Result<(), String> {
    use crate::map::boot::{
        boot,
        tests::{floor_items, floor_pins, teleport_bundle},
    };

    let (runtime, _, _) = super::super::actor_spell::tests::runtime_with_player(0xbd);
    let world = runtime.binding().world_id();
    let channel = runtime.binding().channel_id().ok_or("channel fixture")?;
    let room =
        crate::content::qualify_native_entry_room(world).map_err(|error| format!("{error:?}"))?;
    let (bytes, pins) = teleport_bundle();
    let map = boot(&bytes, &floor_pins(pins), world, channel, floor_items)
        .map_err(|error| format!("{error:?}"))?;
    let cells = map
        .movement_cells(room.movement_cells())
        .map_err(|error| format!("{error:?}"))?;
    let base = map.base();
    let at = |x| WorldTilePosition { x, y: 1, floor: -8 };

    assert_eq!(
        drop_position(base, &cells, (0, 0, -8), at(0)),
        Ok(Some(vec![at(5)]))
    );
    assert_eq!(
        drop_position(base, &cells, (0, 0, -8), at(3)),
        Err(LoopMoveResult::TooFar)
    );
    assert_eq!(drop_position(base, &cells, (5, 1, -8), at(5)), Ok(None));
    for x in [3, 4] {
        assert_eq!(
            drop_position(base, &cells, (x, 1, -8), at(x)),
            Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked)),
        );
    }
    Ok(())
}

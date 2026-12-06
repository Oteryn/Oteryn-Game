use super::*;
use crate::content::bundle_spell_tiles::tile_pos;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::durability::item_loop_move::{GroundMoveCommitCheck, LoopMoveReceipt};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::map::boot::BundleCollisionIndexExt;
use std::sync::atomic::{AtomicBool, Ordering};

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
    let mut visited = std::collections::HashSet::from([(entry.x, entry.y, entry.floor)]);
    let mut from = entry;
    loop {
        let Some(to) = landing(cells, from)? else {
            return Ok((!hops.is_empty()).then_some(hops));
        };
        if !visited.insert((to.x, to.y, to.floor)) {
            // A cycle leaves the drop at the entry.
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

pub(super) async fn move_guards<'a>(
    admission: &'a ComposedFreshAdmission<'_, '_, '_>,
) -> (
    tokio::sync::MutexGuard<'a, crate::foundation::ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, super::super::actor_spell::ChannelSpellStates>,
) {
    loop {
        let runtime = admission.runtime.lock().await;
        if let Ok(states) = admission.states.spell_states.try_lock() {
            return (runtime, states);
        }
        drop(runtime);
        drop(admission.states.spell_states.lock().await);
    }
}

pub(super) struct GroundDropProof<'a> {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub origin: (i32, i32, i16),
    pub entry: WorldTilePosition,
    pub hops: Option<&'a [WorldTilePosition]>,
    pub script: Option<SourceItemOrigin>,
    pub control_lost: Option<&'a AtomicBool>,
    pub corpse_source: Option<((i32, i32, i16), &'a LoopGroundOverlay)>,
    pub bundle: [u8; 32],
    pub frame: [u8; 32],
}

impl GroundDropProof<'_> {
    pub(super) fn current<'a>(
        &'a self,
        admission: &'a ComposedFreshAdmission<'_, '_, '_>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let session = self.fence.game_session_id;
            #[cfg(test)]
            if matches!(self.script, Some(SourceItemOrigin::Door { .. }))
                && let Ok(barrier) = DOOR_RELOCATION_PROOF.try_with(std::sync::Arc::clone)
            {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let (mut runtime, states) = move_guards(admission).await;
            let control = runtime.player_control_facts(self.actor, session);
            if control
                .as_ref()
                .is_ok_and(|facts| facts.control_loss.is_some())
                && let Some(lost) = self.control_lost
            {
                lost.store(true, Ordering::Relaxed);
            }
            if runtime.owner_fence().is_err()
                || runtime.binding().runtime_scope() != self.fence.runtime_scope
                || runtime.binding().scope_generation() != self.fence.scope_ownership_generation
                || runtime.content_pin().frame_binding_digest() != self.frame
                || runtime.house_actor_state(self.actor, session).is_ok()
                || !control.is_ok_and(|facts| facts.control_loss.is_none())
                || !states.spell_idle(&runtime, self.actor, session)
                || native_for_move(
                    &runtime,
                    admission.active_generation,
                    states.is_dead(self.actor),
                    false,
                )
                .is_none()
                // Door relocation belongs to the committed step, independent of the trade.
                || (!matches!(self.script, Some(SourceItemOrigin::Door { .. }))
                    && admission.states.player_trades.open(session))
            {
                return false;
            }
            let cells = admission.movement_cells();
            let Some(at) = super::super::bundle_map_position(&mut runtime, cells, self.actor)
            else {
                return false;
            };
            let base = at.map.overlay.base();
            if base.digest() != self.bundle || (at.at.x, at.at.y, at.at.floor) != self.origin {
                return false;
            }
            if let Some(script) = self.script {
                if script.drop_cell(base, self.entry).is_err() {
                    return false;
                }
                let actor_tile = tile_pos(LogicalCell {
                    x: at.at.x,
                    y: at.at.y,
                    z: -i32::from(at.at.floor),
                });
                let target_tile = tile_pos(LogicalCell {
                    x: self.entry.x,
                    y: self.entry.y,
                    z: -i32::from(self.entry.floor),
                });
                let (Some(actor_tile), Some(target_tile)) = (actor_tile, target_tile) else {
                    return false;
                };
                return match script {
                    SourceItemOrigin::Door {
                        tile,
                        key,
                        revision,
                    } => {
                        if at.map.facts.doors().revision(key) != revision
                            || super::super::map_door::doorway_occupied(
                                &runtime, self.actor, actor_tile, tile,
                            )
                        {
                            return false;
                        }
                        let east = super::super::paced_movement::door_east_enterable(
                            admission, &runtime, at.map, self.actor, actor_tile, tile,
                        );
                        if east {
                            tile.x
                                .checked_add(1)
                                .is_some_and(|x| target_tile == TilePos { x, ..tile })
                        } else {
                            tile.y
                                .checked_add(1)
                                .is_some_and(|y| target_tile == TilePos { y, ..tile })
                        }
                    }
                    SourceItemOrigin::Rope { tile, hole } => {
                        let facts = at.map.facts.pinned();
                        let map = super::super::world_map::MapViewSource {
                            overlay: &at.map.overlay,
                            facts: &facts,
                            content_generation: at.content_generation,
                            reset_epoch: admission.reset_epoch,
                        };
                        let target = LogicalCell {
                            x: self.entry.x,
                            y: self.entry.y,
                            z: -i32::from(self.entry.floor),
                        };
                        let now = admission.owner_now();
                        view::placement_of(hole).is_some_and(|(spot, _)| {
                            crate::map::overlay::pickup::within_reach(actor_tile, spot)
                                && super::super::item_craft::rope::is_hole(&map, hole)
                        }) && cells.index().lookup(cells.scope(), target)
                            == Ok(crate::content::CollisionClass::Walkable)
                            && !at.map.facts.doors().blocks(target_tile)
                            && at.map.facts.house_id(target_tile).is_none()
                            && !crate::map::floor::is_teleport(cells, target)
                            && runtime.scene_actor_census().is_ok_and(|actors| {
                                !actors.into_iter().any(|entry| {
                                    let pos = entry.position.position();
                                    let session = match entry.kind {
                                        oteryn_gameplay_entities::SceneActorKind::Player(
                                            session,
                                        ) => Some(session),
                                        _ => None,
                                    };
                                    pos.x == i32::from(tile.x)
                                        && pos.y == i32::from(tile.y)
                                        && pos.floor == -i16::from(tile.floor)
                                        && states.native_actor_invisible(
                                            &runtime,
                                            entry.actor,
                                            session,
                                            now,
                                        ) != Some(true)
                                })
                            })
                    }
                };
            }
            let route = if let Some((from, scene)) = self.corpse_source {
                if !corpse_throw_clear(scene, at.map, from, self.entry) {
                    return false;
                }
                source_drop_cell(base, self.origin, self.entry)
                    .and_then(|_| route(cells, self.entry))
            } else {
                drop_position(base, cells, self.origin, self.entry)
            };
            route.is_ok_and(|route| route.as_deref() == self.hops)
        })
    }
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
    current: &GroundMoveCommitCheck<'_>,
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
            current,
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

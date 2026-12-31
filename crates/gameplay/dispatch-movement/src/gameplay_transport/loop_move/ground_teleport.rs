use super::*;
use crate::content::bundle_spell_tiles::tile_pos;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::durability::item_loop_move::{GroundMoveCommitCheck, LoopMoveReceipt};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::map::boot::BundleCollisionIndexExt;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn drop_position(
    base: &WorldBase,
    cells: &NativeEntryMovementCells,
    actor: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Option<Vec<WorldTilePosition>>, LoopMoveResult> {
    drop_cell(base, actor, to)?;
    route(cells, to)
}

pub fn route(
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

pub async fn move_guards<'a>(
    admission: &'a MovementOwner<'_, '_, '_, '_, impl MovementHost>,
) -> (
    tokio::sync::MutexGuard<'a, crate::foundation::ChannelRuntimeV1>,
    tokio::sync::MutexGuard<
        'a,
        oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    >,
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

/// Where a dropped item comes from and the picture of the Ground its way is read from.
#[derive(Clone, Copy)]
pub struct DropSource<'a> {
    pub from: (i32, i32, i16),
    pub scene: &'a LoopGroundOverlay,
    /// A corpse that only lies on the floor has its own short throw.
    pub floor_only_corpse: bool,
}

pub struct GroundDropProof<'a> {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub origin: (i32, i32, i16),
    pub entry: WorldTilePosition,
    pub hops: Option<&'a [WorldTilePosition]>,
    pub script: Option<SourceItemOrigin>,
    pub control_lost: Option<&'a AtomicBool>,
    pub source: Option<DropSource<'a>>,
    pub bundle: [u8; 32],
    pub frame: [u8; 32],
}

impl GroundDropProof<'_> {
    pub fn current<'a>(
        &'a self,
        admission: &'a MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let session = self.fence.game_session_id;
            #[cfg(any(test, feature = "test-support"))]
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
            let cells = &admission.movement_cells;
            let Some(at) = super::super::bundle_map_position::bundle_map_position(
                &mut runtime,
                cells,
                self.actor,
            ) else {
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
                        super::super::paced_movement::special_movement::door::door_step_out_destination(
                            admission,
                            &runtime,
                            at.map,
                            self.actor,
                            tile,
                            |candidate| candidate == target_tile,
                        ) == Some(target_tile)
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
                        let now = admission.host.owner_now();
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
            let Some(source) = self.source else {
                return false;
            };
            let route = if source.floor_only_corpse {
                if !corpse_throw_clear(source.scene, at.map, source.from, self.entry) {
                    return false;
                }
                source_drop_cell(base, self.origin, self.entry)
                    .and_then(|_| route(cells, self.entry))
            } else {
                if !throw_clear(source.scene, at.map, source.from, self.entry) {
                    return false;
                }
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
pub async fn commit(
    admission: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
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
fn ground_teleport_drop_uses_landing_within_a_throw() -> Result<(), String> {
    use crate::map::boot::{
        boot,
        tests::{floor_items, floor_pins, teleport_bundle},
    };

    let (runtime, _, _) = oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player(0xbd);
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
    // Three tiles are within a throw: the teleport there refuses, not the distance.
    assert_eq!(
        drop_position(base, &cells, (0, 0, -8), at(3)),
        Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked))
    );
    assert_eq!(
        drop_position(base, &cells, (0, 0, -8), at(16)),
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

#[cfg(test)]
#[test]
fn a_thrown_item_is_stopped_by_a_wall_on_the_live_ground() -> Result<(), String> {
    use crate::map::boot::{
        boot,
        tests::{floor_bundle, floor_items, floor_pins},
    };

    let (runtime, _, _) = oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player(0xbd);
    let world = runtime.binding().world_id();
    let channel = runtime.binding().channel_id().ok_or("channel fixture")?;
    let scope = crate::foundation::RuntimeScopeRefV1::Channel {
        world_id: world,
        channel_id: channel,
    };
    let room =
        crate::content::qualify_native_entry_room(world).map_err(|error| format!("{error:?}"))?;
    let index = ItemDefinitionIndex::decode(
        br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i1950","definition-r1"]]}"#,
    )
    .map_err(|error| format!("{error:?}"))?;
    // (1, 0) lies between the two tiles; the floor above is closed there.
    let clear = |wall: bool, to: WorldTilePosition| -> Result<bool, String> {
        let (bytes, pins) = floor_bundle();
        let map = boot(&bytes, &floor_pins(pins), world, channel, |key| {
            let mut item = floor_items(key)?;
            item.blocks_projectile |= wall && key == "oteryn:item.tibia.i1950";
            Some(item)
        })
        .map_err(|error| format!("{error:?}"))?;
        let scene = LoopGroundOverlay::build_with_native(
            map.base().clone(),
            scope,
            &index,
            ([7; 32], [8; 32], 2),
            Vec::new(),
            None,
        );
        let cells = map
            .movement_cells(room.movement_cells())
            .map_err(|error| format!("{error:?}"))?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        Ok(throw_clear(&scene, index.map(), (0, 0, -8), to))
    };
    let at = |x| WorldTilePosition { x, y: 0, floor: -8 };
    assert!(clear(false, at(2))?);
    assert!(!clear(true, at(2))?);
    assert!(clear(true, at(1))?, "the wall's own tile is the target");
    assert!(!clear(false, at(9))?, "outside the view of the source");
    Ok(())
}

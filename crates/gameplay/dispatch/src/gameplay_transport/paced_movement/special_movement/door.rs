use super::*;
use crate::map::view::MapFacts as _;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static DIRECT_DOOR_GROUND_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The most doors one doorway tile carries in a pinned close.
const DOORWAY_DOORS: usize = 4;

/// M06-CLOSE: the doorway a committed movement departed, as it read at that commit: its
/// position and the revision of each door on it. A close, immediate or deferred, acts on
/// this identity only; a door toggled since keeps its later state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) struct DepartedDoorway {
    pub(in crate::gameplay_transport) origin: MovementLocalPosition,
    doors: [Option<(u64, u64)>; DOORWAY_DOORS],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum DoorClose {
    Busy(crate::gameplay_transport::HolderBusy),
    Done,
    Parked,
    RetrySql,
}

impl DepartedDoorway {
    pub(in crate::gameplay_transport) fn has_door(&self) -> bool {
        self.doors.iter().any(Option::is_some)
    }

    fn revision(&self, key: u64) -> Option<u64> {
        self.doors
            .iter()
            .flatten()
            .find(|(door, _)| *door == key)
            .map(|(_, revision)| *revision)
    }
}

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Pins the doorway at `origin` at the movement's commit. A tile with more doors than a
    /// pin holds pins none of them, so its close declines instead of guessing.
    pub(in crate::gameplay_transport) fn departed_doorway(
        &self,
        origin: MovementLocalPosition,
    ) -> DepartedDoorway {
        let mut doorway = DepartedDoorway {
            origin,
            doors: [None; DOORWAY_DOORS],
        };
        let Some((map, entries)) = self
            .bundle_map()
            .and_then(|map| Some((map, tile_entries(map, origin)?)))
        else {
            return doorway;
        };
        let mut doors = entries
            .entries
            .iter()
            .filter(|(key, _)| map.facts.doors().contains(*key))
            .map(|(key, _)| Some((*key, map.facts.doors().revision(*key))));
        for slot in &mut doorway.doors {
            *slot = doors.next().flatten();
        }
        if doors.next().is_some() {
            doorway.doors = [None; DOORWAY_DOORS];
        }
        doorway
    }

    /// M06-CLOSE: finish durable item moves before toggling the vacated door.
    /// The caller owns the lane. A staged STEP can retry after releasing it,
    /// and a direct USE can keep the committed movement and decline cleanup.
    pub(in crate::gameplay_transport) async fn close_departed_door(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: DepartedDoorway,
        movement_revision: u64,
    ) -> Result<DoorClose, crate::gameplay_transport::HolderBusy> {
        let mut parked = false;
        let result = crate::gameplay_transport::without_holder_wait(async {
            let outcome = self
                .close_departed_door_once(permit, actor, session, doorway, movement_revision)
                .await;
            parked = outcome == DoorClose::Parked;
            match outcome {
                DoorClose::Busy(busy) => Err(busy),
                outcome => Ok(outcome),
            }
        })
        .await;
        if parked {
            Ok(DoorClose::Parked)
        } else {
            result
        }
    }

    async fn close_departed_door_once(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: DepartedDoorway,
        movement_revision: u64,
    ) -> DoorClose {
        use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey, loop_move};
        match self
            .runtime
            .lock()
            .await
            .player_control_facts(actor, session)
        {
            Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
            Ok(_) => {}
            Err(_) => return DoorClose::Done,
        }
        let origin = doorway.origin;
        use crate::map::door::{DoorStepOut, DoorTileItem, door_step_out};
        use crate::map::overlay::AddedItem;
        let (Some(map), Some(position)) = (self.bundle_map(), tile_position(origin)) else {
            return DoorClose::Done;
        };
        let Some(entries) = tile_entries(map, origin) else {
            return DoorClose::Done;
        };
        let doors: Vec<_> = entries
            .entries
            .iter()
            .filter(|(key, facts)| {
                // A door toggled since the departure is not this close's to change.
                doorway.revision(*key) == Some(map.facts.doors().revision(*key))
                    && matches!(
                        door_step_out::<ItemKey>(facts.appearance_id, position, false, None, &[]),
                        DoorStepOut::Close { .. }
                    )
            })
            .copied()
            .collect();
        if doors.is_empty() {
            return DoorClose::Done;
        }
        let index = {
            let runtime = self.runtime.lock().await;
            match runtime.player_control_facts(actor, session) {
                Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
                Ok(_) => {}
                Err(_) => return DoorClose::Done,
            }
            let Ok(at) = runtime.read_actor_position(actor) else {
                return DoorClose::Done;
            };
            let Some(at) = tile_position(at.position()) else {
                return DoorClose::Done;
            };
            if crate::gameplay_transport::map_door::doorway_occupied(&runtime, actor, at, position)
            {
                return DoorClose::Done;
            }
            crate::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )
        };
        let Some(index) = index else {
            return DoorClose::Done;
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return DoorClose::Done;
        };
        let movable = |facts: &EntryFacts| {
            use crate::content::ReferenceItemField;
            let oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) =
                facts.definition
            else {
                return false;
            };
            let Some((key, revision)) = index.definition_at(reference) else {
                return false;
            };
            native.item_policy(key, revision).is_some_and(|policy| {
                matches!(&policy.record().semantics.physical, ReferenceItemField::Known(physical) if physical.movable == ReferenceItemField::Known(true))
            })
        };
        #[cfg(test)]
        if let Ok(barrier) = DIRECT_DOOR_GROUND_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let ground =
            match loop_move::loop_ground_in_lane(self, permit, map.overlay.base(), index).await {
                Ok(ground) => ground,
                Err(loop_move::LaneGroundError::HolderBusy(busy)) => return DoorClose::Busy(busy),
                Err(loop_move::LaneGroundError::Unavailable) => return DoorClose::Done,
            };
        let mut items = Vec::new();
        for (key, facts) in &entries.entries {
            if map.facts.doors().contains(*key) || !movable(facts) {
                continue;
            }
            let Some((_, ordinal)) = crate::map::view::placement_of(*key) else {
                return DoorClose::Done;
            };
            if ground
                .overlay()
                .tile(position)
                .is_some_and(|tile| tile.is_hidden(ordinal))
            {
                continue;
            }
            items.push(DoorTileItem {
                item: ItemKey::MapBase {
                    bundle_digest: map.overlay.base().digest(),
                    placement_key: *key,
                    reset_epoch: self.reset_epoch,
                },
                movable: true,
                corpse: false,
            });
        }
        if let Some(tile) = ground.overlay().tile(position) {
            for entry in tile.added() {
                let AddedItem::Ground(item) = entry.item() else {
                    continue;
                };
                // Corpses have a separate runtime/custody owner and never enter this loop-drop
                // projection. Temporal fields are immovable and are left on their own lane.
                let Some(facts) = ground.facts(&map.facts).added_entry(entry.item()) else {
                    return DoorClose::Done;
                };
                items.push(DoorTileItem {
                    item: ItemKey::Instance(item.item_instance_id),
                    movable: facts.pickupable && movable(&facts),
                    corpse: false,
                });
            }
        }
        let moves = items
            .iter()
            .filter(|item| item.movable && !item.corpse)
            .count();
        let destination = {
            let runtime = self.runtime.lock().await;
            door_step_out_destination(self, &runtime, map, actor, position, |tile| {
                let roots = ground.overlay().tile(tile).map_or(0, |tile| {
                    tile.added()
                        .iter()
                        .filter(|entry| matches!(entry.item(), AddedItem::Ground(_)))
                        .count()
                });
                roots.saturating_add(moves)
                    <= crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT
            })
        };
        for (key, facts) in doors {
            // The revision pinned at the commit, never the door as it reads now.
            let Some(revision) = doorway
                .revision(key)
                .filter(|pinned| map.facts.doors().revision(key) == *pinned)
            else {
                // Toggled since the departure: that later state is not this close's to change.
                continue;
            };
            let DoorStepOut::Close {
                item_moves,
                closed_id: _,
            } = door_step_out(facts.appearance_id, position, false, destination, &items)
            else {
                continue;
            };
            let fence = if item_moves.is_empty() {
                None
            } else {
                match CheckoutResult::classify(self.current_quest_fence_durable(session).await)
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(Some(fence)) => Some(fence.item_fence()),
                    CheckoutOutcome::Busy(busy) => return DoorClose::Busy(busy),
                    CheckoutOutcome::Acquired(None) => return DoorClose::Done,
                    CheckoutOutcome::Failed(error) => {
                        return if loop_move::retryable_move_error(&error) {
                            DoorClose::RetrySql
                        } else {
                            DoorClose::Done
                        };
                    }
                }
            };
            for (item, to) in item_moves {
                let mut hasher = Sha256::new()
                    .chain_update(b"oteryn:door-step-out:v1")
                    .chain_update(actor.placement_identity())
                    .chain_update(self.reset_epoch.to_be_bytes())
                    .chain_update(movement_revision.to_be_bytes())
                    .chain_update(key.to_be_bytes());
                match item {
                    ItemKey::Instance(id) => hasher.update(id),
                    ItemKey::MapBase {
                        bundle_digest,
                        placement_key,
                        ..
                    } => {
                        hasher.update(bundle_digest);
                        hasher.update(placement_key.to_be_bytes());
                    }
                    _ => return DoorClose::Done,
                }
                let digest = hasher.finalize();
                let mut id = [0; 8];
                id.copy_from_slice(&digest[..8]);
                let command = UseCommand {
                    game_session_id: session,
                    command_id: u64::from_be_bytes(id).max(1),
                    item_fence: fence,
                };
                let result = loop_move::relocate_source_item(
                    self,
                    permit,
                    actor,
                    command,
                    item,
                    loop_move::SourceItemOrigin::Door {
                        tile: position,
                        key,
                        revision,
                    },
                    to,
                )
                .await;
                use crate::gameplay_transport::item_move::LoopMoveResult;
                match result {
                    Ok(LoopMoveResult::Committed) => {}
                    Ok(LoopMoveResult::HolderBusy(busy)) => return DoorClose::Busy(busy),
                    Err(loop_move::SourceRelocationControlLost) => return DoorClose::Parked,
                    Ok(LoopMoveResult::Retry | LoopMoveResult::Busy) => return DoorClose::RetrySql,
                    Ok(
                        LoopMoveResult::Refused(_)
                        | LoopMoveResult::TooFar
                        | LoopMoveResult::Unknown,
                    ) => return DoorClose::Done,
                }
            }
            let runtime = self.runtime.lock().await;
            match runtime.player_control_facts(actor, session) {
                Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
                Ok(_) => {}
                Err(_) => return DoorClose::Done,
            }
            let Ok(at) = runtime.read_actor_position(actor) else {
                return DoorClose::Done;
            };
            let Some(at) = tile_position(at.position()) else {
                return DoorClose::Done;
            };
            let occupied = crate::gameplay_transport::map_door::doorway_occupied(
                &runtime, actor, at, position,
            );
            // Same CAS/revision/cache invalidation as explicit USE. Closing requires no
            // level/storage predicate: only opening is gated by those donor requirements.
            if !matches!(
                map.facts
                    .doors()
                    .toggle(key, revision, occupied, u32::MAX, true),
                Some(crate::map::door::DoorUse::Toggled { open: false, .. })
            ) {
                return DoorClose::Done;
            }
            items.clear();
        }
        DoorClose::Done
    }
}

pub(in crate::gameplay_transport) fn door_step_out_destination(
    admission: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    actor: ExactActorRef,
    position: TilePos,
    mut accepts: impl FnMut(TilePos) -> bool,
) -> Option<TilePos> {
    // Crystal closing_door.lua queries east first, then south, with the same facts.
    // It probes with the departing creature, including when it has just arrived
    // on this candidate tile.
    crate::map::door::door_step_out_destination(position, |tile| {
        let cell = MovementLocalPosition {
            x: i32::from(tile.x),
            y: i32::from(tile.y),
            floor: -i16::from(tile.floor),
        };
        admission
            .movement_cells()
            .index()
            .lookup(
                admission.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: cell.x,
                    y: cell.y,
                    z: i32::from(cell.floor),
                },
            )
            .ok()
            == Some(crate::content::CollisionClass::Walkable)
            && !map.facts.doors().blocks(tile)
            && runtime.position_occupied_by_other(actor, cell) == Ok(false)
            && runtime.reserved_into_by_own_pending(actor, cell) == Ok(false)
            && accepts(tile)
    })
}

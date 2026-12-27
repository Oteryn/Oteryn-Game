//! Native STEP while the existing actor is in named House custody.
//! Current session, equipment and floor items are read under their original
//! owners; movement never constructs a Channel actor or substitutes its fence.

use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::durability::character_last_position::LastPositionRecord;
use crate::durability::house_interior::{HouseDoorAccess, HouseStepReadRequest};
use crate::durability::house_scope_handoff::HouseId;
use crate::foundation::{ChannelRuntimeV1, LocalPosition, MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use crate::map::floor::CellBlocker;
use crate::movement::speed::{EngineeringGroundSpeed, QualifiedCellGroundSpeed};
use crate::movement::{CardinalStep, MovementError};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, StepOutcome,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_STEP_BUSY:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub type Reply = (StepOutcome, Option<Duration>);

pub type ItemCells = BTreeMap<LogicalCell, Option<FloorItems>>;

#[derive(Default)]
pub struct FloorItems {
    pub blocked: bool,
    pub height: u16,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_STEP_PREPARED_LANE:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn plan_house_podium_approach(
        &self,
        admitted: AdmittedSession,
        item: [u8; 16],
    ) -> crate::gameplay_transport::house_podium::Approach {
        use crate::gameplay_transport::house_podium::Approach;
        self.read_house_podium_route(admitted, item)
            .await
            .unwrap_or(Approach::Unavailable)
    }

    pub async fn read_house_podium_route(
        &self,
        admitted: AdmittedSession,
        item: [u8; 16],
    ) -> Option<crate::gameplay_transport::house_podium::Approach> {
        use crate::gameplay_transport::house_podium::Approach;
        use crate::movement::path_search::CHASE_SEARCH_DISTANCE;
        use crate::movement::path_search::chebyshev;
        use crate::movement::path_search::measured_creature_route;
        use crate::movement::path_search::route_next_to;

        let actor = admitted.runtime_actor?;
        let fence = admitted.item_fence?;
        let session = admitted.game_session_id;
        let state = self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, session)
            .ok()?;
        if state.scope != fence.runtime_scope
            || state.generation != fence.scope_ownership_generation
        {
            return None;
        }
        let house = HouseId::new(self.world_id, &state.house)?;
        let Some(bytes) = self
            .root
            .house_podium_target(self.holder, fence, house.clone(), item)
            .await
            .ok()?
        else {
            // A current read with no matching item still has the existing empty projection.
            return Some(Approach::Ready);
        };
        let coord = |i| Some(i32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
        let target = MovementLocalPosition {
            x: coord(0)?,
            y: coord(4)?,
            floor: i16::try_from(coord(8)?).ok()?,
        };
        let start = movement(state.position);
        if start.floor != target.floor {
            return Some(Approach::NoPath);
        }
        if chebyshev(start, target) <= 1 {
            return Some(Approach::Ready);
        }

        let request = HouseStepReadRequest {
            fence,
            origin_channel: *self.channel_id.as_bytes(),
            house,
            bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
            content_digest: self
                .runtime
                .lock()
                .await
                .content_pin()
                .server_artifact_digest(),
        };
        let diagonal = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1);
        let retry = AdmissionRetryBudget::for_command(self.root);
        let mut context = (self, state, Approach::Unavailable, false);
        loop {
            context.3 = false;
            let result = self
                .root
                .with_house_step_read(
                    self.character,
                    self.holder,
                    request.clone(),
                    &mut context,
                    move |read, (owner, state, route, busy)| {
                        let (Ok(runtime), Ok(doors)) =
                            (owner.runtime.try_lock(), owner.door.try_lock())
                        else {
                            *busy = true;
                            return false;
                        };
                        if !runtime
                            .house_actor_state(actor, session)
                            .is_ok_and(|current| current == *state)
                        {
                            return false;
                        }
                        let Some(items) = owner
                            .active_generation
                            .and_then(crate::content::ActiveGeneration::native_gameplay)
                            .and_then(|content| item_cells(&read.interior.items, content))
                        else {
                            return false;
                        };
                        let cells = owner.movement_cells();
                        let blocker = HouseBlocker {
                            door_access: &read.door_access,
                            cells,
                            bundle: owner.bundle_map(),
                            house: &state.house,
                            items: &items,
                            doors: doors.blocking_cells(),
                            released_solids: &read.released_solids,
                        };
                        let tile_cost = |at| {
                            let tile = cell(at);
                            (!blocker.blocks(tile)
                                && (cells.index().lookup(cells.scope(), tile)
                                    == Ok(CollisionClass::Walkable)
                                    || blocker.permits_house_door(tile)
                                    || blocker.releases_static_blocker(tile))
                                && !runtime
                                    .house_cell_occupied_except(
                                        actor,
                                        session,
                                        LocalPosition {
                                            x: at.x,
                                            y: at.y,
                                            floor: at.floor,
                                        },
                                    )
                                    .unwrap_or(true))
                            .then_some(0)
                        };
                        let path = if diagonal {
                            route_next_to(start, target, CHASE_SEARCH_DISTANCE, tile_cost)
                        } else {
                            measured_creature_route(start, target, false, tile_cost).0
                        };
                        *route = path.map_or(Approach::NoPath, |steps| {
                            Approach::Walk(steps.into_iter().map(step_direction).collect())
                        });
                        false
                    },
                )
                .await;
            if !context.3
                && !result
                    .as_ref()
                    .is_err_and(|error| error.is_holder_unavailable())
            {
                return result.ok().map(|()| context.2);
            }
            if !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                if let Err(error) = &result
                    && let Some(busy) = error.holder_busy()
                {
                    oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                }
                return None;
            }
        }
    }
}

pub fn movement(position: LocalPosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

pub fn cell(position: MovementLocalPosition) -> LogicalCell {
    LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    }
}

pub fn cardinal(direction: StepDirection) -> (CardinalStep, MovementFacing) {
    match direction {
        StepDirection::North => (CardinalStep::North, MovementFacing::North),
        StepDirection::East => (CardinalStep::East, MovementFacing::East),
        StepDirection::South => (CardinalStep::South, MovementFacing::South),
        StepDirection::West => (CardinalStep::West, MovementFacing::West),
        StepDirection::NorthEast => (CardinalStep::NorthEast, MovementFacing::East),
        StepDirection::SouthEast => (CardinalStep::SouthEast, MovementFacing::East),
        StepDirection::SouthWest => (CardinalStep::SouthWest, MovementFacing::West),
        StepDirection::NorthWest => (CardinalStep::NorthWest, MovementFacing::West),
    }
}

pub fn step_direction(step: CardinalStep) -> StepDirection {
    match step {
        CardinalStep::North => StepDirection::North,
        CardinalStep::East => StepDirection::East,
        CardinalStep::South => StepDirection::South,
        CardinalStep::West => StepDirection::West,
        CardinalStep::NorthEast => StepDirection::NorthEast,
        CardinalStep::SouthEast => StepDirection::SouthEast,
        CardinalStep::SouthWest => StepDirection::SouthWest,
        CardinalStep::NorthWest => StepDirection::NorthWest,
    }
}

pub fn item_cells(
    items: &[crate::durability::house_interior::HouseInteriorLoadedItem],
    content: &crate::content::native_gameplay::NativeGameplayState,
) -> Option<ItemCells> {
    let mut cells = ItemCells::new();
    for item in items {
        if item.definition.family != "Item" || item.spatial_position.len() != 12 {
            return None;
        }
        let part = |index| {
            Some(i32::from_be_bytes(
                item.spatial_position
                    .get(index..index + 4)?
                    .try_into()
                    .ok()?,
            ))
        };
        let position = LogicalCell {
            x: part(0)?,
            y: part(4)?,
            z: part(8)?,
        };
        let current = cells
            .entry(position)
            .or_insert_with(|| Some(FloorItems::default()));
        // Collision facts may be incomplete for placeable items such as podiums.
        // A known location still lets us fence that cell during unrelated steps.
        *current = current.take().and_then(|mut stack| {
            let policy = content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )?;
            if policy.source_digest() != content.source_digest() {
                return None;
            }
            let attributes = &policy.record().attributes;
            stack.blocked |= attributes.blocks_movement?;
            stack.height = stack
                .height
                .checked_add(u16::from(attributes.has_height?))?;
            Some(stack)
        });
    }
    Some(cells)
}

pub fn resolve_destination(
    cells: &NativeEntryMovementCells,
    origin: MovementLocalPosition,
    direction: CardinalStep,
    blocked: &dyn CellBlocker,
    items: &ItemCells,
) -> Result<(MovementLocalPosition, bool), MovementError> {
    if crate::map::floor::table_of(cells).is_some() {
        return crate::map::floor::resolve_house_step(cells, origin, direction, false, blocked);
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        let destination = crate::movement::source_floor_change::resolve_house_step(
            cells,
            origin,
            direction,
            |at| {
                let height = match items.get(&cell(at)) {
                    Some(stack) => stack.as_ref()?.height,
                    None => 0,
                };
                Some((blocked.blocks(cell(at)), height))
            },
        )?;
        return Ok((destination, destination.floor != origin.floor));
    }
    let (dx, dy) = direction.delta();
    let destination = MovementLocalPosition {
        x: origin
            .x
            .checked_add(dx)
            .ok_or(MovementError::CoordinateOverflow)?,
        y: origin
            .y
            .checked_add(dy)
            .ok_or(MovementError::CoordinateOverflow)?,
        floor: origin.floor,
    };
    if blocked.blocks(cell(destination))
        || cells.index().lookup(cells.scope(), cell(destination)) != Ok(CollisionClass::Walkable)
    {
        return Err(MovementError::Blocked);
    }
    Ok((destination, false))
}

pub struct HouseBlocker<'a> {
    pub door_access: &'a HouseDoorAccess,
    pub cells: &'a NativeEntryMovementCells,
    pub bundle: Option<&'a crate::map::boot::BundleMap>,
    pub house: &'a str,
    pub items: &'a ItemCells,
    pub doors: &'a BTreeSet<LogicalCell>,
    pub released_solids: &'a [u64],
}

impl HouseBlocker<'_> {
    pub fn bundle_door(&self, cell: LogicalCell) -> Option<(crate::map::overlay::TilePos, u32)> {
        let facts = &self.bundle?.facts;
        let tile = crate::map::overlay::TilePos {
            x: u16::try_from(cell.x).ok()?,
            y: u16::try_from(cell.y).ok()?,
            floor: i8::try_from(cell.z).ok()?.checked_neg()?,
        };
        let house = crate::gameplay_transport::house_query::source_house_id(self.house)?;
        facts.house_door(tile, house)?;
        Some((tile, house))
    }

    pub fn door_allowed(&self, cell: LogicalCell) -> Option<bool> {
        if self.bundle.is_some() {
            let (tile, house) = self.bundle_door(cell)?;
            return Some(
                self.door_access.permits(tile.x, tile.y, tile.floor)
                    || self.bundle?.facts.house_door_is_authored_open(tile, house),
            );
        }
        let placement = self
            .cells
            .house_tiles()
            .house_at(self.cells.scope(), cell)
            .ok()??;
        if placement.house().key != self.house || placement.door_at(cell).is_none() {
            return None;
        }
        Some(self.door_access.permits(
            u16::try_from(cell.x).ok()?,
            u16::try_from(cell.y).ok()?,
            i8::try_from(cell.z).ok()?,
        ))
    }
}

impl CellBlocker for HouseBlocker<'_> {
    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        let Some((tile, house)) = self.bundle_door(cell) else {
            return false;
        };
        self.door_access.permits(tile.x, tile.y, tile.floor)
            && self.bundle.is_some_and(|map| {
                map.facts
                    .house_threshold_walkable(map.overlay.base(), tile, house)
            })
    }

    fn blocks(&self, cell: LogicalCell) -> bool {
        self.blocks_with_entry_threshold(cell, false)
    }

    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        if self.released_solids.is_empty()
            || !is_house_cell(self.cells, self.bundle, self.house, cell)
        {
            return false;
        }
        let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(cell.x),
            u16::try_from(cell.y),
            i8::try_from(cell.z).ok().and_then(i8::checked_neg),
        ) else {
            return false;
        };
        self.bundle.is_some_and(|bundle| {
            bundle.facts.house_replacements_walkable(
                bundle.overlay.base(),
                crate::map::overlay::TilePos { x, y, floor },
                self.released_solids,
            )
        })
    }
}

impl HouseBlocker<'_> {
    pub fn blocks_with_entry_threshold(
        &self,
        cell: LogicalCell,
        retain_entry_threshold: bool,
    ) -> bool {
        if i16::try_from(cell.z).is_err() {
            return true;
        }
        // A genuinely absent source cell must remain absent to the native
        // floor resolver (which may retain the entered tile). House membership
        // fences existing tiles; it never manufactures a solid tile in air.
        let outside = match self.cells.index().lookup(self.cells.scope(), cell) {
            Ok(_) => !is_house_cell(self.cells, self.bundle, self.house, cell),
            Err(crate::content::static_cell_engine::StaticCellEngineError::Absent) => false,
            Err(_) => true,
        };
        let allowed = self.door_allowed(cell);
        let door = !retain_entry_threshold
            && (allowed == Some(false)
                || (allowed.is_none()
                    && self.bundle.map_or_else(
                        || self.doors.contains(&cell),
                        |bundle| crate::map::floor::BundleDoors(&bundle.facts).blocks(cell),
                    )));
        outside
            || door
            || self
                .items
                .get(&cell)
                .is_some_and(|stack| stack.as_ref().is_none_or(|stack| stack.blocked))
    }
}

pub fn is_house_cell(
    cells: &NativeEntryMovementCells,
    bundle: Option<&crate::map::boot::BundleMap>,
    house: &str,
    cell: LogicalCell,
) -> bool {
    if let Some(bundle) = bundle {
        let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(cell.x),
            u16::try_from(cell.y),
            i8::try_from(cell.z),
        ) else {
            return false;
        };
        let Some(floor) = floor.checked_neg() else {
            return false;
        };
        let tile = crate::map::overlay::TilePos { x, y, floor };
        return crate::gameplay_transport::house_query::source_house_id(house)
            .is_some_and(|source| bundle.facts.house_id(tile) == Some(source));
    }
    cells
        .house_tiles()
        .house_at(cells.scope(), cell)
        .is_ok_and(|placement| placement.is_some_and(|placement| placement.house().key == house))
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// A saved House row names the content that wrote it. While its tile still exists and is
    /// still this House's, the place is kept under the current pin; `None` means the place is
    /// gone. The saved row itself stays the exact-row fence of the handoff.
    pub fn repinned_house_record(
        &self,
        runtime: &ChannelRuntimeV1,
        house: &str,
        position: LocalPosition,
        saved: LastPositionRecord,
    ) -> Option<LastPositionRecord> {
        let cells = self.movement_cells();
        let at = cell(movement(position));
        if cells.index().lookup(cells.scope(), at).is_err()
            || !is_house_cell(cells, self.bundle_map(), house, at)
        {
            return None;
        }
        let pin = runtime.content_pin();
        Some(LastPositionRecord {
            coordinate_frame_digest: pin.frame_binding_digest(),
            map_revision_digest: runtime.map_revision_digest(),
            server_artifact_digest: pin.server_artifact_digest(),
            ..saved
        })
    }
}

pub fn house_step_duration(
    cells: &NativeEntryMovementCells,
    destination: MovementLocalPosition,
    speed: u16,
    direction: CardinalStep,
) -> Option<Duration> {
    use crate::content::bundle_spell_tiles::tile_pos;
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;

    if let NativeMovementCollisionIndex::Bundle(index) = cells.index() {
        let pos = tile_pos(cell(destination))?;
        return oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::actor_movement::bundle_duration_onto(
            index.map().house_ground_speed(pos),
            Some(speed),
            direction,
        )
        .ok();
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        crate::movement::speed::player_directional_step_duration(
            &QualifiedCellGroundSpeed { cells },
            cell(destination),
            speed,
            direction,
        )
    } else {
        crate::movement::speed::player_directional_step_duration(
            &EngineeringGroundSpeed,
            cell(destination),
            speed,
            direction,
        )
    }
}

#[cfg(test)]
#[test]
fn review1_house_diagonal_pacing_applies_multiplier_once() -> Result<(), String> {
    let world = crate::foundation::WorldId::decode(&[
        1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
    ])
    .map_err(|e| format!("{e:?}"))?;
    let room = crate::content::qualify_native_entry_room(world).map_err(|e| format!("{e:?}"))?;
    let cells = room.movement_cells();
    let destination = MovementLocalPosition {
        x: 1,
        y: 0,
        floor: 7,
    };
    let cardinal =
        house_step_duration(cells, destination, 220, CardinalStep::East).ok_or("cardinal")?;
    let diagonal =
        house_step_duration(cells, destination, 220, CardinalStep::NorthEast).ok_or("diagonal")?;
    assert_eq!(Some(diagonal), cardinal.checked_mul(3));
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_RESUME_COLLISION_BUSY: std::sync::Arc<tokio::sync::Notify>;
}

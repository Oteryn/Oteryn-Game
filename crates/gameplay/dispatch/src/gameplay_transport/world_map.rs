//! MAP-WIRE-2: the server side of domain 17 `WORLD_MAP_VIEW` (MAP-WIRE-1 contract §2-§4) for one
//! GameSession.
//!
//! - **Plan.** [`plan`] composes every tile of the window ([`crate::map::view`]), resolves
//!   `first_visible_floor` from the full composed stacks, cuts each stack and ranks the
//!   handle-bearing entries that are sent: the first `MAPW-RL-04` carry handles, the rest are
//!   `display_only`.
//! - **Snapshot or delta.** [`SessionMapView`] keeps the tiles it last sent. Each update plans the
//!   whole window again and sends every tile whose wire form changed, including a handle that a
//!   budget rerank gave or took, and clears every tile still in view that became empty. A step
//!   whose changes exceed `MAPW-RL-03`, a floor change, a teleport and a change of
//!   `(content_generation, bundle_digest, reset_epoch)` send a snapshot instead. A step with no
//!   changed tile sends the origin alone, and a changed `first_visible_floor` alone sends only
//!   the header.
//! - **Handles.** The handle-bearing entries within the budget are the session handle table's
//!   map view ([`SessionItemView::map_view`]); an entry that leaves it loses its handle. A base
//!   handle is bound to `(bundle_digest, placement_key, reset_epoch)`.
//! - **Targets.** [`resolve_map_target`] resolves the 40-byte `WorldObjectTargetV1` of a
//!   `base_ordinal` entry (contract §4) and [`resolve_map_handle`] a handle-bearing entry. Command
//!   9 from a base-entry handle is `ITEM_MOVE_OUTCOME_NOT_SUPPORTED` until MAP-PICKUP-1
//!   ([`move_source_outcome`]).
//! - **Domain 1.** With capability 18, Ground items and corpses are carried only in map tiles
//!   ([`carried_in_domain_1`]).
//!
//! MAP-CUTOVER-1b: a bundle World offers capability 18 and its sessions plan their window over
//! the Channel's map view ([`crate::map::boot::BundleMap`]); a fixture World never offers it.
//! The registry entry stays `offered: false`. Map targets and handles have no consumer before
//! MAP-PICKUP-1.

#![cfg_attr(not(test), allow(dead_code))]

mod house;
pub(super) use house::{DecoratedFacts, HouseBaseMapEntry};

use super::item_view::{
    ItemHandleTable, ItemKey, ItemViewDelta, ItemViewError, ItemViewSnapshotDomain, SessionItemView,
};
use super::world_spatial::{ActorPosition, EntityKind};
use crate::map::overlay::{ChannelOverlay, TileOverlayView, TilePos};
use crate::map::view::{
    self, ComposedEntry, EntrySource, MapFacts, RoofFacts, ViewError, WindowLayout,
};
use oteryn_gameplay_world::map_view_diff::{Planned, SentView, encode};
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::world_map::{
    DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MAX_MAP_VIEW_HANDLES, MapDefinition, MapItem, MapOrigin,
    MapTile, MapViewHeader, SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW,
    WorldMapWireError,
};
#[cfg(test)]
use oteryn_protocol_oteryn::world_map::{
    MAX_DELTA_ENTRIES, WorldMapViewDelta, in_window, tile_order,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::placement_key_for_target;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapHandleTarget, MapObjectTarget, MapTargetRefusal, MapViewSource, resolve_map_handle,
    resolve_map_target,
};

pub(super) const TRAINING_BOOK_HEADING: &str = "Information on Offline Training:";

pub(super) fn training_book_text<'a>(
    facts: &'a impl MapFacts,
    entry: &ComposedEntry,
) -> Option<&'a str> {
    let EntrySource::Base { placement_key, .. } = entry.source else {
        return None;
    };
    let item = entry.facts;
    // Placement text binds the book to the map and keeps it outside portable custody.
    if item.appearance_id != 11441
        || item.pickupable
        || !matches!(
            item.definition,
            oteryn_protocol_oteryn::world_map::MapDefinition::Item(_)
        )
    {
        return None;
    }
    facts
        .base_text(placement_key)
        .filter(|text| text.lines().next() == Some(TRAINING_BOOK_HEADING))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapViewError {
    /// The actor is not at a native map position.
    Position,
    View(ViewError),
    Items(ItemViewError),
    Wire(WorldMapWireError),
}

impl From<ViewError> for MapViewError {
    fn from(error: ViewError) -> Self {
        Self::View(error)
    }
}

impl From<ItemViewError> for MapViewError {
    fn from(error: ItemViewError) -> Self {
        Self::Items(error)
    }
}

impl From<WorldMapWireError> for MapViewError {
    fn from(error: WorldMapWireError) -> Self {
        Self::Wire(error)
    }
}

/// One sent entry before the handle table is consulted.
#[derive(Debug, Clone, Copy)]
struct PlannedEntry {
    source: EntrySource,
    item: MapItem,
    handle_bearing: bool,
    /// Within `MAPW-RL-04`; only for handle-bearing entries.
    in_budget: bool,
}

#[derive(Debug, Clone, Copy)]
struct PlannedTile {
    position: ActorPosition,
    /// The tile's entries are `MapPlan::entries[start..start + len]`.
    start: usize,
    len: usize,
    more: bool,
    ground_speed: u16,
}

/// The whole window of one actor position, ready for the handle table.
#[derive(Debug, Clone)]
pub struct MapPlan {
    header: MapViewHeader,
    /// The non-empty tiles in wire order, deepest floor first.
    tiles: Vec<PlannedTile>,
    entries: Vec<PlannedEntry>,
    /// The handle-bearing entries within the budget, nearest first.
    keys: Vec<ItemKey>,
    scratch: PlanBuffers,
}

/// The buffers of a plan, kept between the updates of a view so that a plan does not grow them
/// again.
#[derive(Debug, Clone, Default)]
pub struct PlanBuffers {
    tiles: Vec<PlannedTile>,
    entries: Vec<PlannedEntry>,
    keys: Vec<ItemKey>,
    pool: Vec<ComposedEntry>,
    slots: Vec<Slot>,
    roof: Vec<RoofFacts>,
    ranked: Vec<(u128, usize)>,
}

impl MapPlan {
    /// The handle-table keys within the budget, nearest first.
    pub fn keys(&self) -> &[ItemKey] {
        &self.keys
    }

    /// The buffers of this plan, for the next.
    fn into_buffers(self) -> PlanBuffers {
        PlanBuffers {
            tiles: self.tiles,
            entries: self.entries,
            keys: self.keys,
            ..self.scratch
        }
    }

    /// The wire tiles in wire order, with the handles `table` holds.
    fn tiles(
        &self,
        table: &ItemHandleTable,
        source: &MapViewSource<'_, impl MapFacts>,
    ) -> Result<Vec<MapTile>, MapViewError> {
        let mut tiles = Vec::with_capacity(self.tiles.len());
        for tile in &self.tiles {
            let mut items = Vec::with_capacity(tile.len);
            for entry in &self.entries[tile.start..tile.start + tile.len] {
                let origin = match entry.source {
                    EntrySource::Base {
                        ordinal,
                        placement_key,
                        ..
                    } if !entry.handle_bearing => MapOrigin::BaseOrdinal {
                        ordinal,
                        object_revision: source.facts.object_revision(placement_key),
                    },
                    _ if entry.in_budget => {
                        let key = source.item_key(entry.source.key());
                        let handle = table
                            .handle(&key)
                            .ok_or(MapViewError::Items(ItemViewError::LimitExceeded))?;
                        MapOrigin::Handle(handle)
                    }
                    _ => MapOrigin::DisplayOnly,
                };
                items.push(MapItem {
                    origin,
                    ..entry.item
                });
            }
            tiles.push(MapTile {
                position: tile.position,
                items,
                more: tile.more,
                ground_speed: tile.ground_speed,
            });
        }
        Ok(tiles)
    }
}

fn position(pos: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        floor: -i16::from(pos.floor),
    }
}

/// The native tile position of an actor position; `None` off the native grid.
pub fn tile_pos(actor: ActorPosition) -> Option<TilePos> {
    let pos = TilePos {
        x: u16::try_from(actor.x).ok()?,
        y: u16::try_from(actor.y).ok()?,
        floor: i8::try_from(actor.floor).ok()?,
    };
    (-15..=0).contains(&pos.floor).then_some(pos)
}

/// One composed window slot: its stack is `pool[start..start + len]`.
#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    start: usize,
    len: usize,
    ground_speed: u16,
}

/// The overlay of each window slot, bucketed in one pass over the overlay's tiles.
fn window_overlay<'a>(
    overlay: &'a ChannelOverlay,
    layout: &WindowLayout,
) -> Vec<Option<TileOverlayView<'a>>> {
    let mut slots = vec![None; layout.len()];
    for (pos, view) in overlay.tiles() {
        if let Some(slot) = layout.slot_of(pos) {
            slots[slot] = Some(view);
        }
    }
    slots
}

/// Plans the window of an actor at `actor` (contract §2, §3).
pub fn plan<F: MapFacts>(
    source: &MapViewSource<'_, F>,
    actor: ActorPosition,
) -> Result<MapPlan, MapViewError> {
    plan_with(source, actor, PlanBuffers::default())
}

/// One original HouseInterior item, with facts from the current content pin.
/// It uses the ordinary bounded map handles while retaining its distinct custody.
pub(super) struct HouseMapEntry {
    pub position: TilePos,
    pub item: [u8; 16],
    pub ordinal: u64,
    pub facts: view::EntryFacts,
}

/// [`plan`] in the buffers of an earlier plan.
fn plan_with<F: MapFacts>(
    source: &MapViewSource<'_, F>,
    actor: ActorPosition,
    buffers: PlanBuffers,
) -> Result<MapPlan, MapViewError> {
    plan_with_house(source, actor, buffers, None, &[])
}

fn plan_with_house<F: MapFacts>(
    source: &MapViewSource<'_, F>,
    actor: ActorPosition,
    buffers: PlanBuffers,
    house: Option<&[HouseMapEntry]>,
    training_targets: &[std::num::NonZeroU32],
) -> Result<MapPlan, MapViewError> {
    let mut house_tiles = std::collections::BTreeMap::<TilePos, Vec<&HouseMapEntry>>::new();
    let mut unique = std::collections::BTreeSet::new();
    let channel_overlay = house.is_none();
    for entry in house.unwrap_or_default() {
        if entry.ordinal == 0
            || !unique.insert(entry.item)
            || !source.facts.house_tile(entry.position)
            || source
                .overlay
                .base()
                .tile(entry.position.x, entry.position.y, entry.position.floor)
                .is_none()
        {
            return Err(MapViewError::Wire(WorldMapWireError::Malformed));
        }
        house_tiles.entry(entry.position).or_default().push(entry);
    }
    for entries in house_tiles.values_mut() {
        entries.sort_unstable_by_key(|entry| entry.ordinal);
        if entries
            .windows(2)
            .any(|pair| pair[0].ordinal == pair[1].ordinal)
        {
            return Err(MapViewError::Wire(WorldMapWireError::Malformed));
        }
    }
    let append_house = |pos, pool: &mut Vec<ComposedEntry>| {
        if let Some(entries) = house_tiles.get(&pos) {
            pool.extend(entries.iter().map(|entry| ComposedEntry {
                source: EntrySource::House(entry.item),
                facts: entry.facts,
            }));
        }
    };
    let PlanBuffers {
        mut tiles,
        mut entries,
        mut keys,
        mut pool,
        mut slots,
        mut roof,
        mut ranked,
    } = buffers;
    let at = tile_pos(actor).ok_or(MapViewError::Position)?;
    let layout = WindowLayout::of(at).ok_or(MapViewError::Position)?;
    // An empty House still excludes every Channel ground/volatile overlay.
    let overlays = channel_overlay.then(|| window_overlay(source.overlay, &layout));
    pool.clear();
    slots.clear();
    slots.resize(layout.len(), Slot::default());
    roof.clear();
    roof.resize(layout.len(), RoofFacts::EMPTY);
    for (index, slot) in slots.iter_mut().enumerate() {
        let Some(pos) = layout.pos_of(index) else {
            continue;
        };
        let overlay = overlays.as_ref().and_then(|tiles| tiles[index]);
        let start = pool.len();
        let base = source.overlay.base();
        let ground_speed = view::compose_into(base, overlay, source.facts, pos, &mut pool)?;
        let ground_speed = if channel_overlay
            && ground_speed == 0
            && super::cake_event::has_projected_bridge_floor(
                base,
                source.facts,
                pos,
                &pool[start..],
            ) {
            // Crystal 48227 supplies native walkable ground at source speed 150.
            150
        } else {
            ground_speed
        };
        append_house(pos, &mut pool);
        *slot = Slot {
            start,
            len: pool.len() - start,
            ground_speed,
        };
        roof[index] = RoofFacts::of_entries(&pool[start..]);
    }
    // The visible-floor rule can read tiles above the window (underground actors).
    let mut outside: Vec<(TilePos, RoofFacts)> = Vec::new();
    let mut scratch = Vec::new();
    for pos in view::roof_positions(at) {
        if layout.slot_of(pos).is_none() {
            scratch.clear();
            view::compose_into(
                source.overlay.base(),
                if channel_overlay {
                    source.overlay.tile(pos)
                } else {
                    None
                },
                source.facts,
                pos,
                &mut scratch,
            )?;
            append_house(pos, &mut scratch);
            outside.push((pos, RoofFacts::of_entries(&scratch)));
        }
    }
    let first_visible_floor = view::first_visible_floor(at, |pos| match layout.slot_of(pos) {
        Some(slot) => roof[slot],
        None => outside
            .iter()
            .find(|(candidate, _)| *candidate == pos)
            .map_or(RoofFacts::EMPTY, |(_, facts)| *facts),
    });

    tiles.clear();
    entries.clear();
    ranked.clear();
    for (index, slot) in slots.iter().enumerate() {
        if slot.len == 0 {
            continue;
        }
        let Some(pos) = layout.pos_of(index) else {
            continue;
        };
        let stack = &pool[slot.start..slot.start + slot.len];
        let (kept, more) = view::cut_indices(stack.len());
        let start = entries.len();
        for stack_index in kept {
            let entry = &stack[stack_index];
            // Training commands address fixed statues and exercise dummies through map handles.
            // Apply the usual handle budget without altering pickup or container policy.
            let training_target = matches!(entry.source, EntrySource::Base { .. })
                && matches!(entry.facts.definition, MapDefinition::Item(reference)
                    if training_targets.contains(&reference));
            let handle_bearing = entry.source.handle_bearing()
                || training_target
                || training_book_text(source.facts, entry).is_some();
            if handle_bearing {
                ranked.push((view::budget_key(at, pos, stack_index), entries.len()));
            }
            entries.push(PlannedEntry {
                source: entry.source,
                item: MapItem {
                    definition: entry.facts.definition,
                    count: entry.facts.count,
                    sub_type: entry.facts.sub_type,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: entry.facts.appearance_id,
                },
                handle_bearing,
                in_budget: false,
            });
        }
        tiles.push(PlannedTile {
            position: position(pos),
            start,
            len: entries.len() - start,
            more,
            ground_speed: slot.ground_speed,
        });
    }
    ranked.sort_unstable_by_key(|(key, _)| *key);
    keys.clear();
    for (_, entry) in ranked.iter().take(MAX_MAP_VIEW_HANDLES) {
        let entry = &mut entries[*entry];
        entry.in_budget = true;
        keys.push(source.item_key(entry.source.key()));
    }
    Ok(MapPlan {
        header: MapViewHeader {
            content_generation: source.content_generation,
            bundle_digest: source.digest(),
            reset_epoch: source.reset_epoch,
            origin: position(at),
            first_visible_floor: -i16::from(first_visible_floor),
        },
        tiles,
        entries,
        keys,
        scratch: PlanBuffers {
            pool,
            slots,
            roof,
            ranked,
            ..PlanBuffers::default()
        },
    })
}

/// One update of domain 17.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapUpdate {
    Snapshot(ItemViewSnapshotDomain),
    Delta(ItemViewDelta),
}

/// One connection's view of domain 17: the tiles last sent and the domain revision.
#[derive(Debug, Default)]
pub struct SessionMapView {
    revision: u64,
    sent: Option<SentView>,
    buffers: PlanBuffers,
    training_targets_enabled: bool,
}

impl SessionMapView {
    /// The view of a new connection, whose revisions follow `last`.
    pub fn starting_after(last: u64) -> Self {
        Self {
            revision: last,
            sent: None,
            buffers: PlanBuffers::default(),
            training_targets_enabled: false,
        }
    }

    /// Whether the next update must be a snapshot: no window was sent on this view yet.
    pub(super) fn awaiting_snapshot(&self) -> bool {
        self.sent.is_none()
    }

    pub(super) fn with_training_targets(mut self, enabled: bool) -> Self {
        self.training_targets_enabled = enabled;
        self
    }

    pub(super) const fn training_targets_enabled(&self) -> bool {
        self.training_targets_enabled
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Item definition from the last map projection for a live handle.
    pub(super) fn projected_definition(
        &self,
        handle: std::num::NonZeroU64,
    ) -> Option<std::num::NonZeroU32> {
        self.sent
            .as_ref()?
            .tiles
            .iter()
            .flat_map(|tile| &tile.items)
            .find_map(|item| match (item.origin, item.definition) {
                (MapOrigin::Handle(shown), MapDefinition::Item(definition)) if shown == handle => {
                    Some(definition)
                }
                _ => None,
            })
    }

    /// Item definition for a base object in the last map projection.
    pub(super) fn projected_object_definition(
        &self,
        target: &WorldObjectTarget,
    ) -> Option<std::num::NonZeroU32> {
        let sent = self.sent.as_ref()?;
        let (digest, key) = target.placement.split_at_checked(32)?;
        if digest != sent.header.bundle_digest {
            return None;
        }
        let (pos, ordinal) = view::placement_of(u64::from_be_bytes(key.try_into().ok()?))?;
        let origin = MapOrigin::BaseOrdinal {
            ordinal,
            object_revision: target.expected_revision,
        };
        sent.tiles
            .iter()
            .find(|tile| tile.position == position(pos))?
            .items
            .iter()
            .find_map(|item| match item.definition {
                MapDefinition::Item(definition) if item.origin == origin => Some(definition),
                _ => None,
            })
    }

    /// The join snapshot of domain 17 at `actor`.
    pub fn snapshot<F: MapFacts>(
        &mut self,
        items: &mut SessionItemView,
        source: &MapViewSource<'_, F>,
        actor: ActorPosition,
    ) -> Result<ItemViewSnapshotDomain, MapViewError> {
        self.sent = None;
        match self.update(items, source, actor)? {
            Some(MapUpdate::Snapshot(snapshot)) => Ok(snapshot),
            _ => Err(MapViewError::Wire(WorldMapWireError::Malformed)),
        }
    }

    /// The update after an actor move or a change of a tile in view: a snapshot, a delta, or
    /// nothing when no tile, origin or `first_visible_floor` changed. On an error nothing is
    /// sent and the view keeps its last sent state.
    pub fn update<F: MapFacts>(
        &mut self,
        items: &mut SessionItemView,
        source: &MapViewSource<'_, F>,
        actor: ActorPosition,
    ) -> Result<Option<MapUpdate>, MapViewError> {
        self.update_with_training_targets(items, source, actor, &[])
    }

    pub(super) fn update_with_training_targets<F: MapFacts>(
        &mut self,
        items: &mut SessionItemView,
        source: &MapViewSource<'_, F>,
        actor: ActorPosition,
        training_targets: &[std::num::NonZeroU32],
    ) -> Result<Option<MapUpdate>, MapViewError> {
        let plan = plan_with_house(
            source,
            actor,
            std::mem::take(&mut self.buffers),
            None,
            training_targets,
        )?;
        self.update_plan(items, source, plan)
    }

    /// The same tile cutting, ranking, revision and rollback owner for a named
    /// House. An in-place transformation keeps the instance's existing handle.
    pub(super) fn update_house<F: MapFacts>(
        &mut self,
        items: &mut SessionItemView,
        source: &MapViewSource<'_, F>,
        actor: ActorPosition,
        house: &[HouseMapEntry],
    ) -> Result<Option<MapUpdate>, MapViewError> {
        let facts = house::Facts(source.facts);
        let source = MapViewSource {
            overlay: source.overlay,
            facts: &facts,
            content_generation: source.content_generation,
            reset_epoch: source.reset_epoch,
        };
        let plan = plan_with_house(
            &source,
            actor,
            std::mem::take(&mut self.buffers),
            Some(house),
            &[],
        )?;
        self.update_plan(items, &source, plan)
    }

    fn update_plan<F: MapFacts>(
        &mut self,
        items: &mut SessionItemView,
        source: &MapViewSource<'_, F>,
        plan: MapPlan,
    ) -> Result<Option<MapUpdate>, MapViewError> {
        let sent = self.sent.as_ref();
        let (planned, tiles) = items.map_view(plan.keys(), |table| {
            let tiles = plan
                .tiles(table, source)
                .map_err(|_| ItemViewError::Encode)?;
            encode(sent, &plan.header, tiles).map_err(|_| ItemViewError::Encode)
        })?;
        let update = match planned {
            Planned::Nothing => None,
            Planned::Snapshot(payload) => Some(MapUpdate::Snapshot(ItemViewSnapshotDomain {
                domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: advance(&mut self.revision)?,
                snapshot_type: SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                payload,
            })),
            Planned::Delta(payload) => {
                let from = self.revision;
                Some(MapUpdate::Delta(ItemViewDelta {
                    npc_purchase_command_ids: Vec::new(),
                    domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                    from,
                    to: advance(&mut self.revision)?,
                    delta_type: DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                    payload,
                }))
            }
        };
        if matches!(&update, Some(MapUpdate::Snapshot(_))) {
            let origin = plan.header.origin;
            super::operator_event(&format!(
                "event=map_view_snapshot revision={} tiles={} items={} origin_x={} origin_y={} origin_floor={} first_visible_floor={} origin_tile={}",
                self.revision,
                tiles.len(),
                tiles.iter().map(|tile| tile.items.len()).sum::<usize>(),
                origin.x,
                origin.y,
                origin.floor,
                plan.header.first_visible_floor,
                tiles
                    .iter()
                    .any(|tile| tile.position == origin && !tile.items.is_empty()),
            ));
        }
        self.sent = Some(SentView {
            header: plan.header,
            tiles,
        });
        self.buffers = plan.into_buffers();
        Ok(update)
    }
}

fn advance(revision: &mut u64) -> Result<u64, MapViewError> {
    *revision = revision
        .checked_add(1)
        .ok_or(MapViewError::Items(ItemViewError::Exhausted))?;
    Ok(*revision)
}

/// Command 9 from a base-entry handle (contract §3 Move source): `NOT_SUPPORTED`, writing
/// nothing, until MAP-PICKUP-1. `None` for every other source, which keeps its path.
pub const fn move_source_outcome(key: &ItemKey) -> Option<ItemMoveOutcome> {
    match key {
        ItemKey::MapBase { .. } => Some(ItemMoveOutcome::NotSupported),
        _ => None,
    }
}

/// Whether a domain-1 object of `kind` is carried in domain 1: with capability 18, Ground items
/// and corpses are carried only in map tiles (contract §3).
pub const fn carried_in_domain_1(kind: EntityKind, map_view: bool) -> bool {
    !(map_view && matches!(kind, EntityKind::GroundItem | EntityKind::Corpse))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_map_tests.rs"]
mod tests;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) use tests::external_container_map;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_map_real_tests.rs"]
mod real_tests;

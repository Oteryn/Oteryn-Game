//! MAP-FLOOR-1: floor changes (stairs, ladders, holes) of a bundle World.
//!
//! ADR-0021 and `OTERYN_WORLD_BUNDLE_FORMAT_V1` keep floor changes out of the bundle: a tile
//! changes floors because an entry placed on it has a `floor_change` fact in the content
//! catalogue. [`palette_mask`] resolves a palette entry against that catalogue (the generated
//! [`super::floor_catalogue`] table, kept equal to the JSON by a test), the boot collects the
//! flags of every tile into a [`FloorTable`], and a step is resolved by [`resolve_landing`], the
//! Canary `Tile::queryDestination` rules over the table and the bundle collision. The resolved
//! destination is committed by the owner turn through a sealed [`BundleStepProof`], exactly like
//! a source-map step. Rope-spot ascent also uses this movement owner, through
//! [`prepare_bundle_rope`]'s independently qualified sealed proof.
//!
//! NEWHAVEN-TELEPORT-1: the table also holds the bundle's teleports, the `teleport` attribute a
//! top-level entry carries (`OTERYN_WORLD_BUNDLE_FORMAT_V1` §9, matched one to one with a
//! Transition.Teleport record by the compiler). Like Canary's `Teleport::addThing`, a teleport
//! acts on the tile the step finally lands on and moves the player to its destination. The
//! destination is landed as it is, one hop: it is not followed through a further floor change or
//! teleport. A destination the bundle lacks or that cannot be entered leaves the player on the
//! teleport tile, as Canary leaves it for a missing destination tile; an ordinary teleport never places a
//! player on a cell it cannot enter. Explicit scripted callbacks use their separate
//! present-tile landing proof. A teleport adds no gate of its own: the step onto it is
//! qualified exactly like any other step. The landing rule of WORLD-INTERACTION-0 §6.6 applies to
//! the destination: an actor under a PZ block (PARTY-PVP-0 §8.1) does not land on a
//! protection-zone tile, nor on a tile whose zone facts are unknown, and stays on the teleport.
//! Monsters never enter a teleport tile (§6.5, [`is_teleport`]).
//!
//! Coordinates here are legacy `z` (`0..=15`, deeper is larger), the runtime floor of a bundle
//! World; [`TilePos`] keeps the native floor `-z`. Climbing uses the pinned appearance heights.

use super::floor_catalogue::{ITEM, OBJECT, TERRAIN};
mod door_displacement;
mod height;
pub use height::near_ledge;
mod house;
pub use door_displacement::{
    DoorOccupant, prepare_quest_door_displacement, prepare_quest_door_opening,
};
mod source_scene;
pub use source_scene::{
    SceneEvacuation, SceneOccupants, SourceSceneRelocation, prepare_source_scene,
};
mod platform;
mod quest_callback;
mod quest_callback_scene;
mod rope;
#[cfg(any(test, feature = "test-support"))]
pub(super) use rope::OFFSETS as UPSTAIRS_OFFSETS;
mod scripted_teleport;
use super::overlay::TilePos;
use super::palette_appearance;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::static_cell_engine::StaticCellEngineError;
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::map::boot::BundleCollisionIndexExt;
use crate::movement::{CardinalStep, MovementError};
pub use house::resolve_house_step;
use oteryn_world_bundle::bundle::Family;
pub use platform::prepare_quest_platform_rider;
pub use quest_callback::{
    prepare_quest_callback_teleport, prepare_quest_callback_teleport_facing,
    prepare_quest_encounter_ejection, prepare_quest_encounter_member, prepare_quest_step_refusal,
    prepare_quest_step_return,
};
pub use quest_callback_scene::{PreparedSceneRelocations, prepare_scene_relocations};
pub use rope::{
    LadderTarget, is_bundle_rope_spot, is_rope_spot_item, preload_content, prepare_bundle_ladder,
    prepare_bundle_rope,
};
pub use scripted_teleport::{
    QuestTeleportPolicy, prepare_quest_teleport_with_policy, prepare_scripted_quest_teleport_facing,
};
use std::collections::{BTreeMap, BTreeSet};
use {
    crate::foundation::{
        ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing, MovementLocalPosition,
        MovementPositionSnapshot,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DoomforgePortal {
    source: (u16, u16, i8),
    destination: (u16, u16, i8),
    appearance: u16,
}

// Invalid embedded data must never produce partial rules.
#[allow(clippy::expect_used)]
static DOOMFORGE: std::sync::LazyLock<DoomforgePortal> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/doomforge-portal.json"
    ))
    .expect("invalid movement/doomforge-portal")
});

#[test]
fn doomforge_loads() {
    assert!(DOOMFORGE.source != DOOMFORGE.destination && DOOMFORGE.appearance > 0);
}

// The quest's native facts reader validates the complete Koshei document.
#[allow(clippy::expect_used)]
static OPEN_COFFIN: std::sync::LazyLock<u16> = std::sync::LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    struct Coffin {
        opened: u16,
    }
    serde_json::from_str::<Coffin>(include_str!(
        "../../../../../content/quests/native-facts/koshei-amulet.json"
    ))
    .expect("missing Koshei coffin appearance")
    .opened
});
#[test]
fn embedded_open_coffin_loads() {
    std::sync::LazyLock::force(&OPEN_COFFIN);
}

/// Known immovable ladders selected from the authoritative object catalogue.
pub fn is_ladder_appearance(appearance: u16) -> bool {
    super::ladder_catalogue::LADDERS
        .binary_search(&appearance)
        .is_ok()
}

const DOWN: u8 = 1;
const NORTH: u8 = 2;
const SOUTH: u8 = 4;
const EAST: u8 = 8;
const WEST: u8 = 16;
const SOUTHALT: u8 = 32;
const EASTALT: u8 = 64;

/// The source bound on successive destination queries (`MAP_MAX_LAYERS`).
const MAX_DESTINATIONS: usize = 16;

/// The deepest legacy `z`.
const MAX_Z: i32 = 15;

/// The floor-change flags of the entry a palette key names, as a bit set; 0 for a key that is not
/// a Tibia appearance or whose catalogue fact is not a floor change.
pub fn palette_mask(family: Family, key: &str) -> u8 {
    let Some(appearance) = palette_appearance(key) else {
        return 0;
    };
    // The timed Koshei coffin is a canonical Item state outside the static
    // floor catalogue. Crystal 201189f8 items.xml:223–226 gives it floorchange=down.
    if family == Family::Item && appearance == *OPEN_COFFIN {
        return DOWN;
    }
    let lookup = |table: &[(u16, u8)]| {
        table
            .binary_search_by_key(&appearance, |(id, _)| *id)
            .map_or(0, |found| table[found].1)
    };
    match family {
        // Qualified map-only WorldObjects use the bundle's Terrain family.
        Family::Terrain if key.starts_with("oteryn:world-object.") => lookup(OBJECT),
        Family::Terrain => lookup(TERRAIN),
        // The compiler can route an Item palette key to a Terrain catalogue record (resolve.rs),
        // so an Item entry also carries the Terrain floor facts. The two id sets are disjoint.
        Family::Item => lookup(ITEM) | lookup(OBJECT) | lookup(TERRAIN),
    }
}

/// The tiles of a bundle World that change floors, with the OR of the flags of their entries,
/// and the tiles that teleport, with their destination.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FloorTable {
    tiles: BTreeMap<TilePos, u8>,
    teleports: BTreeMap<TilePos, TilePos>,
    teleport_sources: BTreeMap<TilePos, (u8, u16)>,
}

impl FloorTable {
    pub(super) fn activity_region(&self, bounds: [i32; 6]) -> Self {
        self.activity_region_with_exit(bounds, None)
    }
    pub(super) fn activity_region_with_exit(
        &self,
        bounds: [i32; 6],
        exit: Option<crate::content::LogicalCell>,
    ) -> Self {
        let inside = |pos| super::activity_footprint_contains(bounds, exit, pos);
        Self {
            tiles: self
                .tiles
                .iter()
                .filter(|(pos, _)| inside(**pos))
                .map(|(pos, mask)| (*pos, *mask))
                .collect(),
            teleports: self
                .teleports
                .iter()
                .filter(|(from, to)| inside(**from) && inside(**to))
                .map(|(from, to)| (*from, *to))
                .collect(),
            teleport_sources: self
                .teleport_sources
                .iter()
                .filter(|(from, _)| {
                    inside(**from) && self.teleports.get(*from).is_some_and(|to| inside(*to))
                })
                .map(|(from, source)| (*from, *source))
                .collect(),
        }
    }
    pub fn add(&mut self, pos: TilePos, mask: u8) {
        if mask != 0 {
            *self.tiles.entry(pos).or_insert(0) |= mask;
        }
    }

    /// Records the teleport of the tile at `from`; the first entry of a tile that teleports
    /// decides, as Canary's top teleport item does.
    pub fn add_teleport(&mut self, from: TilePos, to: TilePos) {
        self.teleports.entry(from).or_insert(to);
    }

    /// The destination of the teleport at `pos`, if the tile teleports.
    pub fn teleport(&self, pos: TilePos) -> Option<TilePos> {
        self.teleports.get(&pos).copied()
    }

    /// Binds the static attribute to its exact original top-level source Item.
    pub fn bind_teleport_source(&mut self, from: TilePos, ordinal: u8, appearance: u16) {
        self.teleport_sources
            .entry(from)
            .or_insert((ordinal, appearance));
    }

    /// A transformed or hidden source no longer supplies its original teleport attribute.
    /// Its current callback, if any, owns the replacement destination and prerequisite.
    pub fn teleport_for_source(
        &self,
        pos: TilePos,
        current: impl FnOnce(u8) -> Option<u16>,
    ) -> Option<TilePos> {
        let destination = self.teleport(pos)?;
        // Contributor-only destinations are committed by the fenced step callback.
        if oteryn_gameplay_world_change::counter::ordered_use::entry_route((
            pos.x, pos.y, pos.floor,
        ))
        .is_some()
        {
            return None;
        }
        if let Some(&(ordinal, appearance)) = self.teleport_sources.get(&pos) {
            if current(ordinal) != Some(appearance) {
                return None;
            }
            // The retained Doomforge map portal has no action ID. Its base
            // destination cannot grant travel independently of encounter state.
            if self.doomforge_portal(pos).is_some() {
                return None;
            }
        }
        Some(destination)
    }

    fn doomforge_portal(&self, at: TilePos) -> Option<u8> {
        if (at.x, at.y, at.floor) != DOOMFORGE.source {
            return None;
        }
        let &(ordinal, appearance) = self.teleport_sources.get(&at)?;
        (appearance == DOOMFORGE.appearance).then_some(ordinal)
    }

    /// How many tiles teleport.
    pub fn teleport_count(&self) -> usize {
        self.teleports.len()
    }

    /// How many tiles change floors.
    pub fn count(&self) -> usize {
        self.tiles.len()
    }

    /// The flags of the tile at `(x, y, z)`; 0 outside the map and on a plain tile.
    fn mask(&self, (x, y, z): Cell) -> u8 {
        pos(x, y, z)
            .and_then(|pos| self.tiles.get(&pos))
            .copied()
            .unwrap_or(0)
    }

    /// Whether the tile at `pos` changes floors.
    pub fn contains(&self, pos: TilePos) -> bool {
        self.tiles.contains_key(&pos)
    }

    /// Every floor-change tile, ascending.
    pub fn positions(&self) -> impl Iterator<Item = TilePos> + '_ {
        self.tiles.keys().copied()
    }

    /// The boot check: following the destinations from every floor-change tile that `ground`
    /// can enter ends within the source bound. A chain that does not end (a cycle) is bad data.
    pub fn validate(&self, ground: impl Fn(Cell) -> Ground) -> Result<(), TilePos> {
        for tile in self.positions() {
            let cell = (i32::from(tile.x), i32::from(tile.y), -i32::from(tile.floor));
            if ground(cell) == Ground::Walkable
                && follow(
                    &ground,
                    &|_| true,
                    &|pos| self.teleport(pos),
                    cell,
                    &|cell| self.mask(cell),
                    &|_| false,
                ) == Err(Refusal::Chain)
            {
                return Err(tile);
            }
        }
        Ok(())
    }
}

/// `(x, y, legacy z)`.
pub type Cell = (i32, i32, i32);

/// Whether a cell is closed to an actor by a dynamic fact (a closed door). A bundle step asks
/// only the few cells it considers, so an implementation answers by lookup, not by a set built
/// per step.
pub trait CellBlocker: Sync {
    fn ground_height(&self, _position: TilePos) -> usize {
        0
    }
    fn permits_party_walkthrough(
        &self,
        _runtime: &ChannelRuntimeV1,
        _mover: (ExactActorRef, GameSessionId),
        _occupant: (ExactActorRef, GameSessionId),
    ) -> bool {
        false
    }
    fn permits_house_door(&self, _cell: LogicalCell) -> bool {
        false
    }
    fn blocks(&self, cell: LogicalCell) -> bool;
    /// Current House placement state may release an exact immutable solid.
    fn releases_static_blocker(&self, _cell: LogicalCell) -> bool {
        false
    }
    /// Player door predicates default to fail-closed without admitted Character facts.
    fn admits_door_entry(&self, _requirement: super::door::DoorEntryRequirement) -> bool {
        false
    }

    /// An exact, unambiguous conditional callback owns this native portal's landing.
    /// Default movement retains the bundle teleport. Rechecked with the sealed proof.
    fn suppresses_native_teleport(&self, _cell: LogicalCell) -> bool {
        false
    }

    /// An exact, prequalified step callback may enter a base-blocked source.
    fn admits_blocked_native_transition(&self, _cell: LogicalCell) -> bool {
        false
    }

    /// An exact, unambiguous callback owns the tile's floor change or teleport.
    /// Ordinary movement stops at that tile so dispatch can enforce the callback.
    fn owns_native_transition(&self, _cell: LogicalCell) -> bool {
        false
    }
}

impl CellBlocker for BTreeSet<LogicalCell> {
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.contains(&cell)
    }
}

/// The closed bundle doors, read live through the indexed door lookup. The native floor is the
/// legacy `z` negated.
pub struct BundleDoors<'a>(pub &'a dyn CellBlocker);

impl CellBlocker for BundleDoors<'_> {
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.0.blocks(cell)
    }
}

fn pos(x: i32, y: i32, z: i32) -> Option<TilePos> {
    if !(0..=MAX_Z).contains(&z) {
        return None;
    }
    Some(TilePos {
        x: u16::try_from(x).ok()?,
        y: u16::try_from(y).ok()?,
        floor: -i8::try_from(z).ok()?,
    })
}

/// What a bundle holds at a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Absent,
    Blocked,
    Walkable,
}

/// Why no destination exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The step target is outside the map.
    Absent,
    /// The tile the step ends on is not enterable.
    Blocked,
    /// More than [`MAX_DESTINATIONS`] successive floor changes.
    Chain,
}

/// [`resolve_landing`] for an actor every enterable teleport destination admits.
#[cfg(test)]
pub fn resolve(
    table: &FloorTable,
    ground: impl Fn(Cell) -> Ground,
    origin: Cell,
    direction: CardinalStep,
) -> Result<Cell, Refusal> {
    resolve_landing(table, ground, |_| true, origin, direction)
}

/// The tile a player standing on `origin` ends on after stepping `direction`, following the
/// floor changes it enters. `landable` says whether the actor may land on an enterable teleport
/// destination (the PZ part of the landing rule); a refused landing leaves it on the teleport.
pub fn resolve_landing(
    table: &FloorTable,
    ground: impl Fn(Cell) -> Ground,
    landable: impl Fn(Cell) -> bool,
    origin: Cell,
    direction: CardinalStep,
) -> Result<Cell, Refusal> {
    resolve_landing_with_exhaust(
        table,
        ground,
        landable,
        origin,
        direction,
        &|cell| table.mask(cell),
        &|_| false,
    )
    .map(|(cell, _)| cell)
}

fn resolve_landing_with_exhaust(
    table: &FloorTable,
    ground: impl Fn(Cell) -> Ground,
    landable: impl Fn(Cell) -> bool,
    origin: Cell,
    direction: CardinalStep,
    mask: &impl Fn(Cell) -> u8,
    owns_transition: &impl Fn(Cell) -> bool,
) -> Result<(Cell, bool), Refusal> {
    resolve_landing_with_teleports(
        ground,
        landable,
        origin,
        direction,
        mask,
        |at| table.teleport(at),
        owns_transition,
    )
    .map(|(cell, starts_stairhop, _)| (cell, starts_stairhop))
}

/// The landing cell, whether the step starts a stairhop, and the facing of its last floor change.
type Landing = (Cell, bool, Option<MovementFacing>);

/// Crystal game.cpp:1866-1875: a creature turns to the way its last floor change moved it. A
/// straight or exactly diagonal change keeps the direction of the step (tools.cpp:642-686).
fn floor_change_facing(from: Cell, to: Cell) -> Option<MovementFacing> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    match dx.abs().cmp(&dy.abs()) {
        std::cmp::Ordering::Greater if dx > 0 => Some(MovementFacing::East),
        std::cmp::Ordering::Greater => Some(MovementFacing::West),
        std::cmp::Ordering::Less if dy > 0 => Some(MovementFacing::South),
        std::cmp::Ordering::Less => Some(MovementFacing::North),
        std::cmp::Ordering::Equal => None,
    }
}

fn resolve_landing_with_teleports(
    ground: impl Fn(Cell) -> Ground,
    landable: impl Fn(Cell) -> bool,
    origin: Cell,
    direction: CardinalStep,
    mask: &impl Fn(Cell) -> u8,
    teleport: impl Fn(TilePos) -> Option<TilePos>,
    owns_transition: &impl Fn(Cell) -> bool,
) -> Result<Landing, Refusal> {
    let (dx, dy) = direction.delta();
    let next = (origin.0 + dx, origin.1 + dy, origin.2);
    match ground(next) {
        Ground::Absent => Err(Refusal::Absent),
        Ground::Blocked if owns_transition(next) => Ok((next, false, None)),
        Ground::Blocked => Err(Refusal::Blocked),
        Ground::Walkable => follow(&ground, &landable, &teleport, next, mask, owns_transition),
    }
}

/// `internalMoveCreature`'s successive `queryDestination`, from the entered tile `next`.
fn follow(
    ground: &impl Fn(Cell) -> Ground,
    landable: &impl Fn(Cell) -> bool,
    teleport: &impl Fn(TilePos) -> Option<TilePos>,
    mut next: Cell,
    floor_mask: &impl Fn(Cell) -> u8,
    owns_transition: &impl Fn(Cell) -> bool,
) -> Result<Landing, Refusal> {
    let mut changed_floor = false;
    let mut turn = None;
    let land = |cell: Cell, changed_floor: bool, turn: Option<MovementFacing>| match ground(cell) {
        Ground::Walkable => {
            let target = teleported(
                ground,
                landable,
                &|at| teleport(at).filter(|_| !owns_transition(cell)),
                cell,
            );
            Ok((
                target,
                changed_floor || target != cell,
                turn.filter(|_| target == cell),
            ))
        }
        _ => Err(Refusal::Blocked),
    };
    for _ in 0..MAX_DESTINATIONS {
        let entered = ground(next);
        if entered == Ground::Blocked {
            // A callback may own a blocked tile below a hole, like Crystal's waterfall cliff.
            return owns_transition(next)
                .then_some((next, changed_floor, turn))
                .ok_or(Refusal::Blocked);
        }
        let mask = floor_mask(next);
        if mask != 0 && owns_transition(next) {
            return (entered == Ground::Walkable)
                .then_some((next, changed_floor, turn))
                .ok_or(Refusal::Blocked);
        }
        if mask == 0 {
            return land(next, changed_floor, turn);
        }
        let target = if mask & DOWN != 0 {
            let below = (next.0, next.1, next.2 + 1);
            let shifted = |dx: i32, dy: i32| (below.0 + dx, below.1 + dy, below.2);
            if floor_mask(shifted(0, -1)) & SOUTHALT != 0 {
                shifted(0, -2)
            } else if floor_mask(shifted(-1, 0)) & EASTALT != 0 {
                shifted(-2, 0)
            } else if ground(below) != Ground::Absent {
                let below_mask = floor_mask(below);
                let mut offset = (0, 0);
                for (flag, dx, dy) in [
                    (NORTH, 0, 1),
                    (SOUTH, 0, -1),
                    (SOUTHALT, 0, -2),
                    (EAST, -1, 0),
                    (EASTALT, -2, 0),
                    (WEST, 1, 0),
                ] {
                    if below_mask & flag != 0 {
                        offset = (offset.0 + dx, offset.1 + dy);
                    }
                }
                shifted(offset.0, offset.1)
            } else {
                return land(next, changed_floor, turn);
            }
        } else {
            let mut offset = (0, 0);
            for (flag, dx, dy) in [
                (NORTH, 0, -1),
                (SOUTH, 0, 1),
                (SOUTHALT, 0, 2),
                (EAST, 1, 0),
                (EASTALT, 2, 0),
                (WEST, -1, 0),
            ] {
                if mask & flag != 0 {
                    offset = (offset.0 + dx, offset.1 + dy);
                }
            }
            (next.0 + offset.0, next.1 + offset.1, next.2 - 1)
        };
        if ground(target) == Ground::Absent {
            return land(next, changed_floor, turn);
        }
        changed_floor |= target.2 != next.2;
        turn = floor_change_facing(next, target);
        next = target;
    }
    Err(Refusal::Chain)
}

/// The tile a player landing on `cell` ends on: the destination of its teleport when the bundle
/// has that tile, it can be entered and `landable` admits the actor there, otherwise `cell`.
fn teleported(
    ground: &impl Fn(Cell) -> Ground,
    landable: &impl Fn(Cell) -> bool,
    teleport: &impl Fn(TilePos) -> Option<TilePos>,
    cell: Cell,
) -> Cell {
    let Some(to) = pos(cell.0, cell.1, cell.2).and_then(teleport) else {
        return cell;
    };
    let target = (i32::from(to.x), i32::from(to.y), -i32::from(to.floor));
    if ground(target) == Ground::Walkable && landable(target) {
        target
    } else {
        cell
    }
}

/// Read-only authored arrival composition over the actual qualified Bundle.
/// This issues no movement proof and does not make the source Teleport walkable.
/// Activity return separately checks its current physical owner and dynamic doors.
/// The source `internalTeleport`/postAdd path reaches this same one-hop Teleport
/// resolution without inventing an adjacent step or synthetic ground facts.
pub fn resolve_teleport_arrival(
    cells: &NativeEntryMovementCells,
    cell: LogicalCell,
) -> Result<LogicalCell, MovementError> {
    table_of(cells).ok_or(MovementError::NotQualified)?;
    let from = pos(cell.x, cell.y, cell.z).ok_or(MovementError::NotQualified)?;
    if current_teleport(cells, from).is_none() {
        return Err(MovementError::NotQualified);
    }
    let ground = ground_of(cells);
    let known_landing = |(x, y, z)| {
        cells
            .spell_tiles()
            .lookup(cells.scope(), LogicalCell { x, y, z })
            .is_ok()
    };
    let origin = (cell.x, cell.y, cell.z);
    let (x, y, z) = teleported(
        &ground,
        &known_landing,
        &|at| current_teleport(cells, at),
        origin,
    );
    if (x, y, z) == origin {
        return Err(MovementError::NotQualified);
    }
    Ok(LogicalCell { x, y, z })
}

/// The floor table of the bundle `cells` run over; `None` on a fixture or source World.
pub fn table_of(cells: &NativeEntryMovementCells) -> Option<&FloorTable> {
    bundle_map(cells).map(|map| map.floors.as_ref())
}

fn bundle_map(cells: &NativeEntryMovementCells) -> Option<&super::boot::BundleMap> {
    match cells.index() {
        NativeMovementCollisionIndex::Bundle(index) => Some(index.map()),
        _ => None,
    }
}

/// The current authored destination, accounting for hidden and transformed sources.
pub fn current_teleport(cells: &NativeEntryMovementCells, at: TilePos) -> Option<TilePos> {
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return None;
    };
    let bundle = index.map();
    if let Some(destination) = bundle.facts.phase_teleport(at) {
        return destination;
    }
    bundle
        .floors
        .teleport_for_source(at, |ordinal| source_appearance(bundle, at, ordinal))
}

fn source_appearance(bundle: &super::boot::BundleMap, at: TilePos, ordinal: u8) -> Option<u16> {
    use crate::map::view::{MapFacts, placement_key};
    let key = placement_key(at, ordinal)?;
    if bundle.facts.base_hidden(key) {
        return None;
    }
    let tile = bundle.overlay.base().tile(at.x, at.y, at.floor)?;
    let (&id, _) = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))?;
    bundle
        .facts
        .base_entry(at, ordinal, id)
        .map(|facts| facts.appearance_id)
}

fn is_doomforge_portal(cells: &NativeEntryMovementCells, cell: Cell) -> bool {
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return false;
    };
    let map = index.map();
    // Crystal forge_teleport.lua returns a refused entrant to the source tile.
    // Keep the original position instead of committing movement onto the portal.
    pos(cell.0, cell.1, cell.2).is_some_and(|at| {
        map.floors.doomforge_portal(at).is_some_and(|ordinal| {
            source_appearance(map, at, ordinal) == Some(DOOMFORGE.appearance)
        })
    })
}

/// NEWHAVEN-TELEPORT-1 (WORLD-INTERACTION-0 §6.5): whether `cell` of the bundle `cells` run over
/// teleports. Monsters never enter such a tile; a fixture or source World has no teleports.
pub fn is_teleport(cells: &NativeEntryMovementCells, cell: LogicalCell) -> bool {
    let authored =
        pos(cell.x, cell.y, cell.z).is_some_and(|at| current_teleport(cells, at).is_some());
    authored
        || is_doomforge_portal(cells, (cell.x, cell.y, cell.z))
        || match cells.index() {
            NativeMovementCollisionIndex::Bundle(index) => pos(cell.x, cell.y, cell.z)
                .is_some_and(|at| index.map().facts.quest_portal_destination(at, 0).is_some()),
            _ => false,
        }
}

/// The landing rule's PZ part (WORLD-INTERACTION-0 §3.3, §6.6) over the bundle `cells`: an actor
/// under a PZ block lands only on a tile whose zone facts are known and not a protection zone.
///
/// It also reads the dynamic `closed` cells (a closed door): such a landing is refused like a
/// static block and the actor stays on the teleport (Codex 4255311243).
fn landable_of<'a>(
    cells: &'a NativeEntryMovementCells,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> impl Fn(Cell) -> bool + 'a {
    move |(x, y, z)| {
        let at = LogicalCell { x, y, z };
        !closed.blocks(at)
            && (!pz_blocked
                || cells
                    .spell_tiles()
                    .lookup(cells.scope(), at)
                    .is_ok_and(|tile| !tile.flags().protection_zone))
    }
}

/// What the bundle `cells` hold at `cell`.
fn ground_of(cells: &NativeEntryMovementCells) -> impl Fn(Cell) -> Ground + '_ {
    move |(x, y, z)| match cells.index().lookup(cells.scope(), LogicalCell { x, y, z }) {
        Ok(CollisionClass::Walkable) => Ground::Walkable,
        Ok(CollisionClass::Blocked) => Ground::Blocked,
        Err(_) => Ground::Absent,
    }
}

/// Forced platform movement permits stacked occupants, while retaining the
/// ordinary collision and protection-zone landing rules for every occupant.
pub fn quest_platform_landable(
    cells: &NativeEntryMovementCells,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &dyn CellBlocker,
    projected_walkable: bool,
) -> bool {
    let cell = (destination.x, destination.y, i32::from(destination.floor));
    projected_walkable
        && cells
            .index()
            .lookup(
                cells.scope(),
                LogicalCell {
                    x: cell.0,
                    y: cell.1,
                    z: cell.2,
                },
            )
            .is_ok()
        && landable_of(cells, pz_blocked, closed)(cell)
}

fn movement_error(refusal: Refusal) -> MovementError {
    match refusal {
        Refusal::Absent => MovementError::Cell(StaticCellEngineError::Absent),
        Refusal::Blocked => MovementError::Blocked,
        Refusal::Chain => MovementError::CapacityExceeded,
    }
}

/// A step of a bundle World proven against its actual collision and floor table. Private
/// construction consumes the actual cells, not a caller's target.
pub struct BundleStepProof<'a> {
    cells: &'a NativeEntryMovementCells,
    table: &'a FloorTable,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    direction: CardinalStep,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
    destination: MovementLocalPosition,
    starts_stairhop: bool,
    turn: Option<MovementFacing>,
}

/// Proves `actor`'s step `direction` from its current position over the bundle `cells`.
/// `pz_blocked` is the actor's current PZ block, which the teleport landing rule reads; `closed`
/// holds the dynamically closed cells (doors), where an actor does not land either.
#[allow(
    clippy::too_many_arguments,
    reason = "the proof binds every independently resolved fact explicitly"
)]
pub fn prepare_bundle_step<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    direction: CardinalStep,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> Result<BundleStepProof<'a>, MovementError> {
    let table = table_of(cells).ok_or(MovementError::NotQualified)?;
    qualify_origin(runtime, cells, actor, session, expected, Some(direction))?;
    let (destination, starts_stairhop, turn) = destination(
        runtime.arbaziloth_doomforge_open(),
        cells,
        table,
        expected.position(),
        direction,
        pz_blocked,
        closed,
    )?;
    let proof = BundleStepProof {
        cells,
        table,
        actor,
        session,
        expected,
        direction,
        pz_blocked,
        closed,
        destination,
        starts_stairhop,
        turn,
    };
    proof.validate(runtime)?;
    Ok(proof)
}

fn qualify_origin(
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    direction: Option<CardinalStep>,
) -> Result<(), MovementError> {
    qualify_origin_control(runtime, cells, actor, session, expected, direction, false)
}

/// `forced` is a source encounter ejection (Crystal teleports every player in the area): it
/// also moves a positioned player whose control was lost. The actor/session binding, scope,
/// snapshot and spell reservation checks stay.
fn qualify_origin_control(
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    direction: Option<CardinalStep>,
    forced: bool,
) -> Result<(), MovementError> {
    if runtime.actor_spell_reserved(actor)
        || cells.scope().world_id != runtime.binding().world_id()
        || cells.scope().generation_digest != runtime.content_pin().server_artifact_digest()
        || expected.context() != runtime.pinned_movement_context()
        || runtime
            .read_actor_position(actor)
            .map_err(MovementError::Actor)?
            != expected
        || !direction.map_or_else(
            || {
                runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| forced || facts.control_loss.is_none())
            },
            |direction| runtime.player_step_allowed(actor, session, direction.delta()),
        )
    {
        return Err(MovementError::NotQualified);
    }
    Ok(())
}

/// Whether a player's live prerequisites rule out an open door at the candidate cell.
pub fn player_door_entry_blocked(
    cells: &NativeEntryMovementCells,
    cell: LogicalCell,
    access: &dyn CellBlocker,
) -> bool {
    matches!(cells.index(), NativeMovementCollisionIndex::Bundle(index)
    if pos(cell.x, cell.y, cell.z).is_some_and(|tile| index.map().facts.blocks_player_entry(
        tile, |requirement| access.admits_door_entry(requirement),
    )))
}

/// Whether an ordinary route can enter this cell without changing floors.
pub fn is_level_route_cell(
    cells: &NativeEntryMovementCells,
    table: &FloorTable,
    cell: LogicalCell,
) -> bool {
    pos(cell.x, cell.y, cell.z).is_some()
        && live_floor_mask(cells, table, (cell.x, cell.y, cell.z)) == 0
}

/// The floor change of `cell` as it reads now: a projected source state, else the bundle's own.
fn live_floor_mask(cells: &NativeEntryMovementCells, table: &FloorTable, cell: Cell) -> u8 {
    if let NativeMovementCollisionIndex::Bundle(index) = cells.index()
        && let Some(at) = pos(cell.0, cell.1, cell.2)
        && let Some(mask) = index
            .map()
            .facts
            .projected_floor_mask(index.map().overlay.base(), at)
    {
        return mask;
    }
    table.mask(cell)
}

/// `inner` for a walk that may end on a base-blocked tile, to learn which one it reaches.
struct BlockedLanding<'a>(&'a dyn CellBlocker);

impl CellBlocker for BlockedLanding<'_> {
    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        self.0.permits_house_door(cell)
    }
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.0.blocks(cell)
    }
    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        self.0.releases_static_blocker(cell)
    }
    fn admits_door_entry(&self, requirement: super::door::DoorEntryRequirement) -> bool {
        self.0.admits_door_entry(requirement)
    }
    fn suppresses_native_teleport(&self, cell: LogicalCell) -> bool {
        self.0.suppresses_native_teleport(cell)
    }
    fn admits_blocked_native_transition(&self, _cell: LogicalCell) -> bool {
        true
    }
    fn owns_native_transition(&self, cell: LogicalCell) -> bool {
        self.0.owns_native_transition(cell)
    }
}

/// The base-blocked tile a step `direction` from `origin` meets, on the origin's floor or after
/// the floor changes of the entered tile. A step callback may own that tile; it proves nothing
/// by itself, [`prepare_bundle_step`] still asks `admits_blocked_native_transition`.
pub fn blocked_step_source(
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    origin: MovementLocalPosition,
    direction: CardinalStep,
    closed: &dyn CellBlocker,
) -> Option<MovementLocalPosition> {
    let (dx, dy) = direction.delta();
    let entered = MovementLocalPosition {
        x: origin.x.checked_add(dx)?,
        y: origin.y.checked_add(dy)?,
        floor: origin.floor,
    };
    let ground = ground_of(cells);
    let cell = |at: MovementLocalPosition| (at.x, at.y, i32::from(at.floor));
    match ground(cell(entered)) {
        Ground::Blocked => return Some(entered),
        Ground::Absent => return None,
        Ground::Walkable => {}
    }
    let table = table_of(cells)?;
    if live_floor_mask(cells, table, cell(entered)) == 0 {
        return None;
    }
    let (landing, ..) = destination(
        runtime.arbaziloth_doomforge_open(),
        cells,
        table,
        origin,
        direction,
        false,
        &BlockedLanding(closed),
    )
    .ok()?;
    (ground(cell(landing)) == Ground::Blocked).then_some(landing)
}

fn destination(
    doomforge_open: bool,
    cells: &NativeEntryMovementCells,
    table: &FloorTable,
    origin: MovementLocalPosition,
    direction: CardinalStep,
    pz_blocked: bool,
    closed: &dyn CellBlocker,
) -> Result<(MovementLocalPosition, bool, Option<MovementFacing>), MovementError> {
    // A closed door blocks the entered tile and every tile a floor change resolves onto
    // before any teleport on it applies (WORLD-INTERACTION-0 §6.6); `landable` guards the
    // teleport destination.
    let logical = |(x, y, z)| LogicalCell { x, y, z };
    let ground_at = ground_of(cells);
    let base_ground = |cell| match ground_at(cell) {
        Ground::Blocked if closed.releases_static_blocker(logical(cell)) => Ground::Walkable,
        ground => ground,
    };
    let entry_blocked = |cell| {
        let at = logical(cell);
        closed.blocks(at)
            || player_door_entry_blocked(cells, at, closed)
            || (!doomforge_open && is_doomforge_portal(cells, cell))
    };
    let ground = |cell| {
        if entry_blocked(cell) {
            Ground::Blocked
        } else {
            match base_ground(cell) {
                Ground::Blocked if closed.permits_house_door(logical(cell)) => Ground::Walkable,
                ground => ground,
            }
        }
    };
    let floor = height::entry_floor(cells, table, origin, direction, closed, pz_blocked, &ground);
    let ((x, y, z), starts_stairhop, turn) = resolve_landing_with_teleports(
        ground,
        landable_of(cells, pz_blocked, closed),
        (origin.x, origin.y, floor),
        direction,
        &|cell| live_floor_mask(cells, table, cell),
        |at| {
            let cell = LogicalCell {
                x: i32::from(at.x),
                y: i32::from(at.y),
                z: -i32::from(at.floor),
            };
            if closed.suppresses_native_teleport(cell) {
                return None;
            }
            if doomforge_open
                && is_doomforge_portal(
                    cells,
                    (i32::from(at.x), i32::from(at.y), -i32::from(at.floor)),
                )
            {
                let (x, y, floor) = DOOMFORGE.destination;
                Some(TilePos { x, y, floor })
            } else {
                current_teleport(cells, at)
            }
        },
        &|cell| match base_ground(cell) {
            Ground::Blocked => {
                !entry_blocked(cell) && closed.admits_blocked_native_transition(logical(cell))
            }
            Ground::Walkable => {
                !entry_blocked(cell) && closed.owns_native_transition(logical(cell))
            }
            Ground::Absent => false,
        },
    )
    .map_err(movement_error)?;
    Ok((
        MovementLocalPosition {
            x,
            y,
            floor: i16::try_from(z).map_err(|_| MovementError::CoordinateOverflow)?,
        },
        starts_stairhop,
        turn,
    ))
}

impl crate::movement::speed::GroundSpeedSource for BundleStepProof<'_> {
    fn ground_speed(&self, cell: LogicalCell) -> u16 {
        use crate::movement::speed::GroundSpeedSource;
        bundle_map(self.cells).map_or(0, |map| GroundSpeedSource::ground_speed(map, cell))
    }
}

impl BundleStepProof<'_> {
    /// Canary pacifies after any intermediate floor change or successful teleport.
    pub const fn starts_stairhop(&self) -> bool {
        self.starts_stairhop
    }

    pub const fn destination(&self) -> MovementLocalPosition {
        self.destination
    }

    fn validate(&self, runtime: &ChannelRuntimeV1) -> Result<(), MovementError> {
        qualify_origin(
            runtime,
            self.cells,
            self.actor,
            self.session,
            self.expected,
            Some(self.direction),
        )?;
        let observed = destination(
            runtime.arbaziloth_doomforge_open(),
            self.cells,
            self.table,
            self.expected.position(),
            self.direction,
            self.pz_blocked,
            self.closed,
        )?;
        if observed != (self.destination, self.starts_stairhop, self.turn) {
            return Err(MovementError::SnapshotMismatch);
        }
        let origin = self.expected.position();
        let (dx, dy) = self.direction.delta();
        if Some(self.destination.x) == origin.x.checked_add(dx)
            && Some(self.destination.y) == origin.y.checked_add(dy)
            && self.destination.floor == origin.floor
        {
            let ordinary = !self.starts_stairhop
                && !runtime.forced_player_step_current(self.actor, self.session);
            let in_protection_zone = matches!(self.cells.index(), NativeMovementCollisionIndex::Bundle(index)
                if pos(self.destination.x, self.destination.y, i32::from(self.destination.floor))
                    .and_then(|tile| index.map().zone_flags(tile))
                    .is_some_and(|(_, protection_zone)| protection_zone));
            if runtime
                .player_step_occupied(self.actor, self.destination, |occupant, session| {
                    ordinary
                        && (in_protection_zone
                            || session.is_some_and(|session| {
                                self.closed.permits_party_walkthrough(
                                    runtime,
                                    (self.actor, self.session),
                                    (occupant, session),
                                )
                            }))
                })
                .map_err(MovementError::Actor)?
            {
                return Err(MovementError::Blocked);
            }
        }
        Ok(())
    }
}

impl crate::foundation::source_step_seal::Sealed for BundleStepProof<'_> {}
impl crate::foundation::SourceStepCommitProof for BundleStepProof<'_> {
    fn validate_current(&self, runtime: &ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.validate(runtime).map_err(|error| match error {
            MovementError::Actor(error) => error,
            MovementError::SnapshotMismatch => CarrierError::PositionSnapshotMismatch,
            MovementError::ContextMismatch => CarrierError::PositionContextMismatch,
            _ => CarrierError::PlanConflict,
        })
    }

    fn parts(
        &self,
    ) -> (
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
        MovementFacing,
    ) {
        let facing = self.turn.unwrap_or(self.direction.facing());
        (self.actor, self.expected, self.destination, facing)
    }
}

impl CellBlocker for crate::map::door::DoorBook {
    fn blocks(&self, cell: LogicalCell) -> bool {
        pos(cell.x, cell.y, cell.z).is_some_and(|tile| self.blocks(tile))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic)]
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn activity_region_preserves_teleport_source_transform_fence() {
        let from = TilePos {
            x: 33430,
            y: 31537,
            floor: -11,
        };
        let to = TilePos {
            x: 33457,
            y: 31531,
            floor: -11,
        };
        let outgoing = TilePos { x: 33431, ..from };
        let outside = TilePos { x: 33470, ..to };
        let orphan = TilePos { x: 33432, ..from };
        let mut table = FloorTable::default();
        table.add_teleport(from, to);
        table.bind_teleport_source(from, 1, 1949);
        table.add_teleport(outgoing, outside);
        table.bind_teleport_source(outgoing, 2, 1949);
        table.add_teleport(outside, to);
        table.bind_teleport_source(outside, 3, 1949);
        table.bind_teleport_source(orphan, 4, 1949);
        let room = table.activity_region([33420, 31520, 33460, 31560, 11, 11]);
        assert_eq!(room.teleport_count(), 1);
        assert_eq!(room.teleport_sources.len(), 1);
        assert_eq!(
            room.teleport_for_source(from, |ordinal| {
                assert_eq!(ordinal, 1);
                Some(1949)
            }),
            Some(to)
        );
        assert_eq!(room.teleport_for_source(from, |_| Some(1950)), None);
        assert_eq!(room.teleport_for_source(from, |_| None), None);
        assert_eq!(room.teleport(outgoing), None);
        assert_eq!(room.teleport(outside), None);
        assert!(!room.teleport_sources.contains_key(&orphan));
    }

    #[test]
    fn worldchg_native_teleport_tracks_exact_source_transform_and_restore() {
        let from = TilePos {
            x: 33430,
            y: 31537,
            floor: -11,
        };
        let to = TilePos {
            x: 33457,
            y: 31531,
            floor: -11,
        };
        let mut table = FloorTable::default();
        table.add_teleport(from, to);
        table.bind_teleport_source(from, 1, 1949);
        let resolve = |source| {
            table.teleport_for_source(from, |ordinal| {
                assert_eq!(
                    ordinal, 1,
                    "only the original native source may authorize teleport"
                );
                source
            })
        };
        assert_eq!(
            resolve(Some(1949)),
            Some(to),
            "ordinary closed-source travel survives"
        );
        assert_eq!(
            resolve(Some(22761)),
            None,
            "open encounter delegates to current-world callback"
        );
        assert_eq!(
            resolve(None),
            None,
            "hidden or removed native source grants no teleport"
        );
        assert_eq!(
            resolve(Some(1949)),
            Some(to),
            "closing restores original destination"
        );
        let unbound = TilePos {
            x: 1,
            y: 1,
            floor: -7,
        };
        table.add_teleport(unbound, to);
        assert_eq!(table.teleport_for_source(unbound, |_| None), Some(to));
    }

    #[test]
    fn doomforge_requires_an_encounter_portal_instead_of_raw_map_travel() {
        let entrance = TilePos {
            x: 34041,
            y: 32330,
            floor: -14,
        };
        let forge = TilePos {
            x: 34062,
            y: 32334,
            floor: -14,
        };
        let mut table = FloorTable::default();
        table.add_teleport(entrance, forge);
        table.bind_teleport_source(entrance, 1, 37000);
        assert_eq!(table.teleport_for_source(entrance, |_| Some(37000)), None);

        let mut retargeted = FloorTable::default();
        retargeted.add_teleport(entrance, TilePos { y: 32335, ..forge });
        retargeted.bind_teleport_source(entrance, 1, 37000);
        assert_eq!(
            retargeted.teleport_for_source(entrance, |_| Some(37000)),
            None
        );

        let other = TilePos {
            x: 34040,
            ..entrance
        };
        table.add_teleport(other, forge);
        table.bind_teleport_source(other, 1, 37000);
        assert_eq!(
            table.teleport_for_source(other, |_| Some(37000)),
            Some(forge)
        );
    }

    /// A flat world of walkable cells `0..=9` square on `z` in `zs`, minus `blocked`.
    fn world(zs: &[i32], blocked: &[Cell]) -> impl Fn(Cell) -> Ground {
        let zs = zs.to_vec();
        let blocked: BTreeSet<Cell> = blocked.iter().copied().collect();
        move |cell| {
            let (x, y, z) = cell;
            if !(0..10).contains(&x) || !(0..10).contains(&y) || !zs.contains(&z) {
                Ground::Absent
            } else if blocked.contains(&cell) {
                Ground::Blocked
            } else {
                Ground::Walkable
            }
        }
    }

    fn table(tiles: &[(Cell, u8)]) -> FloorTable {
        let mut table = FloorTable::default();
        for ((x, y, z), mask) in tiles {
            table.add(pos(*x, *y, *z).expect("in range"), *mask);
        }
        table
    }

    #[test]
    fn plain_step_stays_on_the_floor() {
        let t = FloorTable::default();
        assert_eq!(
            resolve(&t, world(&[7], &[]), (3, 3, 7), CardinalStep::East),
            Ok((4, 3, 7))
        );
    }

    #[test]
    fn stairs_up_move_one_step_and_one_floor_up() {
        // z 8 -> z 7; the north stair at (3, 3, 8) leads to (3, 2, 7).
        let t = table(&[((3, 3, 8), NORTH)]);
        assert_eq!(
            resolve(&t, world(&[7, 8], &[]), (3, 4, 8), CardinalStep::North),
            Ok((3, 2, 7))
        );
        // Each flag from a stair at (4, 4, 8), entered by the step named.
        for (flag, from, step, to) in [
            (SOUTH, (5, 4, 8), CardinalStep::West, (4, 5, 7)),
            (EAST, (4, 3, 8), CardinalStep::South, (5, 4, 7)),
            (WEST, (3, 4, 8), CardinalStep::East, (3, 4, 7)),
            (SOUTHALT, (5, 4, 8), CardinalStep::West, (4, 6, 7)),
            (EASTALT, (4, 5, 8), CardinalStep::North, (6, 4, 7)),
        ] {
            let t = table(&[((4, 4, 8), flag)]);
            assert_eq!(
                resolve(&t, world(&[7, 8], &[]), from, step),
                Ok(to),
                "flag {flag}"
            );
        }
    }

    #[test]
    fn hole_drops_one_floor_in_place() {
        let t = table(&[((3, 3, 7), DOWN)]);
        assert_eq!(
            resolve(&t, world(&[7, 8], &[]), (2, 3, 7), CardinalStep::East),
            Ok((3, 3, 8))
        );
    }

    #[test]
    fn hole_follows_the_flags_of_the_tile_below_and_the_alt_neighbours() {
        let w = world(&[7, 8], &[]);
        let t = table(&[((3, 3, 7), DOWN), ((3, 3, 8), NORTH)]);
        assert_eq!(
            resolve(&t, &w, (2, 3, 7), CardinalStep::East),
            Ok((3, 4, 8))
        );
        let t = table(&[((3, 3, 7), DOWN), ((3, 2, 8), SOUTHALT)]);
        assert_eq!(
            resolve(&t, &w, (2, 3, 7), CardinalStep::East),
            Ok((3, 1, 8))
        );
        let t = table(&[((3, 3, 7), DOWN), ((2, 3, 8), EASTALT)]);
        assert_eq!(
            resolve(&t, &w, (2, 3, 7), CardinalStep::East),
            Ok((1, 3, 8))
        );
    }

    #[test]
    fn missing_target_leaves_the_player_on_the_entered_tile() {
        let t = table(&[((3, 3, 7), DOWN)]);
        assert_eq!(
            resolve(&t, world(&[7], &[]), (2, 3, 7), CardinalStep::East),
            Ok((3, 3, 7))
        );
        let t = table(&[((3, 3, 7), NORTH)]);
        assert_eq!(
            resolve(&t, world(&[7], &[]), (3, 4, 7), CardinalStep::North),
            Ok((3, 3, 7))
        );
        // Up from z 0 and down from z 15 leave the map.
        let t = table(&[((3, 3, 0), NORTH), ((3, 3, 15), DOWN)]);
        assert_eq!(
            resolve(&t, world(&[0, 15], &[]), (3, 4, 0), CardinalStep::North),
            Ok((3, 3, 0))
        );
        assert_eq!(
            resolve(&t, world(&[0, 15], &[]), (2, 3, 15), CardinalStep::East),
            Ok((3, 3, 15))
        );
    }

    #[test]
    fn blocked_or_absent_step_target_and_blocked_landing_refuse() {
        let t = table(&[((3, 3, 8), NORTH)]);
        assert_eq!(
            resolve(&t, world(&[8], &[(4, 3, 8)]), (3, 3, 8), CardinalStep::East),
            Err(Refusal::Blocked)
        );
        assert_eq!(
            resolve(&t, world(&[8], &[]), (0, 0, 8), CardinalStep::North),
            Err(Refusal::Absent)
        );
        assert_eq!(
            resolve(
                &t,
                world(&[7, 8], &[(3, 2, 7)]),
                (3, 4, 8),
                CardinalStep::North
            ),
            Err(Refusal::Blocked)
        );
    }

    fn with_teleport(mut table: FloorTable, from: Cell, to: Cell) -> FloorTable {
        table.add_teleport(
            pos(from.0, from.1, from.2).expect("in range"),
            pos(to.0, to.1, to.2).expect("in range"),
        );
        table
    }

    #[test]
    fn a_step_onto_a_teleport_lands_on_its_destination() {
        // NEWHAVEN-TELEPORT-1: the forcefield shape, a teleport a few tiles east on one floor.
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (8, 4, 7));
        assert_eq!(t.teleport_count(), 1);
        assert_eq!(t.count(), 0);
        assert_eq!(
            resolve(&t, world(&[7], &[]), (2, 3, 7), CardinalStep::East),
            Ok((8, 4, 7))
        );
        // Another floor; the first teleport of a tile decides.
        let mut t = with_teleport(FloorTable::default(), (3, 3, 7), (5, 5, 8));
        t.add_teleport(
            pos(3, 3, 7).expect("in range"),
            pos(1, 1, 7).expect("in range"),
        );
        assert_eq!(
            resolve(&t, world(&[7, 8], &[]), (3, 4, 7), CardinalStep::North),
            Ok((5, 5, 8))
        );
        // A floor change landing on a teleport follows it.
        let t = with_teleport(table(&[((3, 3, 7), DOWN)]), (3, 3, 8), (6, 6, 8));
        assert_eq!(
            resolve(&t, world(&[7, 8], &[]), (2, 3, 7), CardinalStep::East),
            Ok((6, 6, 8))
        );
        // One hop: the destination's own teleport and floor change are not followed.
        let t = with_teleport(
            with_teleport(table(&[((6, 6, 8), NORTH)]), (3, 3, 8), (6, 6, 8)),
            (6, 6, 8),
            (1, 1, 8),
        );
        assert_eq!(
            resolve(&t, world(&[7, 8], &[]), (2, 3, 8), CardinalStep::East),
            Ok((6, 6, 8))
        );
    }

    #[test]
    fn callback_owned_step_admits_only_its_blocked_source() {
        let origin = (3, 3, 7);
        let source = (4, 3, 7);
        let table = FloorTable::default();
        for (direction, expected) in [
            (CardinalStep::West, Err(Refusal::Blocked)),
            (CardinalStep::East, Ok((source, false))),
        ] {
            assert_eq!(
                resolve_landing_with_exhaust(
                    &table,
                    |_| Ground::Blocked,
                    |_| true,
                    origin,
                    direction,
                    &|cell| table.mask(cell),
                    &|cell| cell == source,
                ),
                expected
            );
        }
    }

    #[test]
    fn a_fall_onto_a_blocked_tile_ends_there_only_for_its_callback() {
        // Like Crystal's waterfall: a hole drops onto the blocked cliff tile below it.
        let origin = (3, 3, 4);
        let cliff = (4, 3, 5);
        let table = table(&[((4, 3, 4), DOWN)]);
        for (owned, expected) in [
            (Some(cliff), Ok((cliff, true))),
            (Some((4, 4, 5)), Err(Refusal::Blocked)),
            (None, Err(Refusal::Blocked)),
        ] {
            assert_eq!(
                resolve_landing_with_exhaust(
                    &table,
                    world(&[4, 5], &[cliff]),
                    |_| true,
                    origin,
                    CardinalStep::East,
                    &|cell| table.mask(cell),
                    &|cell| Some(cell) == owned,
                ),
                expected
            );
        }
    }

    #[test]
    fn callback_owned_step_stops_before_cellar_floor_change() {
        let origin = (32035, 32277, 6);
        let cellar = (32036, 32277, 6);
        let table = table(&[(
            cellar,
            palette_mask(Family::Item, "oteryn:item.tibia.i7767"),
        )]);
        assert_eq!(
            resolve_landing_with_exhaust(
                &table,
                |cell| {
                    if [origin, cellar, (32036, 32277, 7)].contains(&cell) {
                        Ground::Walkable
                    } else {
                        Ground::Absent
                    }
                },
                |_| true,
                origin,
                CardinalStep::East,
                &|cell| table.mask(cell),
                &|cell| cell == cellar,
            ),
            Ok((cellar, false))
        );
    }

    #[test]
    fn a_blocked_or_absent_teleport_destination_leaves_the_player_on_the_teleport() {
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (8, 4, 7));
        assert_eq!(
            resolve(&t, world(&[7], &[(8, 4, 7)]), (2, 3, 7), CardinalStep::East),
            Ok((3, 3, 7))
        );
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (12, 4, 7));
        assert_eq!(
            resolve(&t, world(&[7], &[]), (2, 3, 7), CardinalStep::East),
            Ok((3, 3, 7))
        );
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (3, 3, 9));
        assert_eq!(
            resolve(&t, world(&[7], &[]), (2, 3, 7), CardinalStep::East),
            Ok((3, 3, 7))
        );
        // A teleport tile that cannot be entered refuses the step, like any other.
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (8, 4, 7));
        assert_eq!(
            resolve(&t, world(&[7], &[(3, 3, 7)]), (2, 3, 7), CardinalStep::East),
            Err(Refusal::Blocked)
        );
    }

    #[test]
    fn a_pz_blocked_actor_stays_on_a_teleport_to_a_protection_zone() {
        // WORLD-INTERACTION-0 §3.3, §6.6: the landing refuses a PZ destination to an actor under a
        // PZ block; the actor stays on the teleport tile.
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (8, 4, 7));
        let outside_pz = |cell: Cell| cell != (8, 4, 7);
        assert_eq!(
            resolve_landing(
                &t,
                world(&[7], &[]),
                outside_pz,
                (2, 3, 7),
                CardinalStep::East
            ),
            Ok((3, 3, 7))
        );
        // Without a block the same teleport lands on its destination.
        assert_eq!(
            resolve_landing(
                &t,
                world(&[7], &[]),
                |_| true,
                (2, 3, 7),
                CardinalStep::East
            ),
            Ok((8, 4, 7))
        );
        // A destination outside the zone still admits a blocked actor.
        let t = with_teleport(FloorTable::default(), (3, 3, 7), (6, 4, 7));
        assert_eq!(
            resolve_landing(
                &t,
                world(&[7], &[]),
                outside_pz,
                (2, 3, 7),
                CardinalStep::East
            ),
            Ok((6, 4, 7))
        );
    }

    #[test]
    fn successive_floor_changes_follow_and_a_cycle_is_bounded() {
        // Two stacked stairs climb two floors.
        let t = table(&[((3, 3, 9), NORTH), ((3, 2, 8), NORTH)]);
        assert_eq!(
            resolve(&t, world(&[7, 8, 9], &[]), (3, 4, 9), CardinalStep::North),
            Ok((3, 1, 7))
        );
        // A stair up onto a hole whose floor below leads back to the stair never ends.
        let looped = table(&[((3, 3, 8), NORTH), ((3, 2, 7), DOWN), ((3, 2, 8), NORTH)]);
        let w = world(&[7, 8], &[]);
        assert_eq!(
            resolve(&looped, &w, (3, 4, 8), CardinalStep::North),
            Err(Refusal::Chain)
        );
        assert_eq!(looped.validate(&w), Err(pos(3, 2, 7).expect("pos")));
    }

    #[test]
    fn the_last_floor_change_turns_the_creature() {
        let turn = |table: &FloorTable, origin, direction| {
            resolve_landing_with_teleports(
                world(&[7, 8, 9], &[]),
                |_| true,
                origin,
                direction,
                &|cell| table.mask(cell),
                |at| table.teleport(at),
                &|_| false,
            )
            .map(|(_, _, turn)| turn)
        };
        // A north stair entered from the side turns the creature north, and back south below it.
        let up = table(&[((3, 3, 8), NORTH)]);
        assert_eq!(
            turn(&up, (4, 3, 8), CardinalStep::West),
            Ok(Some(MovementFacing::North))
        );
        let down = table(&[((3, 3, 8), NORTH), ((3, 3, 7), DOWN)]);
        assert_eq!(
            turn(&down, (4, 3, 7), CardinalStep::West),
            Ok(Some(MovementFacing::South))
        );
        // The longer axis decides, and an exact diagonal keeps the step's direction.
        let long = table(&[((3, 3, 8), EASTALT | NORTH)]);
        assert_eq!(
            turn(&long, (3, 4, 8), CardinalStep::North),
            Ok(Some(MovementFacing::East))
        );
        let corner = table(&[((3, 3, 8), EAST | NORTH)]);
        assert_eq!(turn(&corner, (4, 3, 8), CardinalStep::West), Ok(None));
        // A level step and a straight fall keep the step's direction.
        assert_eq!(turn(&up, (6, 6, 8), CardinalStep::West), Ok(None));
        let hole = table(&[((3, 3, 7), DOWN)]);
        assert_eq!(turn(&hole, (4, 3, 7), CardinalStep::West), Ok(None));
    }

    #[test]
    fn validate_accepts_ordinary_data() {
        let t = table(&[((3, 3, 7), DOWN), ((5, 5, 8), NORTH)]);
        assert_eq!(t.validate(world(&[7, 8], &[])), Ok(()));
        assert_eq!(FloorTable::default().validate(world(&[7], &[])), Ok(()));
    }

    #[test]
    fn palette_keys_resolve_against_the_catalogue() {
        assert_eq!(
            palette_mask(Family::Terrain, "oteryn:terrain.tibia.i293"),
            DOWN
        );
        assert_eq!(
            palette_mask(Family::Item, "oteryn:item.tibia.i855"),
            SOUTHALT
        );
        assert_eq!(palette_mask(Family::Item, "oteryn:item.tibia.i868"), DOWN);
        assert_eq!(
            palette_mask(Family::Item, "donor:crystalserver@r1:item/868"),
            DOWN
        );
        // An Item key that routes to a Terrain record (the hole i293) still carries its fact.
        assert_eq!(palette_mask(Family::Item, "oteryn:item.tibia.i293"), DOWN);
        // The two families keep separate tables; a plain, UNKNOWN or foreign key is no change.
        assert_eq!(palette_mask(Family::Item, "oteryn:item.tibia.i100"), 0);
        assert_eq!(palette_mask(Family::Item, "item:box"), 0);
        assert_eq!(palette_mask(Family::Terrain, "terrain:grass"), 0);
    }

    /// The generated table equals the JSON catalogue it was generated from.
    #[test]
    fn catalogue_matches_content() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|root| root.join("workspace-boundaries.toml").is_file())
            .expect("workspace root")
            .join("content/world");
        for (dir, generated) in [("objects", OBJECT), ("terrain", TERRAIN)] {
            let mut found = Vec::new();
            let mut files: Vec<_> = std::fs::read_dir(root.join(dir))
                .expect("catalogue dir")
                .map(|entry| entry.expect("entry").path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(dir) && name.ends_with(".json"))
                })
                .collect();
            files.sort();
            assert!(!files.is_empty(), "{dir}");
            for file in files {
                let value: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(file).expect("read")).expect("json");
                for record in value["records"].as_array().expect("records") {
                    let fact = &record["floor_change"];
                    if fact["state"] != "KNOWN" {
                        continue;
                    }
                    let key = record["identity"]["key"].as_str().expect("key");
                    let id: u16 = key
                        .rsplit_once(".i")
                        .expect("id")
                        .1
                        .parse()
                        .expect("numeric id");
                    let bit = match fact["value"].as_str().expect("value") {
                        "down" => DOWN,
                        "north" => NORTH,
                        "south" => SOUTH,
                        "east" => EAST,
                        "west" => WEST,
                        "southalt" => SOUTHALT,
                        "eastalt" => EASTALT,
                        other => panic!("floor_change {other}"),
                    };
                    found.push((id, bit));
                }
            }
            found.sort_unstable();
            assert_eq!(
                found.as_slice(),
                generated,
                "{dir} drifted from the JSON catalogue"
            );
        }
    }
}

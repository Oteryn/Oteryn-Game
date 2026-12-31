//! MAP-CUTOVER-1b: the production [`MapFacts`] of a bundle World (MAP track packets §2.4).
//!
//! [`BundleFacts`] is built once at boot from the bundle and the served item definitions;
//! only its Channel-local door and furniture states change afterwards:
//!
//! - **References.** A Terrain entry is `terrain_definition_ref` 1 + its palette `id`. An Item
//!   entry is `item_definition_ref` 1 + its palette `id`, which must equal the §1.6 index entry
//!   of its key; a key the index lacks or places elsewhere refuses the boot.
//! - **Definitions.** Appearance comes from the palette key ([`view::appearance_id`]);
//!   `blocks_projectile` and pickup eligibility come from the served item definition.
//! - **Placements.** A top-level entry with an action, unique, door, depot, teleport, text or
//!   description attribute, a dropped teleport or an exact native reward fixture is bound.
//!   `count` is its stack count in
//!   `1..=100`, else 1, and `sub_type` its charges, else 0. A placement whose compact id names both
//!   an Item and a Terrain record keeps its palette index, because the base keeps the id alone.
//! - **Pickup.** The original attributes and exact pickup-wrapper decision are retained
//!   separately. The exact Parchment Room seal is movable with its inscription intact.
//! - **Overlay.** The Channel overlay stays empty until MAP-CUTOVER-1c, so no added entry has
//!   facts.
//! - **Doors (MAP-DOOR-1).** A plain door placement shows the open item's facts while open;
//!   its transition count is its object revision.
//! - **Rotation (PARITY-ITEM-TRANSFORMS-1).** Unbound, fixed furniture keeps its replacement
//!   facts and revision in the same per-Channel fact overlay. Snapshots pin both together.
//!   House tiles and durable/pickupable items are refused; restart restores base orientations.

oteryn_gameplay_world_change::content_constants! {
    "../../../../../content/movement/terrain-actions.json",
    cask_action: u16,
    opened_cask: u16,
    cask: u16,
    silver_key: u16,
}
const SILVER_KEY: u16 = FACTS.silver_key;
const CASK_ACTION: u16 = FACTS.cask_action;
const OPENED_CASK: u16 = FACTS.opened_cask;
const CASK: u16 = FACTS.cask;

mod journal;

use super::door::{self, DoorBook, DoorStates, PaletteDoor};
use super::floor::palette_mask;
use super::floor_catalogue::WALKABLE_TRAVERSAL_FIXTURES;
use super::overlay::{AddedItem, EntryId, TilePos, pickup};
use super::view::{self, EntryFacts, MapFacts, placement_key};
use super::{LoadError, TileView, palette_appearance};
use oteryn_gameplay_content::content::world_reward_claims::{
    BoundCell, is_fixed_native_reward_fixture,
};
use oteryn_protocol_oteryn::world_map::{
    MAX_BASE_ORDINAL, MapDefinition, VIEW_HEIGHT, VIEW_WIDTH, floors_in_view,
};
use oteryn_world_bundle::bundle::{Family, Manifest, PaletteEntry, Sector, TerrainKind};
use oteryn_world_bundle::sector::Attrs;
mod source_bindings;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod seal_paint_tests;
mod source_container_capacity;
pub use source_container_capacity::captured_source_capacity;
mod source_containers;
pub use source_containers::CapturedMapItem;

mod creature_race;
mod creature_visuals;
mod feroxa_map_phases;
mod flat_ground_push;
pub use creature_race::CreatureRace;
pub use creature_visuals::{CreatureMeleeDamage, CreatureVisualCue, CreatureVisualKind};
mod quest_callbacks;
mod world_change_phases;
pub use feroxa_map_phases::{FeroxaPhaseTile, prepare_feroxa_phase};
use quest_callbacks::CallbackStates;
pub use quest_callbacks::{
    ArenaPillarProjection, CapturedMovementItem, ElementalArrivalReservation, PreparedSceneClose,
    PreparedTimedPlacement, PreparedTimedScene, QuestCallbackProjection, QuestMapItemMove,
    QuestPortalStep, QuestSceneMutation, QuestTimedPassage, RafzaneElevator,
    SourceBossLeverProjection, TemporaryQuestPortal, TimedSwapOwner, TimedSwapTile, cake_bridge,
};

type RotationStates = BTreeMap<u64, (u64, EntryFacts)>;

/// A source movement talk line, retained for the shared presentation publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementSpeech {
    pub speaker: crate::foundation::ExactActorRef,
    pub position: TilePos,
    pub talk_type: u8,
    pub text: String,
    /// Captured before a source callback retires its speaking creature.
    pub captured_name: Option<oteryn_protocol_oteryn::entity_names::EntityDisplayName>,
}
impl MovementSpeech {
    pub fn capture_monster(
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        talk_type: u8,
        text: &str,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        if !runtime.contains_live_creature(actor)
            || !matches!(talk_type, 36 | 37)
            || text.is_empty()
            || text.len() > oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES
        {
            return None;
        }
        let snapshot = runtime.read_actor_position(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context() {
            return None;
        }
        let position = snapshot.position();
        let creature = runtime.companion_snapshot(actor).ok()?;
        let captured_name = oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(
            &creature.state.policy.display_name,
        )
        .ok()?;
        Some(Self {
            speaker: actor,
            position: TilePos {
                x: u16::try_from(position.x).ok()?,
                y: u16::try_from(position.y).ok()?,
                floor: i8::try_from(position.floor).ok()?.checked_neg()?,
            },
            talk_type,
            text: text.to_owned(),
            captured_name: Some(captured_name),
        })
    }
}

/// One committed monster step, recorded for the dispatch trap owner (Crystal trap.lua:23-66).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterStep {
    pub actor: crate::foundation::ExactActorRef,
    pub from: crate::foundation::MovementLocalPosition,
    pub to: crate::foundation::MovementLocalPosition,
}

/// The served definition of the Item a palette key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemDefinition {
    /// The §1.6 index entry of the key: 1 + its Item compact id in the active generation.
    pub reference: NonZeroU32,
    /// `block_solid`; `None` when the definition does not say, which blocks.
    pub solid: Option<bool>,
    pub blocks_projectile: bool,
    pub pickupable: bool,
    /// The content profile's `item_type` is `Door` (MAP-DOOR-1): the only thing that makes an
    /// Item a door, whatever its appearance id.
    pub door: bool,
}

/// Why the bundle's palette cannot be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactsRefusal {
    Load(LoadError),
    /// A palette Item key that the §1.6 index lacks or places at another `id`.
    ItemReference,
}

impl From<LoadError> for FactsRefusal {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

/// The facts of one palette entry, and whether an Item entry is solid.
#[derive(Debug, Clone, Copy)]
struct PaletteFacts {
    static_surface: bool,
    family: Family,
    id: u32,
    facts: EntryFacts,
    ground_speed: Option<u16>,
    solid: bool,
    door: PaletteDoor,
    door_predicates: DoorPredicates,
}

/// Registry-derived properties of an appearance. The placement still supplies its action.
#[derive(Debug, Clone, Copy, Default)]
struct DoorPredicates {
    level: bool,
    quest: bool,
    authored_open: bool,
}

/// The per-placement facts that differ from the palette entry's.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Placement {
    palette: u32,
    bound: bool,
    fixed_reward: bool,
    dropped: bool,
    count: u8,
    sub_type: u16,
    // MAP-PICKUP-1: preserve the original attributes separately from the wire normalization.
    attrs: Attrs,
    pickup: Result<u32, pickup::Ineligible>,
}

#[derive(Clone, Copy, Debug)]
struct PlacedDoorEntry {
    key: u64,
    tracked: bool,
    requirement: door::DoorEntryRequirement,
}

/// The production map facts of one bundle World.
#[derive(Debug, Default)]
pub struct BundleFacts {
    daily_variant_passages: BTreeSet<(u16, u16, i8)>,
    // The large facts that boot settles are shared by every Channel and copy of this map.
    palette: Arc<Vec<PaletteFacts>>,
    /// Movement targets may be unplaced; these are resolved by the same served Item index.
    movement_definitions: BTreeMap<u16, EntryFacts>,
    /// Blocking facts retained from the same native owner as unplaced states.
    movement_solidities: BTreeMap<u16, bool>,
    movement_blocks: BTreeMap<u16, bool>,
    /// `(compact id, palette index)` ascending by id, for the ids only one palette entry has.
    ids: Vec<(u32, u32)>,
    /// `(placement key, placement)` ascending by key.
    placements: Arc<Vec<(u64, Placement)>>,
    depot_towns: BTreeSet<u16>,
    map_source_items: Arc<BTreeMap<u64, CapturedMapItem>>,
    map_source_children: Arc<BTreeMap<u64, Vec<u64>>>,
    unsupported_source_containers: BTreeSet<u64>,
    /// Ascending `(tile, source House id)`, retained from the bundle's tile fact.
    houses: Arc<Vec<(TilePos, u32)>>,
    house_doors: Vec<(TilePos, u32, u8, Option<u64>)>,
    doors: DoorBook,
    door_entry: BTreeMap<TilePos, Vec<PlacedDoorEntry>>,
    /// Scope-ephemeral fact overrides, like doors; never an ItemInstance owner.
    rotations: Mutex<Arc<RotationStates>>,
    callbacks: Arc<Mutex<Arc<CallbackStates>>>,
    monster_steps: Mutex<VecDeque<MonsterStep>>,
}

const AMBIGUOUS: u32 = u32::MAX;

impl BundleFacts {
    pub fn daily_variant_passage(&self, position: (u16, u16, i8)) -> bool {
        self.daily_variant_passages.contains(&position)
    }
    pub(super) fn set_daily_variant_passages(
        &mut self,
        positions: impl Iterator<Item = (u16, u16, i8)>,
    ) {
        self.daily_variant_passages.extend(positions);
    }
    /// The same settled facts for another Channel, with doors and every other changing fact as
    /// they were when the bundle was booted.
    pub(super) fn for_channel(&self) -> Self {
        Self {
            palette: self.palette.clone(),
            movement_definitions: self.movement_definitions.clone(),
            movement_solidities: self.movement_solidities.clone(),
            movement_blocks: self.movement_blocks.clone(),
            ids: self.ids.clone(),
            placements: self.placements.clone(),
            depot_towns: self.depot_towns.clone(),
            map_source_items: self.map_source_items.clone(),
            map_source_children: self.map_source_children.clone(),
            unsupported_source_containers: self.unsupported_source_containers.clone(),
            houses: self.houses.clone(),
            daily_variant_passages: self.daily_variant_passages.clone(),
            house_doors: self.house_doors.clone(),
            doors: self.doors.for_channel(),
            door_entry: self.door_entry.clone(),
            rotations: Mutex::default(),
            callbacks: Arc::default(),
            monster_steps: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn shares_settled_facts(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.palette, &other.palette)
            && Arc::ptr_eq(&self.placements, &other.placements)
            && Arc::ptr_eq(&self.map_source_items, &other.map_source_items)
            && Arc::ptr_eq(&self.map_source_children, &other.map_source_children)
            && Arc::ptr_eq(&self.houses, &other.houses)
    }

    /// A qualified Source owner may use the same bounded volatile-item model
    /// without inventing a bundle, base tile, durable Item or map placement.
    /// The caller supplies its already resolved immovable native Item facts.
    pub fn for_volatile_item(facts: EntryFacts) -> Option<Self> {
        if !matches!(facts.definition, MapDefinition::Item(_))
            || facts.terrain_kind.is_some()
            || facts.appearance_id == 0
            || facts.pickupable
            || !facts.bound
            || facts.count != 1
        {
            return None;
        }
        let mut value = Self::default();
        value
            .movement_definitions
            .insert(facts.appearance_id, facts);
        Some(value)
    }

    /// Snapshot only movement-created entries. Their count is bounded by the
    /// existing callback-state budget; no World/Character/table scan is involved.
    pub fn movement_item_entries(&self) -> Vec<(TilePos, view::ComposedEntry)> {
        self.callbacks.lock().map_or_else(
            |_| Vec::new(),
            |state| {
                state
                    .movement_items
                    .iter()
                    .flat_map(|(pos, entries)| entries.iter().copied().map(|entry| (*pos, entry)))
                    .collect()
            },
        )
    }

    /// The placements of every tile that a client inside `bounds` sees. The private map keeps
    /// the whole base map, so a tile past the bounds is still in the window, and a compact id
    /// shared by several palette rows has no facts without its placement.
    fn viewed_placements(&self, bounds: [i32; 6]) -> Vec<(u64, Placement)> {
        let floor = |z: i32| i16::try_from(z).ok().and_then(floors_in_view);
        let (Some(top), Some(bottom)) = (floor(bounds[4]), floor(bounds[5])) else {
            return Vec::new();
        };
        // A window is shifted by one tile for each floor away from the player's.
        let shift = i32::from(*bottom.end() - *top.start());
        let (across, down) = (VIEW_WIDTH + shift, VIEW_HEIGHT + shift);
        let edge = |at: i32| at.clamp(0, i32::from(u16::MAX)) as u16;
        let (first_y, last_y) = (edge(bounds[1] - down), edge(bounds[3] + down));
        let mut placements = Vec::new();
        // Keys ascend by x, then y, so each column is one contiguous range.
        for x in edge(bounds[0] - across)..=edge(bounds[2] + across) {
            let at = |y, floor| TilePos { x, y, floor };
            let (Some(low), Some(high)) = (
                view::placement_key(at(first_y, 0), 0),
                view::placement_key(at(last_y, -15), MAX_BASE_ORDINAL),
            ) else {
                continue;
            };
            let start = self.placements.partition_point(|(key, _)| *key < low);
            let end = self.placements.partition_point(|(key, _)| *key <= high);
            let column = self.placements[start..end].iter().filter(|(key, _)| {
                view::placement_of(*key).is_some_and(|(pos, _)| {
                    (*top.start()..=*bottom.end()).contains(&-i16::from(pos.floor))
                })
            });
            placements.extend(column.cloned());
        }
        placements
    }

    /// Share immutable palette identities, copying only this bounded activity's
    /// placement provenance. Scope-ephemeral facts always start empty.
    pub(super) fn activity_copy(&self, bounds: [i32; 6]) -> Self {
        let inside = |pos: TilePos| {
            let z = -i32::from(pos.floor);
            bounds[0] <= i32::from(pos.x)
                && i32::from(pos.x) <= bounds[2]
                && bounds[1] <= i32::from(pos.y)
                && i32::from(pos.y) <= bounds[3]
                && bounds[4] <= z
                && z <= bounds[5]
        };
        let placements = self.viewed_placements(bounds);
        Self {
            palette: self.palette.clone(),
            movement_definitions: self.movement_definitions.clone(),
            movement_solidities: self.movement_solidities.clone(),
            movement_blocks: self.movement_blocks.clone(),
            ids: self.ids.clone(),
            placements: Arc::new(placements),
            depot_towns: self.depot_towns.clone(),
            map_source_items: Arc::new(
                self.map_source_items
                    .iter()
                    .filter(|(key, _)| {
                        view::placement_of(**key).is_some_and(|(pos, _)| inside(pos))
                    })
                    .map(|(key, node)| (*key, node.clone()))
                    .collect(),
            ),
            map_source_children: Arc::new(
                self.map_source_children
                    .iter()
                    .filter(|(key, _)| {
                        view::placement_of(**key).is_some_and(|(pos, _)| inside(pos))
                    })
                    .map(|(key, children)| (*key, children.clone()))
                    .collect(),
            ),
            unsupported_source_containers: self
                .unsupported_source_containers
                .iter()
                .filter(|key| view::placement_of(**key).is_some_and(|(pos, _)| inside(pos)))
                .copied()
                .collect(),
            houses: Arc::new(
                self.houses
                    .iter()
                    .filter(|(pos, _)| inside(*pos))
                    .copied()
                    .collect(),
            ),
            daily_variant_passages: self.daily_variant_passages.clone(),
            house_doors: self
                .house_doors
                .iter()
                .filter(|(pos, _, _, _)| inside(*pos))
                .copied()
                .collect(),
            doors: self.doors.activity_copy(inside),
            door_entry: self
                .door_entry
                .iter()
                .filter(|(pos, _)| inside(**pos))
                .map(|(pos, requirements)| (*pos, requirements.clone()))
                .collect(),
            rotations: Mutex::new(Arc::new(BTreeMap::new())),
            callbacks: Arc::new(Mutex::new(Arc::new(CallbackStates::default()))),
            monster_steps: Mutex::new(VecDeque::new()),
        }
    }

    /// Retain static source facts, with fresh Instance-local mutable owners.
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
            palette: self.palette.clone(),
            movement_definitions: self.movement_definitions.clone(),
            movement_solidities: self.movement_solidities.clone(),
            movement_blocks: self.movement_blocks.clone(),
            ids: self.ids.clone(),
            placements: Arc::new(
                self.placements
                    .iter()
                    .filter(|(key, _)| view::placement_of(*key).is_some_and(|(pos, _)| inside(pos)))
                    .cloned()
                    .collect(),
            ),
            depot_towns: self.depot_towns.clone(),
            houses: Arc::new(
                self.houses
                    .iter()
                    .filter(|(pos, _)| inside(*pos))
                    .copied()
                    .collect(),
            ),
            daily_variant_passages: self.daily_variant_passages.clone(),
            house_doors: self
                .house_doors
                .iter()
                .filter(|(pos, _, _, _)| inside(*pos))
                .copied()
                .collect(),
            doors: self.doors.activity_region(inside),
            door_entry: self
                .door_entry
                .iter()
                .filter(|(pos, _)| inside(**pos))
                .map(|(pos, requirements)| (*pos, requirements.clone()))
                .collect(),
            ..Self::default()
        }
    }
}

include!("facts/assembly.rs");

impl BundleFacts {
    /// Source house identities in the checked active map, for public catalogue qualification.
    pub fn house_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.houses.iter().map(|(_, id)| *id)
    }

    /// Complete immutable House-marker presence after the boot scan finished.
    pub(crate) fn has_house_tiles(&self) -> bool {
        !self.houses.is_empty()
    }

    /// Exact source membership of an authored House tile. A boolean House marker
    /// cannot admit movement into an adjacent House; ambiguous records grant none.
    pub fn house_id(&self, pos: TilePos) -> Option<u32> {
        let at = self.houses.partition_point(|(tile, _)| *tile < pos);
        let (tile, house) = *self.houses.get(at)?;
        if tile != pos
            || house == 0
            || self
                .houses
                .get(at + 1)
                .is_some_and(|(tile, _)| *tile == pos)
        {
            return None;
        }
        Some(house)
    }

    /// Immutable source cells of one named House. Ambiguous markers grant no membership.
    pub fn house_tiles(&self, house: u32) -> impl Iterator<Item = TilePos> + '_ {
        self.houses.iter().filter_map(move |(pos, id)| {
            (*id == house && self.house_id(*pos) == Some(house)).then_some(*pos)
        })
    }

    /// [`Self::house_tiles`] of every House in one pass over the House records.
    pub fn tiles_by_house(&self) -> std::collections::BTreeMap<u32, Vec<TilePos>> {
        let mut tiles = std::collections::BTreeMap::<u32, Vec<TilePos>>::new();
        for records in self.houses.chunk_by(|(a, _), (b, _)| a == b) {
            if let [(pos, house)] = records
                && *house != 0
            {
                tiles.entry(*house).or_default().push(*pos);
            }
        }
        tiles
    }

    /// The one source door at this tile of this exact House. Ambiguous tiles grant nothing.
    pub fn house_door(&self, pos: TilePos, house: u32) -> Option<u32> {
        self.house_door_record(pos, house).map(|(number, _)| number)
    }

    fn house_door_record(&self, pos: TilePos, house: u32) -> Option<(u32, Option<u64>)> {
        let at = self
            .house_doors
            .partition_point(|(tile, _, _, _)| *tile < pos);
        let (tile, found, number, key) = *self.house_doors.get(at)?;
        if tile != pos
            || found != house
            || self
                .house_doors
                .get(at + 1)
                .is_some_and(|(tile, _, _, _)| *tile == pos)
        {
            return None;
        }
        Some((u32::from(number), key))
    }

    /// The doors of the bundle and their current state.
    pub fn doors(&self) -> &DoorBook {
        &self.doors
    }

    /// These facts with every door's state read once (Codex 4239177726): a map composition
    /// reads them so that each door's appearance and its object revision come from one state,
    /// whatever `USE` commits while it runs.
    pub fn pinned(&self) -> PinnedFacts<'_> {
        PinnedFacts {
            facts: self,
            callbacks: self.callbacks.lock().ok().map(|s| Arc::clone(&s)),
            doors: self.doors.snapshot(),
            rotations: self.rotations.lock().ok().map(|states| Arc::clone(&states)),
        }
    }

    /// Immutable authored facts for a named-House view. The bundle palette and
    /// placements are shared; Channel door, rotation and callback state is not.
    pub fn base_only(&self) -> PinnedFacts<'_> {
        PinnedFacts {
            facts: self,
            callbacks: Some(Arc::default()),
            doors: DoorStates::default(),
            rotations: Some(Arc::default()),
        }
    }

    /// A tool may use an ordinary placement or its explicit action number; every other authored
    /// attribute, dropped teleport, door and House tile stays with its existing owner.
    pub fn terrain_tool_action(&self, key: u64) -> Option<Option<u16>> {
        let (pos, _) = view::placement_of(key)?;
        if self.house_tile(pos) || self.doors.contains(key) {
            return None;
        }
        let Some(placement) = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()
            .map(|i| &self.placements[i].1)
        else {
            return Some(None);
        };
        if placement.dropped || bound_without_action(&placement.attrs) {
            return None;
        }
        Some(placement.attrs.action)
    }

    /// Install a durable terrain projection under the Channel owner lock. Repeated snapshots
    /// are idempotent; an older completion cannot overwrite a newer visible revision.
    pub fn install_terrain_state(&self, key: u64, revision: u64, after: EntryFacts) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        let bound_allowed = !after.bound
            || match self.terrain_tool_action(key) {
                Some(Some(101)) => true,
                Some(Some(CASK_ACTION))
                    if matches!(after.definition, MapDefinition::Item(_))
                        && matches!(after.appearance_id, OPENED_CASK | CASK) =>
                {
                    // M08's quest cask keeps its authored action through opening
                    // and regrowth. That action never admits another bound item.
                    self.placements
                        .binary_search_by_key(&key, |(key, _)| *key)
                        .ok()
                        .and_then(|i| self.palette.get(self.placements[i].1.palette as usize))
                        .is_some_and(|source| {
                            source.family == Family::Item && source.facts.appearance_id == CASK
                        })
                }
                _ => false,
            };
        if revision == 0
            || self.house_tile(pos)
            || self.doors.contains(key)
            || !bound_allowed
            || after.pickupable
            || after.count != 1
            || after.sub_type != 0
        {
            return false;
        }
        let Ok(mut states) = self.rotations.lock() else {
            return false;
        };
        if let Some((current, facts)) = states.get(&key) {
            if *current > revision {
                return true;
            }
            if *current == revision {
                return *facts == after;
            }
        } else if states.len() >= super::overlay::OVERLAY_BUDGET_BYTES / 512 {
            return false;
        }
        Arc::make_mut(&mut states).insert(key, (revision, after));
        true
    }

    /// Recover a durable gathering replacement/removal under the Channel owner lock.
    /// Removal retains a revision and the original facts while hiding the base placement.
    pub fn install_gathering_state(
        &self,
        key: u64,
        revision: u64,
        before: EntryFacts,
        after: Option<EntryFacts>,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if revision == 0
            || self.house_tile(pos)
            || self.terrain_tool_action(key) != Some(None)
            || before.bound
            || before.count != 1
            || before.sub_type != 0
        {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if let Some((current, facts)) = states.changed.get(&key) {
            if *current > revision {
                return true;
            }
            if *current == revision {
                return *facts == after.unwrap_or(before)
                    && states.hidden.contains(&key) == after.is_none();
            }
        }
        if states.changed.len() + states.hidden.len() >= super::overlay::OVERLAY_BUDGET_BYTES / 512
        {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        states
            .changed
            .insert(key, (revision, after.unwrap_or(before)));
        if after.is_none() {
            states.hidden.insert(key);
        } else {
            states.hidden.remove(&key);
        }
        true
    }

    /// Commits a rotation resolved by the Channel owner from admitted Content. Fixed furniture
    /// only: pickup and house custody never acquire a changed definition through this overlay.
    /// The expected revision and facts are compared together, so a retry cannot rotate twice.
    pub fn rotate_base(
        &self,
        key: u64,
        expected_revision: u64,
        before: EntryFacts,
        after: EntryFacts,
    ) -> oteryn_protocol_oteryn::world_object::UseDisposition {
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        let Some((pos, _)) = view::placement_of(key) else {
            return UseDisposition::NothingToUse;
        };
        if self.house_tile(pos)
            || self.doors.contains(key)
            || before.bound
            || before.pickupable
            || after.bound
            || after.pickupable
            || before.count != 1
            || after.count != 1
            || before.sub_type != 0
            || after.sub_type != 0
            || before.blocks_projectile != after.blocks_projectile
        {
            return UseDisposition::NothingToUse;
        }
        let Ok(mut states) = self.rotations.lock() else {
            return UseDisposition::Rejected;
        };
        if !self
            .callbacks
            .lock()
            .is_ok_and(|callbacks| !callbacks.reserved.contains(&key))
        {
            return UseDisposition::StaleState;
        }
        let current = states.get(&key);
        if current.map_or(0, |(revision, _)| *revision) != expected_revision
            || current.is_some_and(|(_, facts)| *facts != before)
        {
            return UseDisposition::StaleState;
        }
        let Some(revision) = expected_revision.checked_add(1) else {
            return UseDisposition::Rejected;
        };
        // Conservative 512 bytes per changed placement, including B-tree slack and a pinned
        // snapshot retained across a write. Refuse new entries at the map overlay budget.
        if current.is_none() && states.len() >= super::overlay::OVERLAY_BUDGET_BYTES / 512 {
            return UseDisposition::Exhausted;
        }
        Arc::make_mut(&mut states).insert(key, (revision, after));
        UseDisposition::Committed
    }

    fn entry(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        doors: Option<&DoorStates>,
        rotations: &RotationStates,
    ) -> Option<EntryFacts> {
        let key = placement_key(pos, ordinal)?;
        let plain;
        let placement = match self.placements.binary_search_by_key(&key, |(key, _)| *key) {
            Ok(found) => &self.placements[found].1,
            Err(_) => {
                plain = Placement {
                    palette: self.unique_index(id)?,
                    bound: false,
                    fixed_reward: false,
                    dropped: false,
                    count: 1,
                    sub_type: 0,
                    attrs: Attrs::default(),
                    pickup: Ok(1),
                };
                &plain
            }
        };
        let entry = self.palette.get(placement.palette as usize)?;
        if entry.id != id {
            return None;
        }
        let facts = EntryFacts {
            bound: placement.bound
                && (entry.facts.appearance_id != SILVER_KEY
                    || self.loose_source_key(key).is_none()),
            pickupable: entry.facts.pickupable && !placement.fixed_reward,
            count: u32::from(placement.count),
            sub_type: u32::from(placement.sub_type),
            ..entry.facts
        };
        Some(rotations.get(&key).map_or_else(
            || self.doors.facts(key, facts, doors),
            |(_, rotated)| *rotated,
        ))
    }

    /// An authored town compartment in the World containing this map.
    pub fn has_depot_town(&self, town: u16) -> bool {
        self.depot_towns.contains(&town)
    }

    /// Authored town binding of this top-level placement in the admitted bundle.
    /// Reach, visibility and current session authority remain dispatch responsibilities.
    pub fn depot_at(&self, pos: TilePos, ordinal: u8) -> Option<u16> {
        let key = placement_key(pos, ordinal)?;
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()?;
        self.placements.get(found)?.1.attrs.depot
    }

    /// Current action id of authored scenery, including callback changes and
    /// relocations. The original value comes from the admitted bundle.
    pub fn action_at(&self, key: u64) -> Option<u16> {
        let state = self.callbacks.lock().ok()?;
        self.scenery_action(&state, key)
    }

    fn scenery_action(&self, state: &CallbackStates, key: u64) -> Option<u16> {
        if let Some(action) = state.actions.get(&key) {
            return *action;
        }
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()?;
        self.placements[found].1.attrs.action
    }

    /// Exact bound loose keys use the existing immutable map-source mint.
    pub fn loose_source_key(&self, key: u64) -> Option<u16> {
        let (pos, _) = view::placement_of(key)?;
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()?;
        let placement = &self.placements[found].1;
        let entry = self.palette.get(placement.palette as usize)?;
        if entry.facts.appearance_id != SILVER_KEY
            || !entry.facts.pickupable
            || placement.dropped
            || self.house_tile(pos)
            || self.map_source_children.contains_key(&key)
            || self.unsupported_source_containers.contains(&key)
        {
            return None;
        }
        source_bindings::loose_draconia_key(pos, &placement.attrs)
    }

    /// MAP-PICKUP-1: the exact boot-time wrapper decision, before view normalization.
    /// The caller first verifies that the base tile holds this ordinal and compact id.
    pub fn pickup_entry(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
    ) -> Result<pickup::EligibleEntry, pickup::Ineligible> {
        self.pickup_entry_for(pos, ordinal, id, false)
    }

    /// Recover the former pickup facts of an exact reward fixture to verify a retained mint.
    /// Only the receipt owner can authorize using those facts for a MOVE.
    pub fn historical_reward_fixture_entry(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
    ) -> Option<pickup::EligibleEntry> {
        self.pickup_entry_for(pos, ordinal, id, true).ok()
    }

    fn pickup_entry_for(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        historical_fixture: bool,
    ) -> Result<pickup::EligibleEntry, pickup::Ineligible> {
        let missing = pickup::Ineligible::NotTopLevel;
        let key = placement_key(pos, ordinal).ok_or(missing)?;
        let (palette, quantity) = match self.placements.binary_search_by_key(&key, |(key, _)| *key)
        {
            Ok(found) => {
                let placement = &self.placements[found].1;
                if placement.fixed_reward != historical_fixture {
                    return Err(pickup::Ineligible::NotPickupable);
                }
                (placement.palette, placement.pickup?)
            }
            Err(_) if historical_fixture => return Err(missing),
            Err(_) => {
                let palette = self.unique_index(id).ok_or(missing)?;
                if !self
                    .palette
                    .get(palette as usize)
                    .is_some_and(|p| p.facts.pickupable)
                {
                    return Err(pickup::Ineligible::NotPickupable);
                }
                (palette, 1)
            }
        };
        if self
            .palette
            .get(palette as usize)
            .is_none_or(|entry| entry.id != id)
        {
            return Err(missing);
        }
        Ok(pickup::EligibleEntry {
            placement_key: key,
            origin: pos,
            ordinal,
            palette,
            quantity,
        })
    }

    fn unique_index(&self, id: u32) -> Option<u32> {
        let found = self.ids.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        Some(self.ids[found].1).filter(|index| *index != AMBIGUOUS)
    }
}

/// A placement attribute that binds the entry or that a pickup cannot represent.
fn bound(attrs: &Attrs) -> bool {
    attrs.action.is_some() || bound_without_action(attrs)
}

fn bound_without_action(attrs: &Attrs) -> bool {
    attrs.unique.is_some()
        || attrs.door.is_some()
        || attrs.depot.is_some()
        || attrs.teleport.is_some()
        || attrs.text.is_some()
        || attrs.description.is_some()
}

include!("facts/palette.rs");

include!("facts/map_view.rs");

#[cfg(test)]
mod house_base_tests;
#[cfg(test)]
mod pickup_tests;
#[cfg(test)]
#[path = "facts/source_static_tests.rs"]
mod source_static_tests;
#[cfg(test)]
mod terrain_collision_tests;

include!("facts/bundle_facts_tests.rs");

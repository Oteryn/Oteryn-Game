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
//!   separately; the normalized view facts above do not change.
//! - **Overlay.** The Channel overlay stays empty until MAP-CUTOVER-1c, so no added entry has
//!   facts.
//! - **Doors (MAP-DOOR-1).** A plain door placement shows the open item's facts while open;
//!   its transition count is its object revision.
//! - **Rotation (PARITY-ITEM-TRANSFORMS-1).** Unbound, fixed furniture keeps its replacement
//!   facts and revision in the same per-Channel fact overlay. Snapshots pin both together.
//!   House tiles and durable/pickupable items are refused; restart restores base orientations.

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
use oteryn_protocol_oteryn::world_map::{MAX_BASE_ORDINAL, MapDefinition};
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

mod creature_visuals;
mod feroxa_map_phases;
mod flat_ground_push;
pub use creature_visuals::{CreatureMeleeDamage, CreatureVisualCue, CreatureVisualKind};
mod quest_callbacks;
mod world_change_phases;
pub use feroxa_map_phases::{FeroxaPhaseTile, prepare_feroxa_phase};
use quest_callbacks::CallbackStates;
pub use quest_callbacks::{
    ArenaPillarProjection, CapturedMovementItem, ElementalArrivalReservation, PreparedSceneClose,
    PreparedTimedPlacement, PreparedTimedScene, QuestCallbackProjection, QuestMapItemMove,
    QuestPortalStep, QuestSceneMutation, QuestTimedPassage, RafzaneElevator,
    SourceBossLeverProjection, TemporaryQuestPortal,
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
        text: &'static str,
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
    palette: Vec<PaletteFacts>,
    /// Movement targets may be unplaced; these are resolved by the same served Item index.
    movement_definitions: BTreeMap<u16, EntryFacts>,
    /// Blocking facts retained from the same native owner as unplaced states.
    movement_solidities: BTreeMap<u16, bool>,
    movement_blocks: BTreeMap<u16, bool>,
    /// `(compact id, palette index)` ascending by id, for the ids only one palette entry has.
    ids: Vec<(u32, u32)>,
    /// `(placement key, placement)` ascending by key.
    placements: Vec<(u64, Placement)>,
    depot_towns: BTreeSet<u16>,
    map_source_items: BTreeMap<u64, CapturedMapItem>,
    map_source_children: BTreeMap<u64, Vec<u64>>,
    unsupported_source_containers: BTreeSet<u64>,
    /// Ascending `(tile, source House id)`, retained from the bundle's tile fact.
    houses: Vec<(TilePos, u32)>,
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
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn fresh_for_test(&self) -> Self {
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
            doors: self.doors.fresh_for_test(),
            ..Self::default()
        }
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
        let mut placements = Vec::new();
        for z in bounds[4]..=bounds[5] {
            for y in bounds[1]..=bounds[3] {
                for x in bounds[0]..=bounds[2] {
                    let (Ok(x), Ok(y), Ok(floor)) =
                        (u16::try_from(x), u16::try_from(y), i8::try_from(-z))
                    else {
                        continue;
                    };
                    let pos = TilePos { x, y, floor };
                    let (Some(low), Some(high)) = (
                        view::placement_key(pos, 0),
                        view::placement_key(pos, MAX_BASE_ORDINAL),
                    ) else {
                        continue;
                    };
                    let start = self.placements.partition_point(|(key, _)| *key < low);
                    let end = self.placements.partition_point(|(key, _)| *key <= high);
                    placements.extend_from_slice(&self.placements[start..end]);
                }
            }
        }
        placements.sort_unstable_by_key(|(key, _)| *key);
        Self {
            palette: self.palette.clone(),
            movement_definitions: self.movement_definitions.clone(),
            movement_solidities: self.movement_solidities.clone(),
            movement_blocks: self.movement_blocks.clone(),
            ids: self.ids.clone(),
            placements,
            depot_towns: self.depot_towns.clone(),
            map_source_items: self
                .map_source_items
                .iter()
                .filter(|(key, _)| view::placement_of(**key).is_some_and(|(pos, _)| inside(pos)))
                .map(|(key, node)| (*key, node.clone()))
                .collect(),
            map_source_children: self
                .map_source_children
                .iter()
                .filter(|(key, _)| view::placement_of(**key).is_some_and(|(pos, _)| inside(pos)))
                .map(|(key, children)| (*key, children.clone()))
                .collect(),
            unsupported_source_containers: self
                .unsupported_source_containers
                .iter()
                .filter(|key| view::placement_of(**key).is_some_and(|(pos, _)| inside(pos)))
                .copied()
                .collect(),
            houses: self
                .houses
                .iter()
                .filter(|(pos, _)| inside(*pos))
                .copied()
                .collect(),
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
            placements: self
                .placements
                .iter()
                .filter(|(key, _)| view::placement_of(*key).is_some_and(|(pos, _)| inside(pos)))
                .cloned()
                .collect(),
            depot_towns: self.depot_towns.clone(),
            houses: self
                .houses
                .iter()
                .filter(|(pos, _)| inside(*pos))
                .copied()
                .collect(),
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
    /// The facts of `manifest`'s palette. `item` serves the definition of an Item key.
    pub fn palette(
        manifest: &Manifest,
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<Self, FactsRefusal> {
        let item = |key: &str| {
            let mut definition = item(key)?;
            if !definition.door
                && let Some(solid) = palette_appearance(key)
                    .and_then(super::door_registry::qualified_startup_door_solidity)
            {
                definition.door = true;
                definition.solid = Some(solid);
                definition.blocks_projectile = solid;
                definition.pickupable = false;
            }
            Some(definition)
        };
        let palette = manifest
            .palette
            .iter()
            .map(|entry| palette_facts(entry, &item))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ids: Vec<(u32, u32)> = palette
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id, index as u32))
            .collect();
        ids.sort_unstable();
        let mut unique: Vec<(u32, u32)> = Vec::with_capacity(ids.len());
        for (id, index) in ids {
            match unique.last_mut() {
                Some(last) if last.0 == id => last.1 = AMBIGUOUS,
                _ => unique.push((id, index)),
            }
        }
        // 188: spent Botany spider web (Crystal actions_fire_bug.lua:125-129).
        // 234, 2066 and the furniture: Tibia Tales destruction and construction outputs.
        // 430: occupied Lighthouse pressure plate (Crystal movement-stair.lua:6-16).
        // 7175/7177: stunned bear and pushed mammoth (Crystal action_horn.lua).
        // 3682, 12187, 12189: Bushwhacking entrance, laid net and captured merchant.
        // 4851, 4996: Ape City spent statue and jar (Crystal actions_mission9_snake_destroyer.lua).
        // 6389: the Lions Rock ritual fountain need not be placed in the loaded bundle.
        // 5658, 5687: the two Griffinclaw states can be absent from a selected region palette.
        // 6473, 6474: the timed Rottin wall repairs.
        // 167: open Koshei coffin (Crystal 201189f8 action_switch.lua:32).
        // 4851 and 4996: Banuta monument and broken amphora after Snake Destroyer strikes.
        // 7252: painted baby seal (Crystal actions_paint.lua:27), absent from the base palette.
        // 7845: the lava created by Crystal Brotherhood lever 3047.
        // 10840: Forgotten Knowledge portal after both Replica death counters fill.
        // 7872: the temporary Thieves Guild Cathedral wall note.
        // 9043: the seasonal Lightbringer's Basin.
        // 7872: the temporary Thieves Guild Cathedral wall note.
        // 13842: W05b Thawing ice flower (Crystal thawing.lua:1).
        // 15800, 19213 and 19379: repaired crystal, charged pacifier and discharged monolith.
        // 19212: a spent Spike mound (Crystal actions_spirit_shovel.lua:19).
        // 17678 and 17680: Rafzan's smashed trunk and sign, restored by timer.
        // 25783: Raven Herb Bush, created at night and removed on sunrise.
        // 25797: the free fairy appears until the source's thirty-second reset.
        let light_period_items =
            oteryn_gameplay_quests::quest::world_callbacks::light_period::shared_items()
                .map_err(|error| LoadError::Bundle(oteryn_world_bundle::Error::Format(error)))?;
        // 50244: the lit mainland Monk shrine (Crystal actions_mainland_shrines.lua).
        let mut movement_solidities = BTreeMap::new();
        let mut movement_definitions: BTreeMap<_, _> = [
            167, 188, 216, 430, 435, 1025, 1772, 1841, 1949, 2118, 2119, 2120, 3145, 3146, 3514,
            3682, 4851, 4996, 5022, 5658, 5687, 5858, 6389, 6473, 6474, 6966, 7175, 7177, 7181,
            7252, 7845, 7872, 8524, 9043, 9125, 9126, 9929, 9933, 9934, 9935, 9936, 9937, 9938,
            9939, 10186, 10187, 10840, 12187, 12189, 12369, 12506, 12511, 12935, 13842, 13843,
            13976, 14018, 14020, 14053, 14055, 14064, 14074, 14076, 14077, 14163, 14164, 14255,
            15800, 17678, 17680, 17939, 19212, 19213, 19379, 21804, 21805, 21812, 22059, 22074,
            25051, 25783, 25797, 26077, 26087, 26100, 49362, 50244,
        ]
        .into_iter()
        .chain(6594..=6608)
        .chain(light_period_items.iter().map(|item| item.appearance))
        .chain([234, 2066, 2374, 2904, 2979, 2998, 3485])
        .filter_map(|id| {
            let definition = item(&format!("oteryn:item.tibia.i{id}"))?;
            movement_solidities.insert(id, definition.solid.unwrap_or(true));
            Some((
                id,
                EntryFacts {
                    definition: MapDefinition::Item(definition.reference),
                    terrain_kind: None,
                    appearance_id: id,
                    blocks_projectile: definition.blocks_projectile,
                    pickupable: definition.pickupable,
                    bound: false,
                    count: 1,
                    sub_type: 0,
                },
            ))
        })
        .collect();
        // These fixed projections appear only after their World callbacks.
        // Use the same source record as the native bundle palette.
        for appearance in [
            1722, 1723, 38644, 38648, 38850, 39140, 39146, 39390, 39570, 44598, 53682, 54572,
            54573, 54574, 54575, 54636,
        ] {
            let key = format!("oteryn:world-object.tibia.i{appearance}");
            let surface = crate::content::qualified_static_surface(&key)
                .ok_or(FactsRefusal::ItemReference)?;
            let id = crate::content::static_surface_definition_id(&key)
                .ok_or(FactsRefusal::ItemReference)?;
            let projected = palette_facts(
                &PaletteEntry {
                    key,
                    id,
                    family: Family::Terrain,
                    terrain: Some(oteryn_world_bundle::bundle::Terrain {
                        kind: TerrainKind::Common,
                        walkable: None,
                        ground_speed: None,
                        blocks_projectile: Some(surface.blocks_projectile),
                    }),
                },
                &item,
            )?;
            movement_definitions.insert(appearance, projected.facts);
            movement_solidities.insert(appearance, projected.solid);
        }
        let mut movement_blocks: BTreeMap<_, _> = movement_definitions
            .keys()
            .filter_map(|id| Some((*id, item(&format!("oteryn:item.tibia.i{id}"))?.solid?)))
            .collect();
        // These source-backed appearances have no base placements or movable Item policy.
        const CHYLLFROEST_APPEARANCES: &str = include_str!(
            "../../../../../content/quests/world-callbacks/tinder-box-appearances.json"
        );
        if let Ok(replacements) =
            serde_json::from_str::<Vec<(u16, bool, bool)>>(CHYLLFROEST_APPEARANCES)
        {
            for (appearance, solid, blocks_projectile) in replacements {
                let Some(definition) = item(&format!("oteryn:item.tibia.i{appearance}")) else {
                    continue;
                };
                movement_definitions.insert(
                    appearance,
                    EntryFacts {
                        definition: MapDefinition::Item(definition.reference),
                        terrain_kind: None,
                        appearance_id: appearance,
                        blocks_projectile,
                        pickupable: false,
                        bound: false,
                        count: 1,
                        sub_type: 0,
                    },
                );
                movement_blocks.insert(appearance, solid);
                movement_solidities.insert(appearance, solid);
            }
        }
        Ok(Self {
            palette,
            movement_definitions,
            movement_solidities,
            movement_blocks,
            ids: unique,
            placements: Vec::new(),
            depot_towns: BTreeSet::new(),
            map_source_items: BTreeMap::new(),
            map_source_children: BTreeMap::new(),
            unsupported_source_containers: BTreeSet::new(),
            houses: Vec::new(),
            daily_variant_passages: BTreeSet::new(),
            house_doors: Vec::new(),
            doors: DoorBook::default(),
            door_entry: BTreeMap::new(),
            rotations: Mutex::default(),
            callbacks: Arc::default(),
            monster_steps: Mutex::default(),
        })
    }

    /// Whether palette entry `index` has blocking collision facts. An index
    /// outside the palette blocks.
    pub fn blocks(&self, index: u32) -> bool {
        self.palette
            .get(index as usize)
            .is_none_or(|entry| entry.solid)
    }

    /// Collision of a transformed entry whose exact definition and appearance
    /// already have qualified palette or native unplaced-state facts. Unknown targets cannot
    /// clear a blocker from the immutable base map.
    fn override_blocks(&self, after: EntryFacts) -> Option<bool> {
        if let (Some(qualified), Some(solid)) = (
            self.movement_definitions.get(&after.appearance_id),
            self.movement_solidities.get(&after.appearance_id),
        ) && qualified.definition == after.definition
            && qualified.terrain_kind == after.terrain_kind
            && qualified.blocks_projectile == after.blocks_projectile
        {
            return Some(*solid);
        }

        if self.movement_definitions.get(&after.appearance_id) == Some(&after)
            && let Some(blocked) = self.movement_blocks.get(&after.appearance_id)
        {
            return Some(*blocked);
        }
        self.override_palette(after).map(|entry| entry.solid)
    }

    fn override_palette(&self, after: EntryFacts) -> Option<&PaletteFacts> {
        let reference = match after.definition {
            MapDefinition::Item(reference) | MapDefinition::Terrain(reference) => reference,
        };
        let matches = |entry: &&PaletteFacts| {
            entry.facts.definition == after.definition
                && entry.facts.appearance_id == after.appearance_id
        };
        if let Some(entry) = self
            .unique_index(reference.get() - 1)
            .and_then(|index| self.palette.get(index as usize))
            .filter(matches)
        {
            return Some(entry);
        }
        let mut entries = self.palette.iter().filter(matches);
        let entry = entries.next()?;
        entries.next().is_none().then_some(entry)
    }

    fn projected_base_ground_speed(
        &self,
        callbacks: &CallbackStates,
        pos: TilePos,
        tile: TileView<'_>,
    ) -> u16 {
        let Some((ordinal, _)) = tile.ground() else {
            return 0;
        };
        placement_key(pos, ordinal).map_or(0, |key| {
            // The callback collision owner retains authored walkability unless it publishes
            // an explicit passability change for this ground placement.
            let walkable = callbacks
                .passable
                .get(&key)
                .copied()
                .unwrap_or(tile.walkable());
            self.projected_ground_speed(
                callbacks,
                key,
                (walkable, tile.stored_ground_speed()),
                None,
            )
        })
    }

    fn projected_ground_speed(
        &self,
        callbacks: &CallbackStates,
        key: u64,
        authored: (bool, u16),
        phase_ground: Option<EntryFacts>,
    ) -> u16 {
        if callbacks.hidden.contains(&key) {
            return 0;
        }
        let (walkable, stored) = authored;
        let stored = match callbacks.changed.get(&key) {
            Some((_, after)) if Some(*after) != phase_ground => {
                if after.terrain_kind != Some(TerrainKind::Ground) {
                    return 0;
                }
                self.override_palette(*after)
                    .and_then(|entry| entry.ground_speed)
                    .unwrap_or(0)
            }
            _ => stored,
        };
        view::effective_ground_speed(walkable, stored)
    }

    /// Records the placements, house tiles and doors of one sector of `manifest`, and adds to
    /// `blocked` the tiles one of whose top-level entries is a `wall` Terrain or a solid Item. A
    /// door entry does not block here: [`DoorBook`] answers it by its current state.
    pub fn push(&mut self, manifest: &Manifest, sector: &Sector, blocked: &mut BTreeSet<TilePos>) {
        for tile in &sector.tiles {
            let pos = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            if tile.house != 0 {
                self.houses.push((pos, tile.house));
            }
            self.capture_nested_sources(pos, tile);
            let top = tile.items.iter().filter(|item| item.depth == 0);
            let mut blocks = false;
            for (ordinal, item) in top.enumerate() {
                let mut item = item.clone();
                let palette = self.palette.get(item.palette as usize);
                if let Some(entry) = palette
                    && tile
                        .items
                        .iter()
                        .filter(|other| other.depth == 0 && other.palette == item.palette)
                        .count()
                        == 1
                {
                    source_bindings::apply(
                        pos,
                        entry.facts.appearance_id,
                        tile.house,
                        &mut item.attrs,
                    );
                }
                let door = palette.map_or(PaletteDoor::No, |entry| entry.door);
                let DoorPredicates {
                    level,
                    quest,
                    authored_open,
                } = palette.map_or_else(DoorPredicates::default, |entry| entry.door_predicates);
                let action = item.attrs.action.filter(|action| *action > 0);
                let required_level = action
                    .filter(|_| level)
                    .map(|action| u32::from(action).saturating_sub(1000));
                let required_storage = action.filter(|_| quest);
                let key = u8::try_from(ordinal)
                    .ok()
                    .filter(|ordinal| *ordinal <= MAX_BASE_ORDINAL)
                    .and_then(|ordinal| placement_key(pos, ordinal));
                // Preserve the source House and door numbers before ordinary Channel door
                // classification deliberately seals House doors.
                if tile.house != 0
                    && door != PaletteDoor::No
                    && let Some(number) = item.attrs.door.filter(|number| *number != 0)
                {
                    self.house_doors.push((pos, tile.house, number, key));
                }
                // A dropped teleport is a bound, non-materialized placement, never a door.
                let dropped =
                    key.is_some_and(|key| manifest.dropped_teleports.binary_search(&key).is_ok());
                // Key and level door actions are interpreted by this owner. Quest and other
                // bindings retain their existing owner and remain sealed here.
                let key_action = matches!(door, PaletteDoor::Pair { key_door: true, .. })
                    && !bound_without_action(&item.attrs);
                let level_action = required_level.is_some()
                    && item.attrs.unique.is_none()
                    && item.attrs.door.is_none();
                let quest_action = required_storage.is_some()
                    && item.attrs.unique.is_none()
                    && item.attrs.door.is_none();
                let missing_predicate = (level || quest) && action.is_none();
                let door = if dropped
                    || missing_predicate
                    || (bound(&item.attrs) && !key_action && !level_action && !quest_action)
                {
                    PaletteDoor::No
                } else if tile.house != 0 && matches!(door, PaletteDoor::Pair { .. }) {
                    // A house door belongs to the house runtime, never to the channel DoorBook.
                    PaletteDoor::Sealed
                } else {
                    door
                };
                let closed_solid = self.blocks(item.palette)
                    && !(tile.house == 0
                        && !dropped
                        && self
                            .palette
                            .get(item.palette as usize)
                            .is_some_and(|entry| {
                                source_bindings::walkable_coal_basin_flame(
                                    pos,
                                    ordinal,
                                    entry.facts.appearance_id,
                                )
                            }));
                blocks |= closed_solid && door == PaletteDoor::No;
                let Some(key) = key else {
                    // A door beyond the ordinal reach cannot be named, so it blocks as a wall.
                    blocks |= closed_solid;
                    continue;
                };
                let tracked = matches!(door, PaletteDoor::Pair { .. });
                if !dropped && (tracked || authored_open) {
                    use door::DoorEntryRequirement::{Level, MissingAction, Storage};
                    let requirement = required_level
                        .map(Level)
                        .or_else(|| required_storage.map(Storage))
                        .or_else(|| missing_predicate.then_some(MissingAction));
                    if let Some(requirement) = requirement {
                        self.door_entry
                            .entry(pos)
                            .or_default()
                            .push(PlacedDoorEntry {
                                key,
                                tracked,
                                requirement,
                            });
                    }
                }
                match door {
                    PaletteDoor::Pair {
                        open,
                        closed_solid,
                        open_solid,
                        locked,
                        key_forms,
                        close_pose,
                        starts_open,
                        ..
                    } => {
                        self.doors.push(
                            key,
                            closed_solid,
                            open_solid,
                            open,
                            locked,
                            item.attrs.action,
                            required_level,
                            required_storage,
                        );
                        self.doors.set_key_forms(key_forms);
                        self.doors.set_close_pose(close_pose, starts_open);
                    }
                    PaletteDoor::Sealed => {
                        self.doors.push_sealed();
                        blocks |= closed_solid;
                    }
                    PaletteDoor::No => {}
                }
                let ordinal = ordinal as u8;
                let fixed_reward = tile.house == 0
                    && item.attrs == Attrs::default()
                    && self.palette.get(item.palette as usize).is_some_and(|p| {
                        p.facts.pickupable
                            && is_fixed_native_reward_fixture(
                                BoundCell {
                                    x: pos.x,
                                    y: pos.y,
                                    floor: pos.floor,
                                },
                                ordinal,
                                p.facts.appearance_id,
                            )
                    });
                let placement = Placement {
                    palette: item.palette,
                    bound: dropped || bound(&item.attrs) || fixed_reward,
                    fixed_reward,
                    dropped,
                    count: item
                        .attrs
                        .count
                        .filter(|count| (1..=100).contains(count))
                        .unwrap_or(1),
                    sub_type: item.attrs.charges.unwrap_or(0),
                    attrs: item.attrs.clone(),
                    pickup: pickup::eligibility(
                        tile,
                        sector.floor,
                        ordinal,
                        self.palette
                            .get(item.palette as usize)
                            .is_some_and(|p| p.facts.pickupable),
                        &manifest.dropped_teleports,
                    )
                    .map(|entry| entry.quantity)
                    .and_then(|quantity| {
                        if item.attrs.unique.is_some() {
                            Err(pickup::Ineligible::Unique)
                        } else if item.attrs.action.is_some() {
                            Err(pickup::Ineligible::Action)
                        } else {
                            Ok(quantity)
                        }
                    }),
                };
                let plain = Placement {
                    palette: item.palette,
                    bound: false,
                    fixed_reward: false,
                    dropped: false,
                    count: 1,
                    sub_type: 0,
                    attrs: Attrs::default(),
                    pickup: self
                        .palette
                        .get(item.palette as usize)
                        .filter(|p| p.facts.pickupable)
                        .map_or(Err(pickup::Ineligible::NotPickupable), |_| Ok(1)),
                };
                let ambiguous = self
                    .palette
                    .get(item.palette as usize)
                    .is_none_or(|entry| self.unique_index(entry.id) != Some(item.palette));
                if placement != plain || ambiguous {
                    if let Some(town) = placement.attrs.depot {
                        self.depot_towns.insert(town);
                    }
                    self.placements.push((key, placement));
                }
            }
            if blocks {
                blocked.insert(pos);
            }
        }
    }

    /// Orders the recorded placements and house tiles for lookup.
    pub fn finish(&mut self) {
        self.placements.sort_unstable_by_key(|(key, _)| *key);
        self.placements.shrink_to_fit();
        self.houses.sort_unstable();
        self.houses.dedup();
        self.houses.shrink_to_fit();
        self.house_doors.sort_unstable();
        self.house_doors.shrink_to_fit();
        self.doors.finish();
    }

    pub(super) fn blocks_player_entry(
        &self,
        pos: TilePos,
        admits: impl Fn(door::DoorEntryRequirement) -> bool,
    ) -> bool {
        self.door_entry.get(&pos).is_some_and(|doors| {
            doors.iter().any(
                |&PlacedDoorEntry {
                     key,
                     tracked,
                     requirement,
                 }| {
                    (!tracked || self.doors.open_at(key))
                        && !self.base_hidden(key)
                        && !admits(requirement)
                },
            )
        })
    }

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
                Some(Some(40041))
                    if matches!(after.definition, MapDefinition::Item(_))
                        && matches!(after.appearance_id, 3134 | 4848) =>
                {
                    // M08's quest cask keeps its authored action through opening
                    // and regrowth. That action never admits another bound item.
                    self.placements
                        .binary_search_by_key(&key, |(key, _)| *key)
                        .ok()
                        .and_then(|i| self.palette.get(self.placements[i].1.palette as usize))
                        .is_some_and(|source| {
                            source.family == Family::Item && source.facts.appearance_id == 4848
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
                && (entry.facts.appearance_id != 2969 || self.loose_source_key(key).is_none()),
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
        if entry.facts.appearance_id != 2969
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

/// The catalogue `floor_change` WorldObjects whose collision fact is `blocks_movement = true`
/// (ascending Tibia appearance ids; kept equal to the JSON by a test). Every other floor-change
/// record is walkable or has no collision fact (Terrain).
const SOLID_FLOOR_CHANGE: &[u16] = &[17230, 24806, 24810, 24812, 28655];

// The Faceless Bane return anchor has this walkable floor decoration over its ground
// and no native Item solidity profile. Tibia Fandom archive: /wiki/Ornate_Carpet.
const FACELESS_BANE_RETURN_CARPET: &str = "oteryn:item.tibia.i17396";

// The WorldObject catalogue marks the Cursed Crystal stair decoration as non-solid.
// Its floor changes are action callbacks, so the ordinary floor mask has no entry.
const CURSED_CRYSTAL_STAIR: &str = "oteryn:item.tibia.i19387";

// The Kazordoon hideout archway halves are non-solid WorldObjects routed to Item keys.
const KAZORDOON_ARCHWAY: [&str; 2] = ["oteryn:item.tibia.i1125", "oteryn:item.tibia.i1126"];

// Helheim staircase landings are non-solid decorations. The stair heads own the floor-change masks.
const HELHEIM_STAIR_LANDINGS: [&str; 2] = ["oteryn:item.tibia.i6910", "oteryn:item.tibia.i6916"];

/// Whether the catalogue says the entry `key` names changes floors and can be walked onto: the
/// compiler routes stairs and holes to Item entries that production definitions leave without a
/// solidity fact, and a solid floor-change object (`SOLID_FLOOR_CHANGE`) is not one of them.
fn walkable_floor_change(key: &str) -> bool {
    palette_appearance(key).is_some_and(|id| {
        palette_mask(Family::Item, key) != 0 && SOLID_FLOOR_CHANGE.binary_search(&id).is_err()
    })
}

/// The `border` Terrain records whose catalogue `walkable` fact is not KNOWN true (ascending
/// Tibia appearance ids; kept equal to `content/world/terrain` by a test): shorelines, cliffs and
/// other borders that must keep blocking when the bundle states no solidity for them.
const UNWALKABLE_BORDERS: &[u16] = &[
    439, 440, 441, 442, 443, 444, 445, 446, 447, 448, 449, 450, 568, 569, 570, 4633, 4634, 4635,
    4636, 4637, 4638, 4639, 4640, 4641, 4642, 4643, 4644, 4645, 4646, 4647, 4648, 4649, 4650, 4651,
    4652, 6562, 6563, 6627, 6628, 6629, 6630, 6631, 6632, 6633, 6634, 6635, 6636, 6637, 6638, 6639,
    6640, 6641, 6642, 6643, 6644, 6645, 6646, 6647, 6648, 6649, 6650, 6651, 6652, 6653, 6654, 6655,
    6656, 6657, 6658, 6659, 6660, 6661, 6662, 6663, 6664, 6665, 6666, 6667, 6668, 6669, 6670, 6671,
    6672, 6673, 6674, 6675, 6676, 6677, 6678, 6679, 6680, 6681, 6682, 6687, 6688, 6689, 6690, 6691,
    6692, 6693, 6694, 7186, 8317, 8318, 11337, 11349, 11350, 11351, 11516, 11518, 11519, 11520,
    11522, 11523, 11524, 11525, 11527, 11528, 11531, 11534, 11535, 11536, 11537, 11538, 12583,
    12584, 12585, 12586, 12587, 12588, 12589, 12590, 12591, 12592, 12593, 12594, 15597, 15598,
    15599, 15600, 15605, 15606, 15607, 15608, 15612, 15613, 15614, 15615, 15876, 15877, 15886,
    15887, 20168, 21159, 21265, 21266, 21267, 21268, 21269, 21270, 21271, 21272, 21273, 21274,
    21276, 21277, 21278, 21279, 21964, 24889, 24898, 24899, 25643, 26143, 28854, 28912, 30614,
    30615, 31171, 31172, 31173, 31174, 31175, 31176, 31177, 31178, 31179, 31180, 31181, 31182,
    31454, 31455, 31456, 31457, 31458, 31459, 31460, 31461, 32418, 32572, 32726, 38112, 38113,
    38115, 38116, 38117, 38118, 38119, 38120, 38121, 38122, 38123, 38124, 38125, 38126, 38127,
    38128, 38129, 38130, 38131, 38132, 38133, 38134, 38135, 38136, 38137, 38138, 38140, 38141,
    38142, 38143, 38144, 38724, 38725, 38726, 38727, 38728, 38729, 38730, 38731, 38732, 38733,
    38734, 38735,
];

/// Whether the Item's routed Terrain facts allow passage when Item solidity is absent.
/// The base tile's ground already decides whether it can be walked on. A border
/// needs a walkable catalogue entry, and a wall needs an explicit walkable fact.
fn terrain_allows_item_passage(entry: &PaletteEntry) -> bool {
    let Some(terrain) = entry.terrain.as_ref() else {
        return false;
    };
    match terrain.kind {
        TerrainKind::Ground => true,
        TerrainKind::Border => {
            terrain.walkable != Some(false)
                && palette_appearance(&entry.key)
                    .is_some_and(|id| UNWALKABLE_BORDERS.binary_search(&id).is_err())
        }
        TerrainKind::Wall => terrain.walkable == Some(true),
        _ => false,
    }
}

fn palette_facts(
    entry: &PaletteEntry,
    item: &impl Fn(&str) -> Option<ItemDefinition>,
) -> Result<PaletteFacts, FactsRefusal> {
    let reference = entry
        .id
        .checked_add(1)
        .and_then(NonZeroU32::new)
        .ok_or(FactsRefusal::ItemReference)?;
    let mut facts = EntryFacts {
        definition: MapDefinition::Terrain(reference),
        terrain_kind: entry.terrain.as_ref().map(|terrain| terrain.kind),
        appearance_id: view::appearance_id(
            &entry.key,
            palette_appearance(&entry.key).map(u32::from),
        ),
        blocks_projectile: entry.terrain.is_some_and(|terrain| {
            terrain
                .blocks_projectile
                .unwrap_or(terrain.kind == TerrainKind::Wall)
        }),
        pickupable: false,
        bound: false,
        count: 1,
        sub_type: 0,
    };
    // Crystal 201189f src/items/items.cpp:233 applies unpass to every layer,
    // including Soulpit's non-wall static decorations and blocked ground.
    let wall_blocks = entry
        .terrain
        .is_some_and(|terrain| terrain.kind == TerrainKind::Wall && terrain.walkable != Some(true));
    let mut solid = entry
        .terrain
        .as_ref()
        .is_some_and(|terrain| terrain.walkable == Some(false));
    let appearance = u32::from(facts.appearance_id);
    let closed = super::door_registry::closed_of(appearance).unwrap_or(appearance);
    let mut door = PaletteDoor::No;
    let static_surface = crate::content::qualified_static_surface(&entry.key);
    if let Some(surface) = static_surface {
        let terrain = match surface.ground {
            Some((walkable, speed)) => oteryn_world_bundle::bundle::Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(walkable),
                ground_speed: Some(speed),
                blocks_projectile: Some(surface.blocks_projectile),
            },
            None => oteryn_world_bundle::bundle::Terrain {
                kind: TerrainKind::Common,
                walkable: None,
                ground_speed: None,
                blocks_projectile: Some(surface.blocks_projectile),
            },
        };
        if entry.family != Family::Terrain
            || entry.terrain != Some(terrain)
            || crate::content::static_surface_definition_id(&entry.key) != Some(entry.id)
        {
            return Err(FactsRefusal::ItemReference);
        }
        solid = surface.block_solid;
        facts.blocks_projectile = surface.blocks_projectile;
    }
    if entry.family == Family::Item {
        let definition = item(&entry.key)
            .filter(|definition| definition.reference == reference)
            .ok_or(FactsRefusal::ItemReference)?;
        facts.definition = MapDefinition::Item(reference);
        facts.blocks_projectile = entry
            .terrain
            .and_then(|terrain| terrain.blocks_projectile)
            .unwrap_or(
                definition.blocks_projectile
                    || entry
                        .terrain
                        .is_some_and(|terrain| terrain.kind == TerrainKind::Wall),
            );
        facts.pickupable = definition.pickupable;
        // The WorldObject record for Crystal's ladder 1968 states blocks_movement=false.
        // It is a use ladder and has no native Item solidity profile to carry that fact.
        solid = definition
            .solid
            .or_else(|| (entry.key == "oteryn:item.tibia.i1968").then_some(false))
            .unwrap_or_else(|| {
                entry.key != CURSED_CRYSTAL_STAIR
                    && entry.key != FACELESS_BANE_RETURN_CARPET
                    && !KAZORDOON_ARCHWAY.contains(&entry.key.as_str())
                    && !HELHEIM_STAIR_LANDINGS.contains(&entry.key.as_str())
                    && !walkable_floor_change(&entry.key)
                    && !terrain_allows_item_passage(entry)
                    && !WALKABLE_TRAVERSAL_FIXTURES.contains(&facts.appearance_id)
            });
        door = palette_door(&entry.key, appearance, closed, item);
    }
    let level = super::door_registry::level_door_of(closed);
    let quest = super::door_registry::quest_door_of(closed);
    let ground_speed = entry
        .terrain
        .filter(|terrain| terrain.kind == TerrainKind::Ground)
        .and_then(|terrain| terrain.ground_speed);
    Ok(PaletteFacts {
        ground_speed,
        static_surface: static_surface.is_some(),
        family: entry.family,
        id: entry.id,
        facts,
        solid: solid || wall_blocks,
        door,
        door_predicates: DoorPredicates {
            level: level.is_some(),
            quest: quest.is_some(),
            authored_open: level.or(quest) == Some(appearance),
        },
    })
}

/// Whether the Item palette key `key` is a qualified closed/locked door, and the facts of its
/// open counterpart, which `item` must serve. The content profile decides doorhood
/// (`item_type` Door); the Game-owned registry only pairs a door with its open item.
fn palette_door(
    key: &str,
    authored: u32,
    closed: u32,
    item: &impl Fn(&str) -> Option<ItemDefinition>,
) -> PaletteDoor {
    if !item(key).is_some_and(|definition| definition.door) {
        return PaletteDoor::No;
    }
    let Some(closed_key) = door::open_key(key, authored, closed) else {
        return PaletteDoor::Sealed;
    };
    let key = closed_key.as_str();
    let key_door = super::door_registry::key_door_of(closed);
    let Some(open) = key_door
        .map(|(open, _)| open)
        .or_else(|| super::door_registry::level_door_of(closed))
        .or_else(|| super::door_registry::quest_door_of(closed))
        .or_else(|| door::open_of(closed))
    else {
        return PaletteDoor::Sealed;
    };
    let Some(open_key) = door::open_key(key, closed, open) else {
        return PaletteDoor::Sealed;
    };
    let (closed_solid, closed_projectile) = super::door_registry::closed_collision(closed);
    if item(key).is_none_or(|definition| {
        definition.solid.unwrap_or(true) != closed_solid
            || definition.blocks_projectile != closed_projectile
    }) {
        return PaletteDoor::Sealed;
    };
    let Some(definition) = item(&open_key) else {
        return PaletteDoor::Sealed;
    };
    // Qualified facts only: an item the profile does not describe reads `solid: None` and
    // blocks projectiles, and must not pass as a walkable open doorway.
    if definition.solid != Some(false) || definition.blocks_projectile {
        return PaletteDoor::Sealed;
    }
    let face = |appearance, default_solid| {
        let key = door::open_key(key, closed, appearance)?;
        let definition = item(&key)?;
        let (solid, projectile) = super::door_registry::closed_collision(appearance);
        if definition.solid.or(default_solid) != Some(solid)
            || definition.blocks_projectile != projectile
        {
            return None;
        }
        Some(EntryFacts {
            definition: MapDefinition::Item(definition.reference),
            appearance_id: u16::try_from(appearance).ok()?,
            blocks_projectile: projectile,
            terrain_kind: None,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        })
    };
    let key_forms = super::door_registry::key_closed_forms(closed)
        .and_then(|(unlocked, locked)| Some([face(unlocked, None)?, face(locked, None)?]));
    let starts_open = authored != closed;
    // A shared ordinary pose loses the original variant once opened. Preserve
    // the placed appearance at revision zero and resolve the donor's first pair on close.
    let closes_to = if key_door.is_none() && door::open_of(closed) == Some(open) {
        super::door_registry::plain_closed_of(open).unwrap_or(closed)
    } else {
        closed
    };
    let close_pose = if closes_to != authored {
        let Some(pose) = face(closes_to, (closes_to == closed).then_some(true)) else {
            return PaletteDoor::Sealed;
        };
        Some(pose)
    } else {
        None
    };
    PaletteDoor::Pair {
        close_pose,
        starts_open,
        closed_solid,
        key_door: key_door.is_some(),
        key_forms,
        locked: key_door.is_some_and(|(_, locked)| locked),
        open: EntryFacts {
            definition: MapDefinition::Item(definition.reference),
            terrain_kind: None,
            appearance_id: view::appearance_id(
                &open_key,
                palette_appearance(&open_key).map(u32::from),
            ),
            blocks_projectile: definition.blocks_projectile,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        },
        open_solid: false,
    }
}

impl MapFacts for BundleFacts {
    fn base_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        self.flat_ground_pushable(pos, ordinal, id, depths, definition)
    }

    fn base_ground_speed(&self, pos: TilePos, tile: TileView<'_>) -> u16 {
        self.callbacks.lock().map_or(0, |callbacks| {
            self.projected_base_ground_speed(&callbacks, pos, tile)
        })
    }
    fn phase_tile(&self, pos: TilePos) -> Result<Option<view::ComposedTile>, view::ViewError> {
        Ok(self
            .callbacks
            .lock()
            .map_err(|_| view::ViewError::MissingFacts)?
            .phase_composition(pos, self))
    }
    fn movement_item(&self, id: u64) -> Option<(TilePos, EntryId)> {
        self.callbacks.lock().ok()?.movement_item(id)
    }
    fn movement_items(&self, pos: TilePos) -> Vec<view::ComposedEntry> {
        self.callbacks
            .lock()
            .ok()
            .and_then(|s| s.movement_items.get(&pos).cloned())
            .unwrap_or_default()
    }
    fn base_text(&self, key: u64) -> Option<&str> {
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()?;
        self.placements[found].1.attrs.text.as_deref()
    }
    fn base_entry(&self, pos: TilePos, ordinal: u8, id: u32) -> Option<EntryFacts> {
        if let Some((_, facts)) = self
            .callbacks
            .lock()
            .ok()?
            .changed
            .get(&placement_key(pos, ordinal)?)
        {
            return Some(*facts);
        }
        if let Some(entry) = self.callbacks.lock().ok()?.phase_entry(pos, ordinal) {
            return entry;
        }
        let rotations = self.rotations.lock().ok()?;
        self.entry(pos, ordinal, id, None, &rotations)
    }

    fn added_entry(&self, _item: &AddedItem) -> Option<EntryFacts> {
        None
    }

    fn house_tile(&self, pos: TilePos) -> bool {
        self.houses
            .binary_search_by_key(&pos, |(tile, _)| *tile)
            .is_ok()
    }

    fn base_hidden(&self, key: u64) -> bool {
        self.callbacks
            .lock()
            .map_or(true, |s| s.hidden.contains(&key))
    }

    fn object_revision(&self, placement_key: u64) -> u64 {
        if let Ok(s) = self.callbacks.lock()
            && let Some((r, _)) = s.changed.get(&placement_key)
        {
            return *r;
        }
        if let Ok(s) = self.callbacks.lock()
            && let Some(revision) = s.phase_revision(placement_key)
        {
            return revision;
        }
        self.rotations.lock().map_or(u64::MAX, |states| {
            states.get(&placement_key).map_or_else(
                || self.doors.revision(placement_key),
                |(revision, _)| *revision,
            )
        })
    }
}

/// [`BundleFacts`] with the door states of one read ([`BundleFacts::pinned`]).
pub struct PinnedFacts<'a> {
    callbacks: Option<Arc<CallbackStates>>,
    facts: &'a BundleFacts,
    doors: DoorStates,
    rotations: Option<Arc<RotationStates>>,
}

impl MapFacts for PinnedFacts<'_> {
    fn base_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        self.facts
            .flat_ground_pushable(pos, ordinal, id, depths, definition)
    }

    fn base_ground_speed(&self, pos: TilePos, tile: TileView<'_>) -> u16 {
        self.callbacks.as_ref().map_or(0, |callbacks| {
            self.facts.projected_base_ground_speed(callbacks, pos, tile)
        })
    }
    fn phase_tile(&self, pos: TilePos) -> Result<Option<view::ComposedTile>, view::ViewError> {
        Ok(self
            .callbacks
            .as_ref()
            .ok_or(view::ViewError::MissingFacts)?
            .phase_composition(pos, self.facts))
    }
    fn movement_item(&self, id: u64) -> Option<(TilePos, EntryId)> {
        self.callbacks.as_ref()?.movement_item(id)
    }
    fn movement_items(&self, pos: TilePos) -> Vec<view::ComposedEntry> {
        self.callbacks
            .as_ref()
            .and_then(|s| s.movement_items.get(&pos).cloned())
            .unwrap_or_default()
    }
    fn base_text(&self, key: u64) -> Option<&str> {
        self.facts.base_text(key)
    }
    fn base_entry(&self, pos: TilePos, ordinal: u8, id: u32) -> Option<EntryFacts> {
        if let Some((_, facts)) = self
            .callbacks
            .as_ref()?
            .changed
            .get(&placement_key(pos, ordinal)?)
        {
            return Some(*facts);
        }
        if let Some(entry) = self.callbacks.as_ref()?.phase_entry(pos, ordinal) {
            return entry;
        }
        self.facts.entry(
            pos,
            ordinal,
            id,
            Some(&self.doors),
            self.rotations.as_deref()?,
        )
    }

    fn added_entry(&self, item: &AddedItem) -> Option<EntryFacts> {
        self.facts.added_entry(item)
    }

    fn house_tile(&self, pos: TilePos) -> bool {
        self.facts.house_tile(pos)
    }

    fn base_hidden(&self, key: u64) -> bool {
        self.callbacks
            .as_ref()
            .is_none_or(|s| s.hidden.contains(&key))
    }

    fn object_revision(&self, placement_key: u64) -> u64 {
        if let Some(s) = &self.callbacks
            && let Some((r, _)) = s.changed.get(&placement_key)
        {
            return *r;
        }
        if let Some(s) = &self.callbacks
            && let Some(revision) = s.phase_revision(placement_key)
        {
            return revision;
        }
        self.rotations.as_ref().map_or(u64::MAX, |states| {
            states.get(&placement_key).map_or_else(
                || {
                    self.facts
                        .doors
                        .revision_in(placement_key, Some(&self.doors))
                },
                |(revision, _)| *revision,
            )
        })
    }
}

#[cfg(test)]
mod house_base_tests;
#[cfg(test)]
mod pickup_tests;
#[cfg(test)]
#[path = "facts/source_static_tests.rs"]
mod source_static_tests;
#[cfg(test)]
mod terrain_collision_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::foundation::{ChannelId, WorldId};
    use crate::map::boot::{boot, tests as fixture};

    #[test]
    fn ape_city_monument_replacement_is_qualified_outside_the_palette() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let reference = NonZeroU32::new(3).expect("monument item");
        let definitions = |key: &str| match key {
            "oteryn:item.tibia.i4851" => Some(ItemDefinition {
                reference,
                solid: Some(true),
                blocks_projectile: true,
                pickupable: false,
                door: false,
            }),
            _ => fixture::items(key),
        };
        let facts = BundleFacts::palette(&bundle.manifest, definitions).expect("palette");
        assert_eq!(
            facts.override_blocks(EntryFacts {
                definition: MapDefinition::Item(reference),
                terrain_kind: None,
                appearance_id: 4851,
                blocks_projectile: true,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            }),
            Some(true)
        );
    }

    #[test]
    fn quest_routes_load_locked_doors_and_pick_action() {
        use crate::map::door::DoorUse;
        use oteryn_world_bundle::sector::{Item, Tile};

        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let mut facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let door_item = |key: &str| {
            let id = key
                .strip_prefix("oteryn:item.tibia.i")?
                .parse::<u32>()
                .ok()?;
            let open = matches!(id, 5099 | 5108 | 5112 | 7713 | 7716);
            Some(ItemDefinition {
                reference: NonZeroU32::new(id)?,
                solid: Some(!open),
                blocks_projectile: !open,
                pickupable: false,
                door: true,
            })
        };
        let mut push = |x, y, floor, appearance: u16, door| {
            let entry = PaletteEntry {
                key: format!("oteryn:item.tibia.i{appearance}"),
                family: Family::Item,
                id: u32::from(appearance) - 1,
                terrain: None,
            };
            let resolved = palette_facts(&entry, &door_item).expect("source appearance");
            facts.palette[3].facts.appearance_id = resolved.facts.appearance_id;
            facts.palette[3].door_predicates = resolved.door_predicates;
            facts.palette[3].door = door;
            facts.push(
                &bundle.manifest,
                &Sector {
                    floor,
                    sx: x / 32,
                    sy: y / 32,
                    tiles: vec![Tile {
                        x,
                        y,
                        flags: 0,
                        house: 0,
                        zones: Vec::new(),
                        items: vec![
                            Item {
                                palette: 0,
                                depth: 0,
                                attrs: Attrs::default(),
                            },
                            Item {
                                palette: 3,
                                depth: 0,
                                attrs: Attrs::default(),
                            },
                        ],
                    }],
                },
                &mut BTreeSet::new(),
            );
            placement_key(TilePos { x, y, floor }, 1).expect("placement")
        };
        let doors = [
            (32645, 31906, -3, 7714, 3800),
            (32600, 31926, -6, 7711, 3801),
            (32450, 31967, -10, 5106, 3802),
            (32452, 31972, -10, 5097, 3802),
            (32456, 31972, -10, 5097, 3802),
            (32457, 31966, -10, 5106, 3802),
            (32602, 31975, -14, 7714, 3802),
            (32603, 31975, -14, 7714, 3802),
            (32624, 31929, -3, 7714, 3802),
        ]
        .map(|(x, y, z, id, action)| {
            let closed = u32::from(id);
            let door = palette_door(
                &format!("oteryn:item.tibia.i{id}"),
                closed,
                closed,
                &door_item,
            );
            (push(x, y, z, id, door), action)
        });
        let level_door = push(
            33085,
            31650,
            -10,
            5111,
            palette_door("oteryn:item.tibia.i5111", 5111, 5111, &door_item),
        );
        let pick_tile = push(33081, 31651, -11, 355, PaletteDoor::No);
        facts.finish();

        for (key, action) in doors {
            assert_eq!(
                facts.doors().toggle(key, 0, false, 100, false),
                Some(DoorUse::Locked)
            );
            assert_eq!(
                facts.doors().use_key(key, 0, action + 1),
                Some(DoorUse::Locked)
            );
            assert_eq!(
                facts.doors().use_key(key, 0, action),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: true
                })
            );
        }
        assert_eq!(
            facts.doors().toggle(level_door, 0, false, 59, false),
            Some(DoorUse::Locked)
        );
        assert_eq!(
            facts.doors().toggle(level_door, 0, false, 60, false),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true
            })
        );
        let action = facts.terrain_tool_action(pick_tile).expect("pick target");
        assert_eq!(action, Some(101));
        let catalogue = crate::terrain_tools::crystal_core_bindings();
        let plan = crate::terrain_tools::dispatch(
            &catalogue,
            "oteryn:item.tibia.i3456",
            355,
            action,
            1_000,
        )
        .expect("source pick route");
        assert_eq!(plan.binding.transformed, 394);
        assert_eq!(plan.first_deadline_unix_ms, Some(301_000));
    }

    #[test]
    fn source_house_membership_keeps_adjacent_identities_and_refuses_ambiguity() {
        use oteryn_world_bundle::sector::Tile;
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let mut facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let tile = |x, house| Tile {
            x,
            y: 100,
            flags: 0,
            house,
            zones: Vec::new(),
            items: Vec::new(),
        };
        let at = |x| TilePos {
            x,
            y: 100,
            floor: -7,
        };
        let mut sector = Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![tile(100, 3437), tile(101, 3438), tile(102, 0)],
        };
        facts.push(&bundle.manifest, &sector, &mut BTreeSet::new());
        facts.finish();
        assert_eq!(facts.house_id(at(100)), Some(3437));
        assert_eq!(facts.house_id(at(101)), Some(3438));
        assert_eq!(facts.house_id(at(102)), None);
        assert_eq!(
            facts.house_id(TilePos {
                floor: -8,
                ..at(100)
            }),
            None
        );
        sector.tiles = vec![tile(100, 9999)];
        facts.push(&bundle.manifest, &sector, &mut BTreeSet::new());
        facts.finish();
        assert_eq!(facts.house_id(at(100)), None);
        assert!(facts.house_tile(at(100)));
        assert_eq!(facts.house_id(at(101)), Some(3438));
    }

    #[test]
    fn worldchg_thawing_added_identity_and_harvest_cas_survive_callback_reordering()
    -> Result<(), &'static str> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if matches!(key, "oteryn:item.tibia.i13842" | "oteryn:item.tibia.i13843") {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let one = BundleFacts::palette(&bundle.manifest, items).expect("facts");
        let two = BundleFacts::palette(&bundle.manifest, items).expect("facts");
        let pos = TilePos {
            x: 32255,
            y: 31079,
            floor: -5,
        };
        assert!(one.create_world_change_item(pos, 13842));
        let first = MapFacts::movement_items(&one, pos)[0];
        let view::EntrySource::Added(id) = first.source else {
            return Err("Added source");
        };
        assert!(two.create_movement_item(pos, 13842, 0, || true));
        let unrelated = MapFacts::movement_items(&two, pos)[0];
        assert!(two.create_world_change_item(pos, 13842));
        assert_eq!(MapFacts::movement_items(&two, pos)[1].source, first.source);
        assert_ne!(unrelated.source, first.source);
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13843),
            Some(true)
        );
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13843
        );
        assert_eq!(MapFacts::object_revision(&two, id.get()), 1);
        assert!(two.create_world_change_item(pos, 13842));
        assert_eq!(MapFacts::movement_items(&two, pos).len(), 2);
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13843
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13842),
            Some(false)
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 2, 13842),
            Some(true)
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13843),
            Some(true)
        );
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13842
        );
        assert_eq!(MapFacts::movement_items(&two, pos)[0], unrelated);
        Ok(())
    }

    #[test]
    fn srx3_house_effects_share_one_queue_but_never_cross_scope_or_generation() {
        use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
        let id = |n| {
            let mut id = [n; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id
        };
        let world = WorldId::decode(&id(1)).expect("world");
        let house = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(2),
        };
        let other_house = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(3),
        };
        let generation = ScopeOwnershipGeneration::new(1).expect("generation");
        let other_generation = ScopeOwnershipGeneration::new(2).expect("new generation");
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let private = TilePos {
            x: 300,
            y: 301,
            floor: -7,
        };
        assert!(facts.emit_movement_effect(private, 11));
        assert!(facts.emit_scoped_movement_effect(house, generation, private, 13));
        assert_eq!(facts.movement_effects_since(0), vec![(1, private, 11)]);
        assert_eq!(
            facts.scoped_movement_effects_since(house, generation, 0),
            vec![(2, private, 13)]
        );
        assert!(
            facts
                .scoped_movement_effects_since(house, generation, 2)
                .is_empty()
        );
        assert!(
            facts
                .scoped_movement_effects_since(other_house, generation, 0)
                .is_empty()
        );
        assert!(
            facts
                .scoped_movement_effects_since(house, other_generation, 0)
                .is_empty()
        );
        for _ in 0..512 {
            assert!(facts.emit_movement_effect(private, 11));
        }
        assert!(
            facts
                .scoped_movement_effects_since(house, generation, 0)
                .is_empty(),
            "scoped entries share the existing bounded queue eviction"
        );
        assert_eq!(facts.movement_effects_since(0).len(), 512);
    }

    #[test]
    fn world_change_item_is_added_without_an_effect() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if key == "oteryn:item.tibia.i13842" {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let facts = BundleFacts::palette(&bundle.manifest, items).expect("palette");
        let pos = TilePos {
            x: 32_255,
            y: 31_079,
            floor: -5,
        };
        assert!(facts.create_world_change_item(pos, 13_842));
        let entries = MapFacts::movement_items(&facts, pos);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].facts.appearance_id, 13_842);
        assert!(facts.movement_effects_since(0).is_empty());
        assert!(!facts.create_world_change_item(pos, 1));
        assert_eq!(MapFacts::movement_items(&facts, pos).len(), 1);
    }

    #[test]
    fn movement_item_removal_keeps_other_items_and_pinned_views() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if key == "oteryn:item.tibia.i435" || key == "oteryn:item.tibia.i13842" {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let facts = BundleFacts::palette(&bundle.manifest, items).expect("palette");
        let pos = TilePos {
            x: 32482,
            y: 32170,
            floor: -14,
        };
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        assert!(facts.create_movement_item(pos, 13842, 0, || true));
        let pinned = facts.pinned();
        let first = MapFacts::movement_items(&facts, pos)[0].source;
        let first_id = match first {
            view::EntrySource::Added(id) => Some(id),
            _ => None,
        }
        .expect("volatile sewer");
        assert!(!facts.remove_movement_item(pos, first_id.get(), 1));
        assert!(facts.remove_movement_item(pos, first_id.get(), 435));
        let remaining = MapFacts::movement_items(&facts, pos);
        assert_eq!(remaining.len(), 2);
        assert_ne!(remaining[0].source, first);
        assert_eq!(remaining[0].facts.appearance_id, 435);
        assert_eq!(remaining[1].facts.appearance_id, 13842);
        let second_id = match remaining[0].source {
            view::EntrySource::Added(id) => Some(id),
            _ => None,
        }
        .expect("volatile sewer");
        assert!(facts.remove_movement_item(pos, second_id.get(), 435));
        assert!(!facts.remove_movement_item(pos, second_id.get(), 435));
        assert_eq!(MapFacts::movement_items(&facts, pos).len(), 1);
        assert_eq!(MapFacts::movement_items(&pinned, pos).len(), 3);
        assert!(facts.movement_effects_since(0).is_empty());
    }

    #[test]
    fn qn5_feroxa_trap_counterparts_resolve_without_a_base_placement()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let items = |key: &str| {
            if matches!(key, "oteryn:item.tibia.i22059" | "oteryn:item.tibia.i22074") {
                let mut definition = fixture::items("item:coin")?;
                definition.pickupable = key.ends_with("22074");
                Some(definition)
            } else {
                fixture::items(key)
            }
        };
        let facts =
            BundleFacts::palette(&bundle.manifest, items).map_err(|error| format!("{error:?}"))?;
        let open = facts
            .movement_item_facts(22059)
            .ok_or("unplaced open trap counterpart")?;
        let closed = facts
            .movement_item_facts(22074)
            .ok_or("unplaced closed trap counterpart")?;
        assert!(!open.pickupable);
        assert!(closed.pickupable);
        Ok(())
    }

    #[test]
    fn gnome_daily_callback_replacements_resolve_without_a_base_placement()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let items = |key: &str| match key {
            "oteryn:item.tibia.i15800"
            | "oteryn:item.tibia.i19213"
            | "oteryn:item.tibia.i19379" => {
                let mut definition = fixture::items("item:coin")?;
                definition.pickupable = false;
                Some(definition)
            }
            _ => fixture::items(key),
        };
        let facts =
            BundleFacts::palette(&bundle.manifest, items).map_err(|error| format!("{error:?}"))?;
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .ok_or("placement")?;
        for appearance in [15800, 19213, 19379] {
            let replacement = facts
                .quest_callback_replacement(key, appearance)
                .ok_or_else(|| format!("unplaced quest callback replacement {appearance}"))?;
            assert_eq!(replacement.appearance_id, appearance);
            assert!(!replacement.pickupable);
        }
        Ok(())
    }

    #[test]
    fn terrain_tool_action_never_admits_a_dropped_teleport_or_unique_binding() {
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .expect("placement");
        let mut facts = BundleFacts::default();
        facts.placements.push((
            key,
            Placement {
                palette: 0,
                bound: true,
                fixed_reward: false,
                dropped: true,
                count: 1,
                sub_type: 0,
                attrs: Attrs {
                    action: Some(101),
                    ..Attrs::default()
                },
                pickup: Err(pickup::Ineligible::NotPickupable),
            },
        ));
        assert_eq!(facts.terrain_tool_action(key), None);
        facts.placements[0].1.dropped = false;
        assert_eq!(facts.terrain_tool_action(key), Some(Some(101)));
        facts.placements[0].1.attrs.unique = Some(1);
        assert_eq!(facts.terrain_tool_action(key), None);
    }

    #[test]
    fn terrain_projection_admits_only_the_bound_cask_pair_and_existing_pick_action() {
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .expect("placement");
        for (action, source, target, allowed) in [
            (40041, 4848, 3134, true),
            (40041, 4848, 4848, true),
            (40041, 3696, 3134, false),
            (40042, 4848, 3134, false),
            (40041, 4848, 5462, false),
            (101, 354, 394, true),
        ] {
            let before = EntryFacts {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                terrain_kind: None,
                appearance_id: source,
                blocks_projectile: false,
                pickupable: false,
                bound: true,
                count: 1,
                sub_type: 0,
            };
            let mut facts = BundleFacts::default();
            facts.palette.push(PaletteFacts {
                static_surface: false,
                family: Family::Item,
                id: 0,
                facts: before,
                ground_speed: None,
                solid: false,
                door: PaletteDoor::No,
                door_predicates: DoorPredicates::default(),
            });
            facts.placements.push((
                key,
                Placement {
                    palette: 0,
                    bound: true,
                    fixed_reward: false,
                    dropped: false,
                    count: 1,
                    sub_type: 0,
                    attrs: Attrs {
                        action: Some(action),
                        ..Attrs::default()
                    },
                    pickup: Err(pickup::Ineligible::NotPickupable),
                },
            ));
            assert_eq!(
                facts.install_terrain_state(
                    key,
                    1,
                    EntryFacts {
                        appearance_id: target,
                        ..before
                    }
                ),
                allowed,
                "action={action} source={source} target={target}"
            );
        }
    }

    fn item_solid(key: &str) -> bool {
        let entry = PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id: 0,
            terrain: None,
        };
        let definition = |_: &str| {
            Some(ItemDefinition {
                reference: NonZeroU32::MIN,
                solid: None,
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        };
        palette_facts(&entry, &definition).expect("facts").solid
    }

    #[test]
    fn mimar_holy_portal_is_walkable_without_an_item_profile() {
        assert!(!item_solid("oteryn:item.tibia.i25056"));
    }

    #[test]
    fn cursed_crystal_stair_inherits_the_source_collision_fact() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/world/objects/objects-06000-06499.json"
        ))
        .expect("WorldObject catalogue");
        let stair = source["records"]
            .as_array()
            .expect("WorldObject records")
            .iter()
            .find(|record| record["identity"]["key"] == "oteryn:world-object.tibia.i19387")
            .expect("Cursed Crystal stair");
        let blocks = &stair["collision"]["blocks_movement"];
        assert_eq!(blocks["state"], "KNOWN");
        assert_eq!(blocks["value"], false);
        assert!(!item_solid(CURSED_CRYSTAL_STAIR));
    }

    #[test]
    fn kazordoon_hideout_archway_inherits_the_source_collision_facts() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/world/objects/objects-00000-00499.json"
        ))
        .expect("WorldObject catalogue");
        let records = source["records"].as_array().expect("WorldObject records");
        for key in KAZORDOON_ARCHWAY {
            let object = key.replace(":item.", ":world-object.");
            let record = records
                .iter()
                .find(|record| record["identity"]["key"] == object)
                .expect("Kazordoon archway");
            let blocks = &record["collision"]["blocks_movement"];
            assert_eq!(blocks["state"], "KNOWN");
            assert_eq!(blocks["value"], false);
            assert!(!item_solid(key));
        }
    }

    #[test]
    fn helheim_stair_landings_inherit_source_collision() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/world/objects/objects-02000-02499.json"
        ))
        .expect("WorldObject catalogue");
        for key in HELHEIM_STAIR_LANDINGS {
            let appearance = key
                .strip_prefix("oteryn:item.tibia.")
                .expect("native item key");
            let expected = format!("oteryn:world-object.tibia.{appearance}");
            let landing = source["records"]
                .as_array()
                .expect("WorldObject records")
                .iter()
                .find(|record| record["identity"]["key"] == expected)
                .expect("Helheim landing");
            let blocks = &landing["collision"]["blocks_movement"];
            assert_eq!(blocks["state"], "KNOWN");
            assert_eq!(blocks["value"], false);
            assert!(!item_solid(key));
        }
    }

    #[test]
    fn item_transform_rotation_refuses_house_custody_bound_and_pickupable_items() {
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        let pos = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        let key = placement_key(pos, 1).expect("key");
        let before = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 2358,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let after = EntryFacts {
            appearance_id: 2359,
            ..before
        };
        for (house, before, after) in [
            (true, before, after),
            (
                false,
                EntryFacts {
                    bound: true,
                    ..before
                },
                after,
            ),
            (
                false,
                EntryFacts {
                    pickupable: true,
                    ..before
                },
                after,
            ),
            (
                false,
                before,
                EntryFacts {
                    pickupable: true,
                    ..after
                },
            ),
            (
                false,
                before,
                EntryFacts {
                    blocks_projectile: true,
                    ..after
                },
            ),
            (false, EntryFacts { count: 2, ..before }, after),
            (
                false,
                EntryFacts {
                    sub_type: 7,
                    ..before
                },
                after,
            ),
        ] {
            let mut facts = BundleFacts::default();
            if house {
                facts.houses.push((pos, 1));
            }
            assert_eq!(
                facts.rotate_base(key, 0, before, after),
                UseDisposition::NothingToUse
            );
            assert_eq!(facts.object_revision(key), 0);
            assert!(facts.rotations.lock().expect("states").is_empty());
        }
    }

    /// A solid floor-change object keeps blocking; a plain item without the fact blocks too.
    #[test]
    fn solid_floor_change_objects_without_a_solidity_fact_block() {
        for key in SOLID_FLOOR_CHANGE {
            assert!(item_solid(&format!("oteryn:item.tibia.i{key}")), "{key}");
        }
        assert!(item_solid("oteryn:item.tibia.i100"));
        assert!(!item_solid("oteryn:item.tibia.i1950"));
        assert!(!item_solid("oteryn:item.tibia.i293"));
    }

    #[test]
    fn ghostship_ladder_1968_is_walkable_without_an_item_solidity_profile() {
        let ladder = "oteryn:item.tibia.i1968";
        let (bytes, bundle) = fixture::bundle_with_items(ladder, "item:coin");
        let base = crate::map::load(&bytes, &bundle).expect("base map");
        let pins = crate::map::boot::BootPins {
            map_revision: super::super::overlay::map_revision(&base),
            bundle,
            start: TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        };
        let world_id = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel_id = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let landing = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        for (solid, enterable) in [(None, true), (Some(true), false)] {
            let world = boot(&bytes, &pins, world_id, channel_id, |key| {
                if key == ladder {
                    fixture::items("item:box").map(|definition| ItemDefinition {
                        solid,
                        ..definition
                    })
                } else {
                    fixture::items(key)
                }
            })
            .expect("bundle with ladder");
            assert_eq!(
                world.enterable(landing),
                enterable,
                "profile solidity {solid:?}"
            );
        }
    }

    /// An Item entry routed to a `ground` Terrain record, or to a `border` the terrain catalogue
    /// proves walkable, does not block without a solidity fact (BOOT_WORLD_BUNDLE_REFUSED on the
    /// real World, where every ground is an Item key); an unwalkable or unknown border, a wall,
    /// any other Terrain kind and a stated solidity keep blocking.
    #[test]
    fn terrain_routed_grounds_and_walkable_borders_without_a_solidity_fact_do_not_block() {
        let facts = |key: &str, kind: Option<TerrainKind>, walkable: Option<bool>| {
            let solid = |solid: Option<bool>| {
                let entry = PaletteEntry {
                    key: key.into(),
                    family: Family::Item,
                    id: 0,
                    terrain: kind.map(|kind| oteryn_world_bundle::bundle::Terrain {
                        kind,
                        walkable,
                        ground_speed: (kind == TerrainKind::Ground).then_some(150),
                        blocks_projectile: None,
                    }),
                };
                let definition = move |_: &str| {
                    Some(ItemDefinition {
                        reference: NonZeroU32::MIN,
                        solid,
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                };
                palette_facts(&entry, &definition).expect("facts").solid
            };
            assert!(solid(Some(true)), "stated solid {key} {kind:?}");
            solid(None)
        };
        let ground = Some(TerrainKind::Ground);
        let border = Some(TerrainKind::Border);
        assert!(
            !facts("oteryn:item.tibia.i4408", ground, Some(true)),
            "ground"
        );
        assert!(
            !facts("oteryn:item.tibia.i1109", border, None),
            "walkable border"
        );
        // The catalogue says these borders are not walkable: they keep blocking.
        for id in [30614, 4633, 439] {
            let key = format!("oteryn:item.tibia.i{id}");
            assert!(facts(&key, border, None), "unwalkable border {id}");
        }
        assert!(
            facts("oteryn:item.tibia.i1109", border, Some(false)),
            "stated unwalkable"
        );
        assert!(
            facts("item:border", border, None),
            "border without a catalogue id"
        );
        for kind in [
            TerrainKind::Wall,
            TerrainKind::Roof,
            TerrainKind::Field,
            TerrainKind::Common,
        ] {
            assert!(
                facts("oteryn:item.tibia.i4408", Some(kind), None),
                "{kind:?}"
            );
        }
        assert!(facts("oteryn:item.tibia.i4408", None, None), "plain item");
    }

    #[test]
    fn a_walkable_wall_layer_does_not_block_an_authored_transition() {
        for (key, family) in [
            ("oteryn:item.tibia.i11553", Family::Item),
            ("oteryn:terrain.tibia.i11553", Family::Terrain),
        ] {
            let mut facts = BundleFacts::default();
            for (walkable, solid) in [
                (Some(true), None),
                (Some(false), None),
                (None, None),
                (Some(true), Some(true)),
            ] {
                let entry = PaletteEntry {
                    key: key.into(),
                    family,
                    id: 0,
                    terrain: Some(oteryn_world_bundle::bundle::Terrain {
                        kind: TerrainKind::Wall,
                        walkable,
                        ground_speed: None,
                        blocks_projectile: None,
                    }),
                };
                let entry = palette_facts(&entry, &|_| {
                    Some(ItemDefinition {
                        reference: NonZeroU32::MIN,
                        solid,
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                })
                .expect("qualified wall layer");
                facts.palette.push(entry);
            }
            assert!(!facts.blocks(0), "{key}");
            assert!(facts.blocks(1), "{key}");
            assert!(facts.blocks(2), "{key}");
            if family == Family::Item {
                assert!(facts.blocks(3), "{key}");
            }
        }
    }

    /// The unwalkable-border list equals the terrain catalogue's `border` records whose
    /// `walkable` fact is not KNOWN true.
    #[test]
    fn unwalkable_border_list_matches_content() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|root| root.join("workspace-boundaries.toml").is_file())
            .expect("workspace root")
            .join("content/world/terrain");
        let (mut found, mut borders) = (Vec::new(), 0);
        for entry in std::fs::read_dir(dir).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !(name.starts_with("terrain-") && name.ends_with(".json")) {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            for record in value["records"].as_array().expect("records") {
                if record["kind"]["value"] != "border" {
                    continue;
                }
                borders += 1;
                let walkable = &record["walkable"];
                if walkable["state"] == "KNOWN" && walkable["value"] == true {
                    continue;
                }
                let key = record["identity"]["key"].as_str().expect("key");
                found.push(
                    key.rsplit_once(".i")
                        .expect("id")
                        .1
                        .parse::<u16>()
                        .expect("n"),
                );
            }
        }
        found.sort_unstable();
        assert!(borders > found.len(), "borders {borders}");
        assert_eq!(found.as_slice(), UNWALKABLE_BORDERS);
    }

    /// The solid list equals the JSON catalogue's `blocks_movement` floor-change objects.
    #[test]
    fn solid_floor_change_list_matches_content() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|root| root.join("workspace-boundaries.toml").is_file())
            .expect("workspace root")
            .join("content/world/objects");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !(name.starts_with("objects-") && name.ends_with(".json")) {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            for record in value["records"].as_array().expect("records") {
                let blocks = &record["collision"]["blocks_movement"];
                if record["floor_change"]["state"] == "KNOWN"
                    && blocks["state"] == "KNOWN"
                    && blocks["value"] == true
                {
                    let key = record["identity"]["key"].as_str().expect("key");
                    found.push(
                        key.rsplit_once(".i")
                            .expect("id")
                            .1
                            .parse::<u16>()
                            .expect("n"),
                    );
                }
            }
        }
        found.sort_unstable();
        assert_eq!(found.as_slice(), SOLID_FLOOR_CHANGE);
    }

    /// Production item definitions carry no solidity fact: a stair routed to an Item entry is
    /// still walkable through its catalogue floor change, a box without the fact still blocks.
    #[test]
    fn floor_change_items_without_a_solidity_fact_are_walkable() {
        let (bytes, load) = fixture::floor_bundle();
        let unknown = |key: &str| {
            fixture::floor_items(key).map(|definition| ItemDefinition {
                solid: None,
                ..definition
            })
        };
        let world = boot(
            &bytes,
            &fixture::floor_pins(load),
            WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).expect("id"),
            ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]).expect("id"),
            unknown,
        )
        .expect("boot");
        let at = |x, floor| TilePos { x, y: 0, floor };
        assert!(world.enterable(at(1, -8)), "east stair");
        assert!(!world.enterable(at(1, -7)), "box");
    }
}

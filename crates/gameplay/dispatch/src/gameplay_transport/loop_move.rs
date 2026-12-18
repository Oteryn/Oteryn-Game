//! ITEM-LOOP-1 (CP D1438): the production item loop of command 9 and its views.
//!
//! - **Moves.** [`move_loop_item`] decides the Channel half of one [`LoopMove`] under the spell
//!   lane and the runtime lock: a living actor with no pending spell commit, the Channel content
//!   pin of the active generation and, for a bundle World, the actor's native position. A pickup
//!   names the Ground cell the map view shows the item on and must be in reach (Chebyshev
//!   distance <= 1 on the actor's floor), as must a drop's cell, which must also be a base tile.
//!   The loop owner (`durability::item_loop_move`) decides the rest in one transaction.
//! - **Ground view.** The loop Ground items of the Channel are read from the item owner into a
//!   [`LoopGroundCache`], which every committed drop or pickup invalidates; the map view
//!   (domain 17) shows them over the bundle map, each with its definition's facts. An item whose
//!   `map_revision` is not the bundle's, or whose definition the pinned index does not name, is
//!   not shown. A failed durable read fails the map view closed.
//! - **Containers (capability 14).** [`observe_container`] reads carried containers and proven
//!   Ground container trees within one tile on the actor's floor, under the Channel lane.

mod capture_pickup;
mod dreamer_ring;
pub(super) mod elemental_arrival;
mod floor_assembly;
mod ground_add;
mod ground_teleport;
mod house_container;
#[cfg(test)]
pub(super) use house_container::{HOUSE_MOVE_COMMIT_FAULT, HouseMoveCommitFault};
#[path = "loop_map_pickup.rs"]
pub(super) mod map_pickup;
mod map_sources;
mod parchment;
mod seed_drop;

use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use super::container_view::ContainerObservation;
use super::equipment_move::native_for_move;
use super::item_move::{LoopMove, LoopMoveRefusal, LoopMoveReplay, LoopMoveResult, LoopTarget};
use super::item_ref_admission::{
    NativeItemWeights, definition_ref, generation_item_facts, pinned_index,
};
use super::item_view::{ItemKey, ViewItem};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_loop_move::{
    ItemLoopContent, LoopDestination, LoopGround, LoopMoveRequest,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, ItemDefinitionFacts};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use crate::map::WorldBase;
use crate::map::overlay::{AddedItem, ChannelOverlay, EntryId, TilePos, map_revision};
use crate::map::view::{self, EntryFacts, MapFacts};
use oteryn_protocol_oteryn::container_tree::MAX_CONTAINER_VIEW_ENTRIES;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

/// D1211: the loop decides every touched definition from this exact admitted native generation.
impl ItemLoopContent for NativeItemWeights<'_> {
    fn npc_outfit_content(&self) -> Option<&crate::content::native_gameplay::NativeGameplayState> {
        Some(self.0)
    }
    fn loop_content_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        elemental_arrival::corpse_facts(self.0, definition)
            .or_else(|| generation_item_facts(self.0, definition).ok())
    }
    fn loop_ground_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts(self.0, definition)
            .ok()
    }
    fn loop_native_corpse_facts(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        use crate::content::ReferenceItemField;
        use crate::content::native_gameplay::{NativeItemDestination, NativeItemStackClass};
        if !matches!(
            definition.production_key.as_str(),
            "oteryn:item.tibia.i8139"
                | "oteryn:item.tibia.i8140"
                | "oteryn:item.tibia.i8141"
                | "oteryn:item.tibia.i8106"
        ) && !crate::durability::item_loop_move::rat_drag_stage(&definition.production_key)
        {
            return None;
        }
        let mut facts = generation_item_facts(self.0, definition).ok()?;
        let policy = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)?;
        let record = policy.record();
        if record.admission.stack_class != NativeItemStackClass::NonStackable
            || !record
                .admission
                .legal_destinations
                .contains(&NativeItemDestination::Ground)
            || !matches!(&record.semantics.physical, ReferenceItemField::Known(physical)
                if physical.movable==ReferenceItemField::Known(true) && physical.pickupable==ReferenceItemField::Known(false))
        {
            return None;
        }
        // The native corpse receipt, not portable admission, proves this whole
        // Ground body. Unknown physical facts never acquire a stack class.
        facts.stack = crate::durability::item_transfer::ItemStackClass::NonStackable;
        Some(facts)
    }
    fn loop_definition(&self, reference: u32) -> Option<TypedDefinitionRef> {
        let (key, revision) = self
            .0
            .item_index()?
            .definition_at(std::num::NonZeroU32::new(reference)?)?;
        Some(TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: revision.into(),
        })
    }
    fn is_quiver(&self, definition: &TypedDefinitionRef) -> bool {
        definition.family == "Item"
            && matches!(
                definition.production_key.as_str(),
                "oteryn:item.tibia.i35562"
                    | "oteryn:item.tibia.i35848"
                    | "oteryn:item.tibia.i35849"
                    | "oteryn:item.tibia.i35524"
                    | "oteryn:item.tibia.i36666"
                    | "oteryn:item.tibia.i39150"
                    | "oteryn:item.tibia.i39160"
                    | "oteryn:item.tibia.i45644"
            )
            && self.loop_facts(definition).is_some()
    }
    fn is_ammunition(&self, definition: &TypedDefinitionRef) -> bool {
        self.0
            .item_policy(&definition.production_key, &definition.revision_ref)
            .is_some_and(|p| {
                matches!(
                    p.record().authoring.ranged,
                    Some(crate::content::ProjectV2RangedWeapon::Ammunition { .. })
                )
            })
    }
    fn managed_item_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<oteryn_gameplay_items::quick_loot::LootCategory> {
        use crate::content::{
            ReferenceEquipmentSlot as Slot, ReferenceItemConsumption as Consume,
            ReferenceItemField::Known, ReferenceItemType, ReferenceWeaponType as Weapon,
        };
        use oteryn_gameplay_items::quick_loot::LootCategory as Category;
        if crate::durability::item_loop_move::is_loot_coin(definition) {
            return Some(Category::Gold);
        }
        if self.is_quiver(definition) {
            return Some(Category::Quiver);
        }
        let policy = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)?;
        let item = policy.record();
        let semantics = &item.semantics;
        if let Known(weapon) = &semantics.weapon
            && let Known(kind) = weapon.weapon_type
        {
            return Some(match kind {
                Weapon::Ammunition => Category::Ammunition,
                Weapon::Axe => Category::Axe,
                Weapon::Club => Category::Club,
                Weapon::Distance => Category::DistanceWeapon,
                Weapon::Fist => Category::FistWeapon,
                Weapon::Shield | Weapon::Spellbook => Category::Shield,
                Weapon::Sword => Category::Sword,
                Weapon::Wand => Category::Wand,
            });
        }
        if let Known(equipment) = &semantics.equipment
            && let Known(patterns) = &equipment.patterns
            && let Some(category) = patterns
                .iter()
                .find_map(|pattern| match pattern.primary_slot {
                    Known(Slot::Head) => Some(Category::Helmet),
                    Known(Slot::Amulet) => Some(Category::Necklace),
                    Known(Slot::Container) => Some(Category::Containers),
                    Known(Slot::Torso) => Some(Category::Armor),
                    Known(Slot::Legs) => Some(Category::Legs),
                    Known(Slot::Feet) => Some(Category::Boots),
                    Known(Slot::Ring) => Some(Category::Ring),
                    Known(Slot::Shield) => Some(Category::Shield),
                    _ => None,
                })
        {
            return Some(category);
        }
        if let Known(consumption) = &semantics.consumption {
            return Some(match consumption {
                Consume::Food(_) => Category::Food,
                Consume::Potion(_) => Category::Potion,
            });
        }
        if matches!(semantics.container, Known(_)) {
            return Some(Category::Containers);
        }
        if matches!(&semantics.classification, Known(kind) if kind.item_type == Known(ReferenceItemType::Rune))
        {
            return Some(Category::Rune);
        }
        let taxonomy = item.authoring.taxonomy.as_ref()?;
        match taxonomy.primary.to_ascii_lowercase().as_str() {
            "amulets and necklaces" => Some(Category::Necklace),
            "ammunition" => Some(Category::Ammunition),
            "armors" => Some(Category::Armor),
            "axe weapons" => Some(Category::Axe),
            "boots" => Some(Category::Boots),
            "club weapons" | "clavas" => Some(Category::Club),
            "containers" => Some(Category::Containers),
            "creature products" => Some(Category::CreatureProduct),
            "decoration" | "decorations" => Some(Category::Decoration),
            "distance weapons" | "armas de arremesso" => Some(Category::DistanceWeapon),
            "fist fighting weapons" => Some(Category::FistWeapon),
            "food" => Some(Category::Food),
            "helmets" => Some(Category::Helmet),
            "legs" => Some(Category::Legs),
            "potions" => Some(Category::Potion),
            "quivers" => Some(Category::Quiver),
            "rings" => Some(Category::Ring),
            "runes" | "attack runes" | "healing runes" | "support runes" => Some(Category::Rune),
            "shields" | "spellbooks" => Some(Category::Shield),
            "sword weapons" => Some(Category::Sword),
            "tools" => Some(Category::Tools),
            "valuables" => Some(Category::Valuables),
            "wands" | "rods" => Some(Category::Wand),
            _ => None,
        }
    }

    fn loot_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> oteryn_gameplay_items::quick_loot::LootCategory {
        use oteryn_gameplay_items::quick_loot::LootCategory;
        if crate::durability::item_loop_move::is_loot_coin(definition) {
            return LootCategory::Gold;
        }
        let Some(policy) = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)
        else {
            return LootCategory::Other;
        };
        if let Some(taxonomy) = &policy.record().authoring.taxonomy {
            match taxonomy.primary.to_ascii_lowercase().as_str() {
                "creature products" => return LootCategory::CreatureProduct,
                "potions" | "food" | "runes" | "attack runes" | "healing runes"
                | "support runes" | "ammunition" => return LootCategory::Consumable,
                "armors"
                | "helmets"
                | "legs"
                | "boots"
                | "rings"
                | "amulets and necklaces"
                | "shields"
                | "spellbooks"
                | "quivers"
                | "sword weapons"
                | "axe weapons"
                | "club weapons"
                | "distance weapons"
                | "fist fighting weapons"
                | "wands"
                | "rods"
                | "armas de arremesso"
                | "clavas" => return LootCategory::Equipment,
                _ => {}
            }
        }
        use crate::content::ReferenceItemField;
        if matches!(
            policy.record().semantics.equipment,
            ReferenceItemField::Known(_)
        ) {
            return LootCategory::Equipment;
        }
        if self.is_ammunition(definition) {
            return LootCategory::Consumable;
        }
        LootCategory::Other
    }
}

/// The loop Ground items of one Channel as a map overlay over the bundle base, with the facts
/// the map view shows each with.
#[derive(Debug)]
pub struct LoopGroundOverlay {
    overlay: ChannelOverlay,
    facts: HashMap<[u8; 16], EntryFacts>,
    ordinals: HashMap<[u8; 16], u64>,
    native_pickup_cells: HashMap<[u8; 16], Vec<u8>>,
    ground_corpses: HashSet<[u8; 16]>,
    player_corpses: HashSet<[u8; 16]>,
    field_pin: ([u8; 32], [u8; 32], u64),
    taken_sources: std::collections::BTreeSet<u64>,
    ground_push_definition: Option<NonZeroU32>,
    seal_reset_at: Option<std::time::Instant>,
}

impl LoopGroundOverlay {
    pub(super) fn appearance(&self, item: [u8; 16]) -> Option<u32> {
        self.facts
            .get(&item)
            .map(|entry| u32::from(entry.appearance_id))
    }

    fn build_with_native(
        base: Arc<WorldBase>,
        scope: crate::foundation::RuntimeScopeRefV1,
        index: &ItemDefinitionIndex,
        field_pin: ([u8; 32], [u8; 32], u64),
        mut items: Vec<crate::durability::item_loop_move::LoopGroundItem>,
        native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    ) -> Self {
        let ground_push_definition = native
            .filter(|native| {
                native.source_digest() == field_pin.0
                    && matches!(scope, crate::foundation::RuntimeScopeRefV1::Channel { .. })
            })
            .and_then(|native| {
                use crate::content::ReferenceItemField;
                use crate::durability::item_transfer::ItemStackClass;

                let key = "oteryn:item.tibia.i2904";
                let revision = index.revision(key)?;
                let definition = TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: revision.into(),
                };
                let reference = definition_ref(index, &definition)?;
                let facts =
                    oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts(
                        native,
                        &definition,
                    )
                    .ok()?;
                let record = native.item_policy(key, revision)?.record();
                (matches!(facts.stack, ItemStackClass::NonStackable)
                    && facts.container_capacity.is_none()
                    && matches!(&record.semantics.physical, ReferenceItemField::Known(physical)
                        if physical.pickupable == ReferenceItemField::Known(false))
                    && native.item_index()?.definition_ref("Item", key, revision)
                        == Some(reference))
                .then_some(reference)
            });
        items.sort_by_key(|item| item.stack_ordinal);
        let revision = map_revision(&base);
        let field_revision = sha256_revision(Sha256::digest(revision.as_bytes()).into());
        let field_content = sha256_revision(field_pin.0);
        let mut overlay = ChannelOverlay::for_scope(base, scope);
        let mut facts = HashMap::new();
        let mut ordinals = HashMap::new();
        let mut native_pickup_cells = HashMap::new();
        let mut ground_corpses = HashSet::new();
        let mut player_corpses = HashSet::new();
        let player_death_map = field_revision.replacen("sha256:", "map:", 1);
        for entry in items {
            let ordinal = entry.stack_ordinal;
            let mut item = entry.item;
            let committed_corpse = entry.native_corpse && entry.field_collision.is_none();
            // The durable death receipt already proves the scope, death cell and
            // map binding. Adapt its view to the current map's native axes.
            if entry.player_corpse {
                if item.ground.map_revision != player_death_map {
                    continue;
                }
                item.ground.map_revision.clone_from(&field_revision);
                item.ground.content_revision.clone_from(&field_content);
                item.ground.native_room_placement_context = field_pin.1.to_vec();
            }
            // A native MINT uses runtime coordinates. After an ordinary loop
            // move, the same nonportable corpse uses the loop's map coordinates.
            let native_axes = entry.field_collision.is_some()
                || ((entry.native_corpse
                    || entry.source_plain_corpse
                    || entry.source_native_ground)
                    && item.ground.map_revision == field_revision);
            if entry.field_collision.is_some()
                || entry.native_corpse
                || entry.source_plain_corpse
                || entry.source_native_ground
            {
                let expected_map = if native_axes {
                    &field_revision
                } else {
                    &revision
                };
                let generation_matches = if committed_corpse {
                    item.runtime_scope_ownership_generation != 0
                        && item.runtime_scope_ownership_generation <= field_pin.2
                } else {
                    item.runtime_scope_ownership_generation == field_pin.2
                };
                if &item.ground.map_revision != expected_map
                    || item.ground.content_revision != field_content
                    || item.ground.native_room_placement_context.as_slice()
                        != field_pin.1.as_slice()
                    || field_pin.2 == 0
                    || !generation_matches
                {
                    continue;
                }
            } else if item.ground.map_revision != revision {
                continue;
            }
            let Some(reference) = definition_ref(index, &item.definition) else {
                continue;
            };
            let (pickupable, native_projectile) = if entry.source_plain_corpse
                || entry.source_native_ground
            {
                use crate::content::ReferenceItemField as F;
                let Some(policy) = native.and_then(|native| {
                    native.item_policy(
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                }) else {
                    continue;
                };
                let F::Known(physical) = &policy.record().semantics.physical else {
                    continue;
                };
                let (F::Known(movable), F::Known(pickupable)) =
                    (&physical.movable, &physical.pickupable)
                else {
                    continue;
                };
                let Some(projectile) = policy.record().attributes.blocks_projectile else {
                    continue;
                };
                (*movable && *pickupable, projectile)
            } else if committed_corpse {
                use crate::content::ReferenceItemField as F;
                use crate::content::native_gameplay::NativeItemDestination;
                native
                        .and_then(|native| {
                            native.item_policy(
                                &item.definition.production_key,
                                &item.definition.revision_ref,
                            )
                        })
                        .map(|policy| {
                            let record = policy.record();
                            let portable = record.admission.materializable
                                && record.admission.legal_destinations.contains(&NativeItemDestination::Ground)
                                && record.admission.legal_destinations.contains(&NativeItemDestination::CharacterInventory)
                                && matches!(&record.semantics.physical, F::Known(physical)
                                    if physical.movable == F::Known(true) && physical.pickupable == F::Known(true));
                            (portable, record.attributes.blocks_projectile.unwrap_or(false))
                        })
                        .unwrap_or((false, false))
            } else {
                (
                    entry.field_collision.is_none() && !entry.native_corpse,
                    false,
                )
            };
            let entry_facts = EntryFacts {
                definition: MapDefinition::Item(reference),
                terrain_kind: None,
                appearance_id: view::appearance_id(&item.definition.production_key, None),
                blocks_projectile: entry
                    .field_collision
                    .map_or(native_projectile, |(_, projectile)| projectile),
                pickupable: pickupable
                    && item.definition.production_key
                        != crate::durability::map_item_mint::MAP_DISPENSER_KEY,
                bound: false,
                count: item.quantity.clamp(1, 100),
                sub_type: 0,
            };
            let native_cell =
                (entry.native_corpse && native_axes).then(|| item.ground.spatial_position.clone());
            let native_corpse_view = committed_corpse && native_axes;
            let native_ground_view =
                (entry.source_plain_corpse || entry.source_native_ground) && native_axes;
            if native_axes && !native_corpse_view && !native_ground_view {
                let Ok(cell) = crate::durability::spell_items_abi::decode_ground_cell(
                    &item.ground.spatial_position,
                ) else {
                    continue;
                };
                let Some(floor) = i16::try_from(cell.z).ok().and_then(i16::checked_neg) else {
                    continue;
                };
                item.ground.spatial_position = ground_cell(cell.x, cell.y, floor);
                // Ordinary overlay entries use map coordinates and revision.
                // Native read views below perform their own single conversion.
                item.ground.map_revision = revision.clone();
            }
            let id = item.item_instance_id;
            let added = if native_corpse_view {
                // `native_corpse` comes only from the scoped materialized MINT,
                // audit and reservation join. A live field never uses history.
                overlay.add_committed_corpse_ground_view(item, field_pin)
            } else if native_ground_view {
                overlay.add_native_ground_view(item, field_pin)
            } else {
                overlay.add_ground(item)
            };
            if added.is_ok() {
                if committed_corpse || entry.source_plain_corpse {
                    ground_corpses.insert(id);
                }
                if entry.player_corpse {
                    player_corpses.insert(id);
                }
                facts.insert(id, entry_facts);
                ordinals.insert(id, ordinal);
                if let Some(cell) = native_cell {
                    native_pickup_cells.insert(id, cell);
                }
            }
        }
        Self {
            overlay,
            facts,
            ordinals,
            native_pickup_cells,
            ground_corpses,
            player_corpses,
            field_pin,
            taken_sources: Default::default(),
            ground_push_definition,
            seal_reset_at: None,
        }
    }

    pub fn overlay(&self) -> &ChannelOverlay {
        &self.overlay
    }

    /// The durable append ordinal retained by this exact custody projection.
    pub(super) fn ground_ordinal(&self, item: &[u8; 16]) -> Option<u64> {
        self.ordinals.get(item).copied()
    }

    /// Where a loop Ground item lies.
    pub fn ground_entry(&self, item: &[u8; 16]) -> Option<(TilePos, EntryId)> {
        self.overlay.ground_entry(item)
    }

    pub(super) fn player_corpse_cell(
        &self,
        item: &[u8; 16],
    ) -> Option<crate::durability::spell_items_abi::SpellItemCell> {
        if !self.player_corpses.contains(item) {
            return None;
        }
        crate::durability::spell_items_abi::decode_ground_cell(self.native_pickup_cells.get(item)?)
            .ok()
    }

    /// Preserve the durable source bytes while reach is checked in map coordinates.
    /// The item owner independently rechecks this observation under its row lock.
    pub fn pickup_cell(&self, item: &[u8; 16]) -> Option<Vec<u8>> {
        let (position, _) = self.ground_entry(item)?;
        Some(
            self.native_pickup_cells
                .get(item)
                .cloned()
                .unwrap_or_else(|| {
                    ground_cell(
                        i32::from(position.x),
                        i32::from(position.y),
                        i16::from(position.floor),
                    )
                }),
        )
    }

    /// `inner` with the facts of these Ground items.
    pub fn facts<'a, F: MapFacts>(&'a self, inner: &'a F) -> LoopGroundFacts<'a, F> {
        LoopGroundFacts {
            inner,
            ground: &self.facts,
            ground_push_definition: self.ground_push_definition,
        }
    }
}

/// The bundle's map facts plus the facts of the loop Ground items.
pub struct LoopGroundFacts<'a, F> {
    inner: &'a F,
    ground: &'a HashMap<[u8; 16], EntryFacts>,
    ground_push_definition: Option<NonZeroU32>,
}

impl<F: MapFacts> MapFacts for LoopGroundFacts<'_, F> {
    fn ground_push_definition(&self) -> Option<NonZeroU32> {
        self.ground_push_definition
    }

    fn base_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        self.ground_push_definition == Some(definition)
            && self
                .inner
                .base_ground_pushable(pos, ordinal, id, depths, definition)
    }

    fn base_ground_speed(&self, pos: TilePos, tile: crate::map::TileView<'_>) -> u16 {
        self.inner.base_ground_speed(pos, tile)
    }
    fn phase_tile(&self, pos: TilePos) -> Result<Option<view::ComposedTile>, view::ViewError> {
        self.inner.phase_tile(pos)
    }
    fn movement_item(&self, id: u64) -> Option<(TilePos, EntryId)> {
        self.inner.movement_item(id)
    }

    fn movement_items(&self, pos: TilePos) -> Vec<view::ComposedEntry> {
        self.inner.movement_items(pos)
    }

    fn base_hidden(&self, key: u64) -> bool {
        self.inner.base_hidden(key)
    }
    fn base_text(&self, key: u64) -> Option<&str> {
        self.inner.base_text(key)
    }
    fn base_entry(&self, pos: TilePos, ordinal: u8, id: u32) -> Option<EntryFacts> {
        self.inner.base_entry(pos, ordinal, id)
    }

    fn added_entry(&self, item: &AddedItem) -> Option<EntryFacts> {
        match item {
            AddedItem::Ground(ground) => self.ground.get(&ground.item_instance_id).copied(),
            AddedItem::Volatile { .. } => {
                super::echo_warden::portal_entry(item).or_else(|| self.inner.added_entry(item))
            }
        }
    }

    fn house_tile(&self, pos: TilePos) -> bool {
        self.inner.house_tile(pos)
    }

    fn object_revision(&self, placement_key: u64) -> u64 {
        self.inner.object_revision(placement_key)
    }
}

#[derive(Debug, Default)]
struct CacheState {
    published_parchment_removal: Option<[u8; 16]>,
    synchronize_sculpture: bool,
    epoch: u64,
    current: Option<Arc<LoopGroundOverlay>>,
    cask_collision: Option<CaskCollisionPin>,
    pending_origins: std::collections::BTreeMap<u64, CommandRef>,
    uncertain_origins: std::collections::BTreeMap<u64, Arc<map_pickup::UncertainOrigin>>,
}

#[derive(Debug, PartialEq, Eq)]
struct CaskCollisionPin {
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
    bundle: [u8; 32],
    reset_epoch: u64,
    cache_epoch: u64,
}

/// The Channel's loop Ground overlay, read once after each change. A leaf lock, never held
/// across an await.
#[derive(Debug, Default)]
pub struct LoopGroundCache {
    state: Mutex<CacheState>,
    #[cfg(test)]
    pub(super) interrupt_parchment_publication: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) interrupt_after_parchment_mint: std::sync::atomic::AtomicBool,
}

/// Cancellation after a COMMIT must also discard any pre-commit map projection.
pub(super) struct GroundChange<'a>(pub(super) Option<&'a LoopGroundCache>);
impl Drop for GroundChange<'_> {
    fn drop(&mut self) {
        if let Some(cache) = self.0 {
            cache.invalidate();
        }
    }
}

/// A failed or cancelled write may still commit Ground custody.
pub(super) struct SculptureGroundChange<'a>(&'a LoopGroundCache);

impl Drop for SculptureGroundChange<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.synchronize_sculpture = true;
            state.epoch = state.epoch.wrapping_add(1);
            state.current = None;
        }
    }
}

impl LoopGroundCache {
    pub(super) fn sculpture_change(&self) -> SculptureGroundChange<'_> {
        SculptureGroundChange(self)
    }

    /// A drop or pickup may have changed the Ground: the next read rebuilds.
    pub fn invalidate(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.epoch = state.epoch.wrapping_add(1);
            state.current = None;
        }
    }

    pub(super) fn epoch(&self) -> Option<u64> {
        self.state.lock().ok().map(|state| state.epoch)
    }

    /// An unresolved map MINT origin is still part of the scene census even
    /// while its visual origin is hidden. None means the cache lock failed.
    pub(super) fn pending_origin(&self, key: u64) -> Option<Option<CommandRef>> {
        self.state
            .lock()
            .ok()
            .map(|state| state.pending_origins.get(&key).copied())
    }

    /// Read only a non-invalidated projection of this exact live Channel pin.
    pub(super) fn current_for(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        base: &Arc<WorldBase>,
    ) -> Option<Arc<LoopGroundOverlay>> {
        let pin = runtime.content_pin();
        self.cached().1.filter(|current| {
            current.field_pin
                == (
                    pin.server_artifact_digest(),
                    pin.frame_binding_digest(),
                    runtime.binding().scope_generation().get(),
                )
                && current.overlay.runtime_scope() == runtime.binding().runtime_scope()
                && current.overlay.base().digest() == base.digest()
        })
    }

    /// The complete scoped corpse read also reconciles an ambiguous retirement.
    /// Only representation metadata is compared; Ground custody stays in Items.
    pub(super) fn reconcile_ground_corpses(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        live: &[[u8; 16]],
    ) {
        if let Ok(mut state) = self.state.lock()
            && state.current.as_ref().is_some_and(|current| {
                current.overlay.runtime_scope() == scope
                    && current
                        .ground_corpses
                        .iter()
                        .chain(&current.player_corpses)
                        .any(|item| !live.contains(item))
            })
        {
            state.epoch = state.epoch.wrapping_add(1);
            state.current = None;
        }
    }

    fn cached(&self) -> (u64, Option<Arc<LoopGroundOverlay>>, bool) {
        self.state
            .lock()
            .map(|state| {
                (
                    state.epoch,
                    state.current.clone().filter(|o| {
                        o.seal_reset_at
                            .is_none_or(|t| t > std::time::Instant::now())
                    }),
                    state.synchronize_sculpture,
                )
            })
            .unwrap_or((0, None, false))
    }

    fn store(&self, epoch: u64, built: &Arc<LoopGroundOverlay>) {
        if let Ok(mut state) = self.state.lock()
            && state.epoch == epoch
        {
            state.current = Some(built.clone());
            state.synchronize_sculpture = false;
        }
    }
}
/// A view may overlap the same connection's inventory refresh on the bounded
/// durability holder. Retry only that temporary resource refusal, within one
/// deadline; stored-state and authority errors still close the view.
pub(super) async fn projection_read<T, E, F, Fut>(
    mut read: F,
    busy: impl Fn(&E) -> Option<super::HolderBusy>,
) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match read().await {
                Ok(value) => return Some(value),
                Err(error) => {
                    let busy = busy(&error)?;
                    if crate::durability::holder_wait_forbidden() || super::holder_wait_guarded() {
                        super::flag_busy(busy);
                        return None;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            }
        }
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
type HeraldProjectionFault = Box<dyn FnOnce(&mut crate::foundation::ChannelRuntimeV1) + Send>;

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_HERALD_PROJECTION: std::cell::RefCell<Option<HeraldProjectionFault>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn fail_next_herald_projection(
    fault: impl FnOnce(&mut crate::foundation::ChannelRuntimeV1) + Send + 'static,
) {
    FAIL_NEXT_HERALD_PROJECTION.replace(Some(Box::new(fault)));
}

/// Refresh the isolated Herald room's durable fire cells within the spell lane.
pub(super) async fn refresh_herald_rune_fields(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> Option<()> {
    let Some(map) = owner.bundle_map() else {
        return Some(());
    };
    let scope = map.overlay.runtime_scope();
    if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
        return Some(());
    }
    let (generation, content, revision, frame) = {
        let runtime = owner.runtime.lock().await;
        if !runtime.activity_herald_is_alive() {
            return Some(());
        }
        runtime.owner_fence().ok()?;
        if runtime.binding().runtime_scope() != scope {
            return None;
        }
        let pin = runtime.content_pin();
        (
            runtime.binding().scope_generation(),
            pin.server_artifact_digest(),
            pin.map_revision_digest(),
            pin.frame_binding_digest(),
        )
    };
    let content_revision = sha256_revision(content);
    let native_revision = sha256_revision(revision);
    let loop_revision = map_revision(map.overlay.base());
    let native = owner.active_generation?.native_gameplay()?;
    if native.source_digest() != content {
        return None;
    }
    let rows = projection_read(
        || owner.root.read_item_loop_ground_for_scope(scope),
        |error| {
            if let Some(busy) = super::checkout_outcome(error) {
                super::flag_busy(busy);
            }
            None
        },
    )
    .await?;
    // The lane's initial read must succeed. Inject only once the committed cast is visible.
    #[cfg(test)]
    if !rows.is_empty() {
        let fault = FAIL_NEXT_HERALD_PROJECTION.take();
        if let Some(inject) = fault {
            let mut runtime = owner.runtime.lock().await;
            inject(&mut runtime);
            return None;
        }
    }
    let cells = rows
        .iter()
        .filter_map(|row| {
            let item = &row.item;
            if item.runtime_scope != scope
                || item.runtime_scope_ownership_generation != generation.get()
                || item.ground.content_revision != content_revision
                || item.ground.native_room_placement_context.as_slice() != frame
                || item.definition.family != "Item"
                || native
                    .item_policy(
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                    .is_none()
                || !matches!(
                    item.definition.production_key.as_str(),
                    "oteryn:item.tibia.i2118"
                        | "oteryn:item.tibia.i2119"
                        | "oteryn:item.tibia.i2120"
                )
            {
                return None;
            }
            let mut cell = crate::durability::native_world_items::decode_ground_cell(
                &item.ground.spatial_position,
            )
            .ok()?;
            if item.ground.map_revision == loop_revision {
                cell.z = cell.z.checked_neg()?;
            } else if item.ground.map_revision != native_revision {
                return None;
            }
            crate::content::bundle_spell_tiles::tile_pos(cell)
        })
        .collect();
    let runtime = owner.runtime.lock().await;
    let owner_fence = runtime.owner_fence().ok()?;
    if !owner_fence.is_current_for_scope(scope, generation)
        || runtime.content_pin().server_artifact_digest() != content
        || runtime.content_pin().frame_binding_digest() != frame
        || runtime.map_revision_digest() != revision
    {
        return None;
    }
    map.replace_herald_rune_fields(scope, cells).then_some(())
}

/// Movement shares the runtime's static collision index with Ground USE-WITH.
pub(super) async fn reconcile_cask_collision(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
) -> super::CheckoutOutcome<(), crate::durability::map_item_mint::MapItemMintError> {
    use super::CheckoutOutcome::{Acquired, Busy, Failed};
    use crate::durability::map_item_mint::MapItemMintError;
    let Some(map) = admission.bundle_map() else {
        return Acquired(());
    };
    let base = map.overlay.base();
    let (scope, generation) = {
        let runtime = admission.runtime.lock().await;
        (
            runtime.binding().runtime_scope(),
            runtime.binding().scope_generation().get(),
        )
    };
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Acquired(());
    };
    let cache = &admission.states.loop_ground;
    let pin = {
        let Ok(state) = cache.state.lock() else {
            return Failed(crate::durability::DurabilityError::RootTaskFailed.into());
        };
        let pin = CaskCollisionPin {
            scope,
            generation,
            bundle: base.digest(),
            reset_epoch: admission.reset_epoch,
            cache_epoch: state.epoch,
        };
        if state.cask_collision.as_ref() == Some(&pin) {
            return Acquired(());
        }
        pin
    };
    let budget = super::AdmissionRetryBudget::for_command(admission.root);
    let mut exhausted = None;
    let retired = loop {
        let read = super::within_operation(
            budget.deadline,
            admission.root.checkout_retired_map_cask_placements(
                world_id,
                channel_id,
                pin.bundle,
                pin.reset_epoch,
                base.entry_count(),
            ),
        )
        .await;
        match read {
            Ok(read) => match read.checkout_outcome() {
                Acquired(placements) => break placements,
                Busy(busy) => {
                    exhausted = Some(busy);
                    if !budget
                        .retries_unavailable(super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Busy(busy);
                    }
                }
                Failed(error) => return Failed(error),
            },
            Err(_) => {
                return match exhausted {
                    Some(busy) => Busy(busy),
                    None => {
                        Failed(crate::durability::DurabilityError::RootPassDeadlineExceeded.into())
                    }
                };
            }
        }
    };
    drop(budget);
    let runtime = admission.runtime.lock().await;
    if runtime.owner_fence().is_err()
        || runtime.binding().runtime_scope() != scope
        || runtime.binding().scope_generation().get() != generation
    {
        return Failed(MapItemMintError::AuthorityRejected);
    }
    for key in retired {
        if map_sources::hide_retired_cask(map, key).is_none() {
            return Failed(crate::durability::DurabilityError::InvalidStoredState.into());
        }
    }
    let Ok(mut state) = cache.state.lock() else {
        return Failed(crate::durability::DurabilityError::RootTaskFailed.into());
    };
    if state.epoch == pin.cache_epoch {
        state.cask_collision = Some(pin);
    }
    Acquired(())
}

/// The Channel's loop Ground overlay over the bundle `base`; `None` without a pinned index or
/// when the item owner cannot be read.
pub async fn loop_ground(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: Option<&ItemDefinitionIndex>,
) -> Option<Arc<LoopGroundOverlay>> {
    loop_ground_with_policy(admission, base, index, false).await
}

/// A writer that owns the Channel lane must decline or retry outside the lane.
pub(super) async fn loop_ground_in_lane(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    _permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    let read = super::without_holder_wait(async {
        Ok(loop_ground_with_policy(admission, base, Some(index), true).await)
    })
    .await;
    match read {
        Ok(Some(ground)) => Ok(ground),
        Ok(None) => Err(LaneGroundError::Unavailable),
        Err(busy) => {
            // An enclosing guarded phase observes the same busy holder.
            Err(LaneGroundError::HolderBusy(busy))
        }
    }
}

/// Why a lane-held Ground read returned no projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LaneGroundError {
    /// Retry outside the lane through the holder FIFO.
    HolderBusy(super::HolderBusy),
    /// The projection cannot be built for this scope or pin.
    Unavailable,
}

async fn loop_ground_with_policy(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: Option<&ItemDefinitionIndex>,
    lane_held: bool,
) -> Option<Arc<LoopGroundOverlay>> {
    let (scope, field_pin) = {
        let runtime = admission.runtime.lock().await;
        (
            runtime.binding().runtime_scope(),
            (
                runtime.content_pin().server_artifact_digest(),
                runtime.content_pin().frame_binding_digest(),
                runtime.binding().scope_generation().get(),
            ),
        )
    };
    let (epoch, cached, synchronize_sculpture) = admission.states.loop_ground.cached();
    if let Some(cached) = cached.filter(|cached| {
        cached.field_pin == field_pin
            && cached.overlay.runtime_scope() == scope
            && cached.overlay.base().digest() == base.digest()
    }) {
        return Some(cached);
    }
    if matches!(scope, crate::foundation::RuntimeScopeRefV1::Channel { .. })
        && !parchment::reconcile(
            admission,
            (
                scope,
                crate::foundation::ScopeOwnershipGeneration::new(field_pin.2).ok()?,
            ),
        )
        .await
    {
        return None;
    }
    let index = index?;
    let retry_busy = |busy| {
        if let Some(busy) = busy
            && lane_held
        {
            super::flag_busy(busy);
            None
        } else {
            busy
        }
    };
    let items = projection_read(
        || async {
            if synchronize_sculpture {
                admission
                    .root
                    .read_item_loop_ground_after_sculpture(scope)
                    .await
            } else {
                admission.root.read_item_loop_ground_for_scope(scope).await
            }
        },
        |error| retry_busy(super::checkout_outcome(error)),
    )
    .await?;
    let (taken, reset_in) = if let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    {
        projection_read(
            || {
                admission.root.read_map_item_mint_projection(
                    world_id,
                    channel_id,
                    base.digest(),
                    admission.reset_epoch,
                    base.entry_count(),
                )
            },
            |error| {
                retry_busy(match error {
                    crate::durability::map_item_mint::MapItemMintError::Unavailable(error) => {
                        super::checkout_outcome(error)
                    }
                    _ => None,
                })
            },
        )
        .await?
    } else {
        (Vec::new(), None)
    };
    let mut built = LoopGroundOverlay::build_with_native(
        base.clone(),
        scope,
        index,
        field_pin,
        items,
        admission
            .active_generation
            .and_then(|generation| generation.native_gameplay()),
    );
    built.seal_reset_at = reset_in.and_then(|delay| std::time::Instant::now().checked_add(delay));
    let valid_source = |key| {
        map_sources::is_top_level(base, key)
            || admission
                .bundle_map()
                .is_some_and(|map| map.facts.captured_map_item(key).is_some())
    };
    if taken.iter().any(|(key, _)| !valid_source(*key)) {
        return None;
    }
    if taken.iter().any(|(_, retired_cask)| *retired_cask) {
        let runtime = admission.runtime.lock().await;
        if runtime.owner_fence().is_err()
            || runtime.binding().runtime_scope() != scope
            || runtime.binding().scope_generation().get() != field_pin.2
        {
            return None;
        }
        let map = admission.bundle_map()?;
        if map.overlay.base().digest() != base.digest() {
            return None;
        }
        for &(key, retired_cask) in &taken {
            if retired_cask {
                map_sources::hide_retired_cask(map, key)?;
            }
        }
    }
    built
        .taken_sources
        .extend(taken.iter().map(|(key, _)| *key));
    let roots: Vec<_> = taken
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| map_sources::is_top_level(base, *key))
        .collect();
    crate::map::overlay::pickup::rehide_taken_origins(&mut built.overlay, &roots).ok()?;
    let pending: Vec<_> = admission
        .states
        .loop_ground
        .state
        .lock()
        .ok()?
        .pending_origins
        .keys()
        .copied()
        .collect();
    if pending.iter().any(|key| !valid_source(*key)) {
        return None;
    }
    built.taken_sources.extend(pending.iter().copied());
    let roots: Vec<_> = pending
        .into_iter()
        .filter(|key| map_sources::is_top_level(base, *key))
        .collect();
    crate::map::overlay::pickup::rehide_taken_origins(&mut built.overlay, &roots).ok()?;
    {
        let runtime = admission.runtime.lock().await;
        super::echo_warden::append_portals(
            &mut built.overlay,
            &runtime,
            Some(index),
            admission.owner_now().get() / 1000,
        );
    }
    let built = Arc::new(built);
    admission.states.loop_ground.store(epoch, &built);
    Some(built)
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static DREAMER_REPLAY_OFFERING_READ:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The loop item receipt of command 9's CommandRef. A session without an item fence has none.
pub(super) async fn committed_loop_move(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    match probe_loop_move_receipt(admission, command).await {
        Ok(replay) => replay,
        Err(busy) => {
            super::park_command(busy);
            super::ReceiptOutcome::ReceiptReadFailed(super::ReceiptReadFailure::Unavailable)
        }
    }
}

/// A busy checkout before the receipt verdict can park for a bounded retry.
pub(super) async fn probe_loop_move_receipt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Result<
    super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
    super::HolderBusy,
> {
    let Some(fence) = command.item_fence else {
        return Ok(crate::gameplay_transport::ReceiptOutcome::not_issued());
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return Ok(super::ReceiptOutcome::not_issued());
    };
    let command = CommandRef::new(command.game_session_id, command_id);
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    let (replay, corpse, capture_claim, map_trigger) =
        match read_loop_move_receipt(admission, &budget, fence, command).await {
            Ok(super::ReceiptOutcome::Committed(receipt)) => receipt,
            Ok(super::ReceiptOutcome::NotIssued) => return Ok(super::ReceiptOutcome::not_issued()),
            Ok(super::ReceiptOutcome::ReceiptReadFailed(error)) => {
                return Ok(super::ReceiptOutcome::ReceiptReadFailed(error));
            }
            Ok(super::ReceiptOutcome::IssuedUnknown(pending)) => {
                return Ok(super::ReceiptOutcome::IssuedUnknown(pending));
            }
            Err(busy) => return Err(busy),
        };
    if replay == LoopMoveReplay::Moved {
        super::record_committed();
        admission
            .states
            .command_ingress
            .record_write(command, super::session_ingress::WriteState::Committed);
    }
    if let Some(claim) = capture_claim {
        if !capture_pickup::reconcile(admission, &claim).await {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        }
        return Ok(match replay {
            LoopMoveReplay::Moved => super::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
            ),
            _ => super::ReceiptOutcome::Committed(
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
            ),
        });
    }
    // A committed Dreamer offering whose acknowledgement was lost publishes before the replay.
    if replay == LoopMoveReplay::Moved
        && (!ground_add::reconcile(admission, fence, command).await
            || !dreamer_ring::reconcile(admission, &budget, fence.character_id, command).await)
    {
        return Ok(
            crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ),
        );
    }
    if map_trigger
        && matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        )
        && admission.bundle_map().is_some()
    {
        let Ok(_permit) = admission.spell_lane_permit().await else {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        };
        if !parchment::publish(admission, fence).await {
            return Ok(super::ReceiptOutcome::ReceiptReadFailed(
                super::ReceiptReadFailure::Unavailable,
            ));
        }
    }
    if let Some(item) = corpse {
        match retry_corpse_custody_publication(admission, &budget, fence, item).await {
            Ok(Some(())) => {}
            Ok(None) => super::operator_event("event=item_move_projection_failed stage=corpse"),
            Err(busy) => {
                super::park_command(busy);
                return Ok(
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                        crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                    ),
                );
            }
        }
    }
    Ok(match replay {
        LoopMoveReplay::Moved => super::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
        ),
        LoopMoveReplay::Conflicting => super::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
        ),
        LoopMoveReplay::Absent => super::ReceiptOutcome::not_issued(),
    })
}

async fn read_loop_move_receipt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    budget: &super::AdmissionRetryBudget<'_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<
    super::ReceiptOutcome<(LoopMoveReplay, Option<[u8; 16]>, Option<String>, bool)>,
    super::HolderBusy,
> {
    loop {
        match admission
            .root
            .read_item_loop_move_receipt_with_corpse(
                admission.character,
                fence.character_id,
                command,
            )
            .await
            .checkout_outcome()
        {
            super::CheckoutOutcome::Acquired((LoopMoveReplay::Absent, ..)) => {
                return Ok(super::ReceiptOutcome::not_issued());
            }
            super::CheckoutOutcome::Acquired(receipt) => {
                return Ok(super::ReceiptOutcome::Committed(receipt));
            }
            super::CheckoutOutcome::Busy(_)
                if budget
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await => {}
            super::CheckoutOutcome::Busy(busy) => return Err(busy),
            super::CheckoutOutcome::Failed(error)
                if retryable_move_error(&error) && budget.retries_changed_snapshot().await => {}
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Ok(
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                        crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                    ),
                );
            }
        }
    }
}

async fn retry_corpse_custody_publication(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    budget: &super::AdmissionRetryBudget<'_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
) -> Result<Option<()>, super::HolderBusy> {
    loop {
        let result = match admission.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(_permit) => {
                super::without_holder_wait(publish_current_corpse_custody(admission, fence, item))
                    .await
            }
            super::CheckoutOutcome::Busy(busy) => Err(busy),
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Ok(None);
            }
        };
        match result {
            Err(_)
                if budget
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await => {}
            result => return result,
        }
    }
}

/// Reconcile under the item lane. A later command may have changed custody
/// since this receipt committed, so project only the current scoped Ground row.
async fn publish_current_corpse_custody(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
) -> Result<Option<()>, super::HolderBusy> {
    let schedule = match admission
        .root
        .checkout_corpse_schedule_page(admission.character, fence.runtime_scope, Some(item))
        .await
        .checkout_outcome()
    {
        super::CheckoutOutcome::Acquired(schedule) => schedule,
        super::CheckoutOutcome::Busy(busy) => return Err(busy),
        super::CheckoutOutcome::Failed(error) => {
            crate::gameplay_transport::operator_event(&format!(
                "event=holder_checkout_failed error={error:?}"
            ));
            return Ok(None);
        }
    };
    Ok(project_current_corpse_custody(admission, fence, item, schedule).await)
}

async fn project_current_corpse_custody(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    item: [u8; 16],
    schedule: crate::durability::item_decay_retire::CorpseDecaySchedule,
) -> Option<()> {
    let current = schedule
        .corpses
        .iter()
        .find(|corpse| corpse.corpse_item_instance_id == item);
    let mut runtime = admission.runtime.lock().await;
    if runtime.binding().runtime_scope() != fence.runtime_scope
        || runtime.owner_fence().ok()?.generation() != fence.scope_ownership_generation
    {
        return None;
    }
    match current {
        Some(corpse) => {
            runtime
                .refresh_corpse_item(
                    item,
                    &corpse.definition.family,
                    &corpse.definition.production_key,
                    &corpse.definition.revision_ref,
                )
                .ok()?;
            if corpse.loop_ground_spatial_position.is_some() {
                runtime
                    .relocate_corpse_item(item, corpse.relocated_position()?)
                    .ok()?;
            }
        }
        None => runtime.set_corpse_item_ground_position(item, None).ok()?,
    }
    admission.states.loop_ground.invalidate();
    Some(())
}

/// The 10-byte Ground cell codec of the item owner (x i32 BE, y i32 BE, floor i16 BE).
fn ground_cell(x: i32, y: i32, floor: i16) -> Vec<u8> {
    let mut cell = Vec::with_capacity(10);
    cell.extend_from_slice(&x.to_be_bytes());
    cell.extend_from_slice(&y.to_be_bytes());
    cell.extend_from_slice(&floor.to_be_bytes());
    cell
}

/// Same floor and Chebyshev distance <= 1 in the native frame.
fn in_reach(actor: (i32, i32, i16), cell: (i32, i32, i16)) -> bool {
    oteryn_gameplay_items::reach::within_reach(
        (actor.0, actor.1, i32::from(actor.2)),
        (cell.0, cell.1, i32::from(cell.2)),
    )
}

fn sha256_revision(digest: [u8; 32]) -> String {
    let mut revision = String::with_capacity(71);
    revision.push_str("sha256:");
    for byte in digest {
        revision.push_str(&format!("{byte:02x}"));
    }
    revision
}

/// One move of command 9 through the loop owner. A dead actor, a pending spell commit, another
/// Channel generation, a fixture World for a Ground move, a session without an item fence or a
/// unsupported source is refused before any durable write; a Ground cell out
/// of reach is `TooFar`; a durable failure is `Unknown`.
/// A transient durability error other than a refused holder checkout, which is
/// [`super::checkout_outcome`]'s alone.
pub(super) fn retryable_move_error(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    matches!(
        error,
        DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
    )
}

#[cfg(test)]
pub(super) async fn move_loop_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
) -> LoopMoveResult {
    let probe = super::quest_collections::collect_probe(admission, &command);
    crate::durability::quest_state::collect_outcome::with_collect_probe(
        probe,
        move_loop_item_with_receipt_owner(admission, actor, command, request, false, None, None),
    )
    .await
    .0
}

pub(super) async fn move_loop_item_with_house_capacity(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> LoopMoveResult {
    let probe = super::quest_collections::collect_probe(admission, &command);
    let (result, receipt_owner) =
        crate::durability::quest_state::collect_outcome::with_collect_probe(
            probe,
            move_loop_item_with_receipt_owner(
                admission,
                actor,
                command,
                request,
                house_capacity_v2,
                binding,
                equipped_slot,
            ),
        )
        .await;
    if result == LoopMoveResult::Committed
        && receipt_owner == LoopMoveReceiptOwner::Inventory
        && !super::quest_collections::after_move(admission, actor, command).await
    {
        return LoopMoveResult::Unknown;
    }
    result
}

#[derive(PartialEq, Eq)]
enum LoopMoveReceiptOwner {
    Inventory,
    House,
    Mail,
}

async fn move_loop_item_with_receipt_owner(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> (LoopMoveResult, LoopMoveReceiptOwner) {
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    loop {
        let mut receipt_owner = LoopMoveReceiptOwner::Inventory;
        let result = Box::pin(move_loop_item_attempt(
            admission,
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            equipped_slot,
            &budget,
            &mut receipt_owner,
        ))
        .await;
        let retry = match result {
            LoopMoveResult::HolderBusy(_) => {
                budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
            }
            LoopMoveResult::Busy => budget.retries_changed_snapshot().await,
            _ => false,
        };
        if !retry {
            return (result, receipt_owner);
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static GROUND_MOVE_READ: (
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
        std::cell::Cell<bool>,
    );
    pub(super) static FAIL_GROUND_MOVE_READ_ONCE: std::cell::Cell<bool>;
    /// Pause a fresh corpse move after COMMIT and before its projection reads the holder.
    pub(in crate::gameplay_transport) static BEFORE_FRESH_CORPSE_PUBLICATION:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static DOOR_RELOCATION_PROOF: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[allow(clippy::too_many_arguments)]
async fn move_loop_item_attempt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
    budget: &super::AdmissionRetryBudget<'_>,
    receipt_owner: &mut LoopMoveReceiptOwner,
) -> LoopMoveResult {
    let refused = LoopMoveResult::Refused;
    // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard; the move is a key-33
    // writer. `None` is retryable with no side effect while the lane is fenced.
    let permit = match move_lane(admission, None).await {
        Ok(permit) => permit,
        Err(result) => return result,
    };
    if admission.source_boss_publishing(command.game_session_id) {
        return LoopMoveResult::Busy;
    }
    if !admission.states.player_trades.physical(
        command.game_session_id,
        match request.item {
            ItemKey::Instance(id) | ItemKey::InboxEntry(id) => Some(id),
            _ => None,
        },
    ) {
        return refused(LoopMoveRefusal::Rejected);
    }
    let named_house = command.item_fence.is_some_and(|fence| {
        matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        )
    }) && admission
        .runtime
        .lock()
        .await
        .house_actor_state(actor, command.game_session_id)
        .is_ok();
    if named_house {
        *receipt_owner = LoopMoveReceiptOwner::House;
        let permit = if equipped_slot == Some(10) {
            drop(permit);
            match move_lane(admission, equipped_slot).await {
                Ok(permit) => permit,
                Err(result) => return result,
            }
        } else {
            permit
        };
        if equipped_slot.is_some()
            && let Err(result) = checkpoint_drag_equipment(admission, actor, command, budget).await
        {
            return result;
        }
        let result = house_container::move_item(
            admission,
            actor,
            command,
            request,
            &permit,
            house_capacity_v2,
            binding,
            equipped_slot,
        )
        .await;
        return finish_drag_equipment(admission, actor, command, budget, equipped_slot, result)
            .await;
    }
    if let ItemKey::MapAdded(key) = request.item
        && admission
            .bundle_map()
            .is_some_and(|map| map.facts.captured_movement_item(key).is_some())
    {
        let result = capture_pickup::pickup(admission, actor, command, request, &permit, key).await;
        drop(permit);
        if result == LoopMoveResult::Committed {
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
        }
        return result;
    }
    if matches!(request.item, ItemKey::MapBase { .. } | ItemKey::MapAdded(_)) {
        let result =
            map_pickup::move_map_item(admission, actor, command, request, &permit, None).await;
        if result == LoopMoveResult::Committed {
            admission
                .states
                .browse_fields
                .committed_move(request.item, None);
        }
        return result;
    }
    let (item, inbox_entry) = match request.item {
        ItemKey::Instance(item) => (item, false),
        ItemKey::InboxEntry(item) => (item, true),
        _ => return refused(LoopMoveRefusal::NotSupported),
    };
    let (native, pins, index, expected, encounter_pending) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        let dead = states.is_dead(actor);
        let pending = states.has_pending_spell_commit(actor, command.game_session_id);
        drop(states);
        let native = native_for_move(&runtime, admission.active_generation, dead, pending);
        let index = pinned_index(&runtime, admission.active_generation);
        let pin = runtime.content_pin();
        let content_digest = pin.server_artifact_digest();
        let frame_digest = pin.frame_binding_digest();
        let pins =
            super::bundle_map_position(&mut runtime, admission.movement_cells(), actor).map(|at| {
                (
                    at.map.overlay.base().clone(),
                    (at.at.x, at.at.y, at.at.floor),
                    frame_digest,
                    content_digest,
                )
            });
        (
            native,
            pins,
            index,
            runtime.read_actor_position(actor),
            admission.has_pending_quest_callback(command.game_session_id),
        )
    };
    let Some(native) = native else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Some(fence) = command.item_fence else {
        return refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return refused(LoopMoveRefusal::Rejected);
    };
    if inbox_entry {
        if request.target != LoopTarget::MainBackpack
            || request.count.is_some()
            || request.slot.is_some()
        {
            return refused(LoopMoveRefusal::NotSupported);
        }
        if !super::inbox_container::at_locker(admission, actor, fence).await {
            return LoopMoveResult::TooFar;
        }
        use crate::durability::item_loop_move::DepotSearchRetrieval;
        let reference = CommandRef::new(command.game_session_id, command_id);
        admission.mark_item_mutation(
            reference,
            super::session_ingress::ItemMutationReceipt::InboxWithdrawal(item),
        );
        let result = admission
            .root
            .withdraw_mail_root(
                &permit,
                admission.character,
                admission.holder,
                fence,
                reference,
                &NativeItemWeights(native).for_admission(admission),
                item,
            )
            .await;
        return match result {
            Ok(Ok(DepotSearchRetrieval::NotFound)) => refused(LoopMoveRefusal::Stale),
            Ok(Ok(DepotSearchRetrieval::Retrieved(0))) => refused(LoopMoveRefusal::NoRoom),
            Ok(Ok(DepotSearchRetrieval::Retrieved(_))) => LoopMoveResult::Committed,
            Ok(Err(error)) => refused(error),
            Err(error) => super::checkout_outcome(&error)
                .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy),
        };
    }
    drop(permit);
    // The overlay is read outside the lane. Ground moves recheck its epoch
    // when they regain the lane.
    let has_ground_projection = pins.is_some() && index.is_some();
    let ground_epoch = admission.states.loop_ground.epoch();
    let ground_current = || {
        !has_ground_projection
            || (ground_epoch.is_some() && ground_epoch == admission.states.loop_ground.epoch())
    };
    // ITEM-MOVE-2b: an item the map view shows on the Ground is a pickup from its cell.
    let ground = match &pins {
        Some((base, ..)) => match super::without_holder_wait(async {
            Ok(loop_ground(admission, base, index).await)
        })
        .await
        {
            Ok(ground) => ground,
            Err(busy) => return LoopMoveResult::HolderBusy(busy),
        },
        None => None,
    };
    #[cfg(test)]
    let ground = if FAIL_GROUND_MOVE_READ_ONCE
        .try_with(|fail| fail.replace(false))
        .unwrap_or(false)
    {
        None
    } else {
        ground
    };
    #[cfg(test)]
    if let Ok(Some(barrier)) = GROUND_MOVE_READ
        .try_with(|(barrier, paused)| (!paused.replace(true)).then(|| barrier.clone()))
    {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    // An unavailable projection cannot establish that an item is carried.
    if has_ground_projection && ground.is_none() {
        return LoopMoveResult::Busy;
    }
    let pickup = ground
        .as_ref()
        .filter(|_| equipped_slot.is_none())
        .and_then(|ground| ground.ground_entry(&item))
        .map(|(pos, _)| (i32::from(pos.x), i32::from(pos.y), i16::from(pos.floor)));
    let floor_only_corpse = ground.as_ref().is_some_and(|ground| {
        use crate::content::ReferenceItemField::Known;
        if !ground.ground_corpses.contains(&item) {
            return false;
        }
        ground
            .facts
            .get(&item)
            .and_then(|facts| {
                let MapDefinition::Item(reference) = facts.definition else {
                    return None;
                };
                let (key, revision) = index?.definition_at(reference)?;
                native.item_policy(key, revision)
            })
            .is_some_and(|policy| {
                matches!(&policy.record().semantics.physical, Known(physical)
            if physical.movable == Known(true) && physical.pickupable == Known(false))
            })
    });
    let mut permit = if equipped_slot.is_some()
        || pickup.is_some()
        || matches!(request.target, LoopTarget::Ground(_))
    {
        let permit = match move_lane(admission, equipped_slot).await {
            Ok(permit) => permit,
            Err(result) => return result,
        };
        let (runtime, states) = ground_teleport::move_guards(admission).await;
        if admission.source_boss_publishing(command.game_session_id)
            || !item_move_current(
                admission,
                &runtime,
                &states,
                actor,
                fence,
                native,
                encounter_pending,
            )
            || runtime.read_actor_position(actor) != expected
        {
            return refused(LoopMoveRefusal::Stale);
        }
        if !ground_current() {
            return LoopMoveResult::Busy;
        }
        Some(permit)
    } else {
        None
    };
    let actor_at = pins.as_ref().map(|(_, at, ..)| *at);
    let pickup_cell = match (pickup, actor_at) {
        (Some(cell), Some(at)) if in_reach(at, cell) => {
            ground.as_ref().and_then(|ground| ground.pickup_cell(&item))
        }
        (Some(_), _) => return LoopMoveResult::TooFar,
        (None, _) => None,
    };
    let mut teleport_hops = None;
    // Terrain transforms share the lane. Resolve every destination mechanic
    // against the live map after reacquiring it.
    let (mailbox, ring_target, seed_target, assembly_target) = if equipped_slot.is_none()
        && let (LoopTarget::Ground(to), Some(index), Some(map), Some((.., digest))) =
            (request.target, index, admission.bundle_map(), &pins)
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        ) {
        (
            super::mail::mailbox_at(map, index, TilePos { x, y, floor }),
            dreamer_ring::target(map, to, *digest, admission.reset_epoch),
            seed_drop::target(map, ground.as_deref(), to, *digest, admission.reset_epoch),
            floor_assembly::target(map, to, *digest, admission.reset_epoch),
        )
    } else {
        (None, None, None, None)
    };
    let dreamer_throw = pickup.is_none()
        && ring_target.is_some()
        && matches!((actor_at, request.target), (Some(at), LoopTarget::Ground(to))
            if dreamer_ring::entrance_throw(at, to));
    let command_ref = CommandRef::new(command.game_session_id, command_id);
    let destination = match request.target {
        LoopTarget::MainBackpack => LoopDestination::MainBackpack,
        LoopTarget::Container(ItemKey::Instance(container)) => {
            LoopDestination::Container(container)
        }
        LoopTarget::Container(_) => return refused(LoopMoveRefusal::NotSupported),
        LoopTarget::Ground(to) => {
            let Some((base, at, frame_digest, content_digest)) = &pins else {
                return refused(LoopMoveRefusal::NotSupported);
            };
            let position = if dreamer_throw {
                source_drop_cell(base, *at, to).map(|_| None)
            } else if floor_only_corpse {
                // Crystal 201189f8 item.hpp:331 and game.cpp:2054: floor-only
                // items have a two-tile throw range, with a clear source-to-target path.
                const THROW_RANGE: u32 = 2;
                if at.2 != to.floor
                    || at.0.abs_diff(to.x) > THROW_RANGE
                    || at.1.abs_diff(to.y) > THROW_RANGE
                {
                    return LoopMoveResult::TooFar;
                }
                let clear = ground
                    .as_deref()
                    .zip(admission.bundle_map())
                    .zip(pickup)
                    .is_some_and(|((scene, map), from)| corpse_throw_clear(scene, map, from, to));
                if !clear {
                    return refused(LoopMoveRefusal::Blocked);
                }
                source_drop_cell(base, *at, to)
                    .and_then(|_| ground_teleport::route(admission.movement_cells(), to))
            } else {
                ground_teleport::drop_position(base, admission.movement_cells(), *at, to)
            };
            teleport_hops = match position {
                Ok(hops) => hops,
                Err(result) => return result,
            };
            if teleport_hops.is_none()
                && !floor_only_corpse
                && !dreamer_throw
                && let Some(mailbox) = mailbox
                && let Some(posted) =
                    super::mail::post_moved(admission, fence, command_ref, item, mailbox).await
            {
                *receipt_owner = LoopMoveReceiptOwner::Mail;
                drop(permit);
                return posted;
            }
            LoopDestination::Ground(LoopGround {
                spatial_position: ground_cell(to.x, to.y, to.floor),
                map_revision: map_revision(base),
                content_revision: sha256_revision(*content_digest),
                placement_context: frame_digest.to_vec(),
            })
        }
    };
    let touches_ground = pickup_cell.is_some() || matches!(destination, LoopDestination::Ground(_));
    // The current arrival owner observes native map coordinates. Preserve the
    // projected source's exact custody bytes, including an unmoved native corpse.
    let loop_request = LoopMoveRequest {
        item,
        count: request.count,
        pickup_cell,
        destination,
    };
    // Native tile teleports take precedence over the entry tile's AddItem scripts.
    let (ring_target, seed_target, assembly_target) = if teleport_hops.is_some() {
        (None, None, None)
    } else {
        (ring_target, seed_target, assembly_target)
    };
    let Some(mut permit) = permit.take() else {
        let weights = NativeItemWeights(native).for_pickup(admission, fence.game_session_id);
        let reprove = || {
            use crate::durability::DurabilityError;
            let Some(_permit) = admission.spell_lane.try_acquire_unparked() else {
                return Err(DurabilityError::RootNotReady);
            };
            let (Ok(runtime), Ok(states)) = (
                admission.runtime.try_lock(),
                admission.states.spell_states.try_lock(),
            ) else {
                return Err(DurabilityError::RootNotReady);
            };
            if admission.source_boss_publishing(fence.game_session_id) {
                return Err(DurabilityError::RootNotReady);
            }
            Ok(item_move_current(
                admission,
                &runtime,
                &states,
                actor,
                fence,
                native,
                encounter_pending,
            ))
        };
        let committed = admission
            .root
            .commit_carried_item_loop_move(
                admission.character,
                admission.holder,
                (&fence, command_ref),
                &weights,
                (loop_request, request.slot),
                &reprove,
            )
            .await;
        if matches!(committed, Ok(Ok(_))) {
            admission
                .states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
        }
        let result = loop_move_commit_result(committed);
        // The writer proves carried custody in SQL. If it refused and the
        // projection changed, retry the source lookup for a possible pickup.
        if result == refused(LoopMoveRefusal::Stale) && !ground_current() {
            return LoopMoveResult::Busy;
        }
        return result;
    };
    let seed_target = if seed_target.is_some() {
        match admission
            .root
            .item_loop_is_seed(
                &permit,
                admission.character,
                admission.holder,
                fence,
                &NativeItemWeights(native).for_admission(admission),
                crate::durability::item_loop_move::SeedDropProbe {
                    command: command_ref,
                    item,
                },
            )
            .await
        {
            Ok(true) => seed_target,
            Ok(false) => None,
            Err(error) => {
                return super::checkout_outcome(&error)
                    .map_or(LoopMoveResult::Unknown, LoopMoveResult::HolderBusy);
            }
        }
    } else {
        None
    };
    let mut ground_change = GroundChange(touches_ground.then_some(&admission.states.loop_ground));
    let ground_add = if !dreamer_throw
        && teleport_hops.is_none()
        && let LoopTarget::Ground(to) = request.target
    {
        ground_add::commit(
            admission,
            &permit,
            fence,
            command_ref,
            &NativeItemWeights(native).with_wheel(admission.premium_coordinator),
            &loop_request,
            to,
        )
        .await
    } else {
        None
    };
    let arrival_result = if !dreamer_throw
        && equipped_slot.is_none()
        && teleport_hops.is_none()
        && ground_add.is_none()
    {
        admission
            .commit_elemental_arrival(
                &mut permit,
                actor,
                command,
                native,
                &loop_request,
                ground.as_deref(),
            )
            .await
    } else {
        ground_add
    };
    let ordinary_move = arrival_result.is_none();
    let mut ring_opened = false;
    let ring_result = match (arrival_result.is_none(), ring_target.as_ref()) {
        (true, Some(prepared)) => {
            admission
                .root
                .commit_item_loop_dreamer_ring(
                    &permit,
                    admission.character,
                    admission.holder,
                    fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(admission),
                    loop_request.clone(),
                    prepared.target.clone(),
                )
                .await
        }
        _ => Ok(None),
    };
    let seed_result = match arrival_result {
        Some(result) => result.map(Some),
        None => match ring_result {
            Ok(Some(Ok((receipt, opened)))) => {
                ring_opened = opened;
                Ok(Some(Ok(receipt)))
            }
            Ok(Some(Err(refusal))) => Ok(Some(Err(refusal))),
            Err(error) => Err(error),
            Ok(None) if dreamer_throw => return LoopMoveResult::TooFar,
            Ok(None) => match seed_target {
                Some(target) => {
                    admission
                        .root
                        .commit_item_loop_seed_drop(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            CommandRef::new(command.game_session_id, command_id),
                            &NativeItemWeights(native).for_admission(admission),
                            loop_request.clone(),
                            target,
                        )
                        .await
                }
                None => Ok(None),
            },
        },
    };
    let weights = NativeItemWeights(native).for_pickup(admission, fence.game_session_id);
    if equipped_slot.is_some()
        && let Err(result) = checkpoint_drag_equipment(admission, actor, command, budget).await
    {
        ground_change.0 = None;
        return result;
    }
    let committed = match seed_result {
        Ok(Some(result)) => Ok(result),
        Ok(None) if let Some(from) = equipped_slot => {
            let proof = match (teleport_hops.as_deref(), request.target, &pins) {
                (Some(hops), LoopTarget::Ground(entry), Some((base, origin, frame, _))) => {
                    Some(ground_teleport::GroundDropProof {
                        actor,
                        fence,
                        origin: *origin,
                        entry,
                        hops: Some(hops),
                        script: None,
                        control_lost: None,
                        corpse_source: None,
                        bundle: base.digest(),
                        frame: *frame,
                    })
                }
                _ => None,
            };
            let current = proof.as_ref().map(|proof| move || proof.current(admission));
            let hops: Vec<_> = teleport_hops
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|at| ground_cell(at.x, at.y, at.floor))
                .collect();
            admission
                .root
                .commit_equipped_item_loop_move(
                    &permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    command_ref,
                    &weights,
                    loop_request,
                    (from, request.slot),
                    &hops,
                    current.as_ref().map(|check| {
                        check as &crate::durability::item_loop_move::GroundMoveCommitCheck<'_>
                    }),
                )
                .await
        }
        Ok(None) if assembly_target.is_some() => {
            let Some(target) = assembly_target else {
                return refused(LoopMoveRefusal::Rejected);
            };
            admission
                .root
                .commit_item_loop_floor_assembly(
                    &permit,
                    admission.character,
                    admission.holder,
                    fence,
                    command_ref,
                    &NativeItemWeights(native).for_admission(admission),
                    native,
                    loop_request,
                    target,
                )
                .await
        }
        Ok(None)
            if let (Some(hops), LoopTarget::Ground(entry), Some((base, origin, frame, _))) =
                (teleport_hops.as_deref(), request.target, &pins) =>
        {
            let proof = ground_teleport::GroundDropProof {
                actor,
                fence,
                origin: *origin,
                entry,
                hops: Some(hops),
                script: None,
                control_lost: None,
                corpse_source: pickup.zip(ground.as_deref()).filter(|_| floor_only_corpse),
                bundle: base.digest(),
                frame: *frame,
            };
            ground_teleport::commit(
                admission,
                &permit,
                &fence,
                command_ref,
                &weights,
                loop_request,
                request.slot,
                hops,
                &|| proof.current(admission),
            )
            .await
        }
        // Capability 510: the placed entry takes the requested slot in the same transaction.
        Ok(None) => match request.slot {
            Some(slot) => {
                admission
                    .root
                    .commit_item_loop_move_to_slot(
                        &permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        command_ref,
                        &weights,
                        loop_request,
                        slot,
                    )
                    .await
            }
            None => {
                admission
                    .root
                    .commit_item_loop_move(
                        &permit,
                        admission.character,
                        admission.holder,
                        &fence,
                        command_ref,
                        &weights,
                        loop_request,
                    )
                    .await
            }
        },
        Err(error) => Err(error),
    };
    if matches!(committed, Ok(Ok(_))) {
        super::record_committed();
    }
    use super::session_ingress::WriteState;
    if matches!(committed, Ok(Ok(_))) {
        admission
            .states
            .command_ingress
            .record_write(command_ref, WriteState::Committed);
    } else if matches!(
        committed,
        Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
    ) {
        admission
            .states
            .command_ingress
            .record_write(command_ref, WriteState::IssuedUnknown);
    }
    #[cfg(test)]
    if ring_opened
        && dreamer_ring::interrupted_after_commit(command.game_session_id, command.command_id)
    {
        return LoopMoveResult::Unknown;
    }
    if ring_opened
        && let Some(prepared) = ring_target.as_ref()
        && !admission
            .bundle_map()
            .is_some_and(|map| dreamer_ring::publish(map, prepared))
    {
        return LoopMoveResult::Unknown;
    }
    // Consequence metadata is returned only after the physical transaction commits.
    // Replay and ordinary drops carry none, so neither can repeat source presentation.
    if let Ok(Ok(receipt)) = &committed
        && !receipt.replayed
        && let Some(effect) = receipt.floor_effect
        && let LoopTarget::Ground(to) = request.target
        && let Some(map) = admission.bundle_map()
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        )
    {
        map.facts
            .emit_movement_effect(TilePos { x, y, floor }, effect);
    }
    if let Ok(Ok(receipt)) = &committed
        && !receipt.replayed
        && let Some((item, subtype)) = &receipt.ground_fluid
        && let LoopTarget::Ground(to) = request.target
        && let Some(map) = admission.bundle_map()
        && let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(to.x),
            u16::try_from(to.y),
            i8::try_from(to.floor),
        )
    {
        admission.publish_quest_ground_add(map, TilePos { x, y, floor }, Some(item), *subtype);
    }
    // Publish the tile-order event while the same Channel lane still excludes
    // observers. Even pickup + re-drop between two view polls must append the item.
    let ground_position = match (request.target, &committed) {
        (LoopTarget::Ground(to), Ok(Ok(receipt))) => Some(
            receipt
                .teleport_landing
                .map_or(to, |(x, y, floor)| WorldTilePosition { x, y, floor }),
        ),
        _ => None,
    };
    if touches_ground && matches!(&committed, Ok(Ok(receipt)) if !receipt.replayed) {
        admission
            .states
            .browse_fields
            .committed_move(request.item, ground_position);
    }
    let replayed_ground =
        touches_ground && matches!(&committed, Ok(Ok(receipt)) if receipt.replayed);
    let fresh_corpse_busy = if touches_ground
        && ordinary_move
        && matches!(&committed, Ok(Ok(receipt)) if !receipt.replayed)
        && admission.runtime.lock().await.has_corpse_item_binding(item)
    {
        #[cfg(test)]
        if let Ok(barrier) = BEFORE_FRESH_CORPSE_PUBLICATION.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        match super::without_holder_wait(publish_current_corpse_custody(admission, fence, item))
            .await
        {
            Ok(Some(())) => None,
            Ok(None) => {
                super::operator_event("event=item_move_projection_failed stage=corpse");
                None
            }
            Err(busy) => Some(busy),
        }
    } else {
        None
    };
    if matches!(committed, Ok(Err(_))) {
        ground_change.0 = None;
    }
    drop(ground_change);
    let refresh_terrain = touches_ground && matches!(committed, Ok(Ok(_)));
    let parchment_removed = matches!(committed, Ok(Ok(_))) && pickup == Some((33063, 31624, -15));
    if touches_ground && !matches!(committed, Ok(Err(_))) {
        admission.states.loop_ground.invalidate();
    }
    if parchment_removed && !parchment::publish(admission, fence).await {
        return LoopMoveResult::Unknown;
    }
    let result = finish_drag_equipment(
        admission,
        actor,
        command,
        budget,
        equipped_slot,
        loop_move_commit_result(committed),
    )
    .await;
    drop(permit);
    // Only reconcile the projection after commit. If the holder budget expires,
    // keep the original command outstanding so replay reads the committed receipt.
    let publication = if replayed_ground {
        match read_loop_move_receipt(admission, budget, fence, command_ref).await {
            Ok(super::ReceiptOutcome::Committed((LoopMoveReplay::Moved, Some(item), ..))) => {
                retry_corpse_custody_publication(admission, budget, fence, item).await
            }
            Ok(super::ReceiptOutcome::Committed((LoopMoveReplay::Moved, None, ..))) => Ok(Some(())),
            Ok(
                super::ReceiptOutcome::NotIssued
                | super::ReceiptOutcome::ReceiptReadFailed(_)
                | super::ReceiptOutcome::IssuedUnknown(_)
                | super::ReceiptOutcome::Committed((
                    LoopMoveReplay::Absent | LoopMoveReplay::Conflicting,
                    ..,
                )),
            ) => Ok(None),
            Err(busy) => Err(busy),
        }
    } else if let Some(busy) = fresh_corpse_busy {
        if budget
            .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
            .await
        {
            retry_corpse_custody_publication(admission, budget, fence, item).await
        } else {
            Err(busy)
        }
    } else {
        Ok(Some(()))
    };
    match publication {
        Ok(Some(())) => {}
        Ok(None) => super::operator_event("event=item_move_projection_failed stage=corpse"),
        Err(busy) => {
            super::park_command(busy);
            return LoopMoveResult::Unknown;
        }
    }
    if refresh_terrain {
        admission.refresh_terrain_tools().await;
    }
    // ATTACK-2: a moved item may have been the swing weapon's container; the next swing reads
    // the equipment again.
    admission
        .states
        .attack
        .lock()
        .await
        .forget_weapon(actor, command.game_session_id);
    result
}

async fn move_lane(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    equipped_slot: Option<u8>,
) -> Result<crate::durability::spell_owner_commit::SpellLanePermit, LoopMoveResult> {
    use super::CheckoutOutcome;
    // EXTRA can qualify a death's talisman reward. Drain earlier kills before detach.
    let lane = if equipped_slot == Some(10) {
        admission.task_board_lane_after_kills().await
    } else {
        match admission.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => CheckoutOutcome::Acquired(Some(permit)),
            CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error),
        }
    };
    match lane {
        CheckoutOutcome::Acquired(Some(permit)) => Ok(permit),
        CheckoutOutcome::Acquired(None) => Err(LoopMoveResult::Busy),
        CheckoutOutcome::Busy(busy) => Err(LoopMoveResult::HolderBusy(busy)),
        CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            Err(LoopMoveResult::Refused(LoopMoveRefusal::Stale))
        }
    }
}

async fn checkpoint_drag_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<(), LoopMoveResult> {
    run_drag_clock_step(budget, async || {
        admission
            .checkpoint_equipment_clock(actor, command.game_session_id, true)
            .await
    })
    .await
}

async fn run_drag_clock_step(
    budget: &super::AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<(), super::timed_item_clock::ClockCheckpointError>,
) -> Result<(), LoopMoveResult> {
    use super::{CheckoutOutcome, timed_item_clock::ClockCheckpointError};
    loop {
        match ClockCheckpointError::classify(step().await) {
            CheckoutOutcome::Acquired(()) => return Ok(()),
            CheckoutOutcome::Busy(busy) => {
                if !budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
                {
                    return Err(LoopMoveResult::HolderBusy(busy));
                }
            }
            CheckoutOutcome::Failed(error) => {
                let unknown = error.commit_unknown();
                error.report();
                return Err(if unknown {
                    LoopMoveResult::Unknown
                } else {
                    LoopMoveResult::Refused(LoopMoveRefusal::Stale)
                });
            }
        }
    }
}

async fn mark_drag_equipment_pending(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) {
    admission
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .entry(command.game_session_id)
        .or_default()
        .equipment_move_refresh_pending = true;
}

async fn refresh_drag_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
) -> Result<(), LoopMoveResult> {
    let Some(fence) = command.item_fence else {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Stale));
    };
    checkpoint_drag_equipment(admission, actor, command, budget).await?;
    if matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        // The periodic checkpoint installs only part of the Channel's equipment projection.
        let refreshed = run_drag_clock_step(budget, async || {
            if admission
                .refresh_clock_equipment_effects(actor, command.game_session_id, fence, false)
                .await?
            {
                Ok(())
            } else {
                Err(super::timed_item_clock::ClockCheckpointError::rejected(
                    "drag equipment effects",
                ))
            }
        })
        .await;
        if refreshed.is_err() {
            mark_drag_equipment_pending(admission, command).await;
        }
        return refreshed;
    }
    Ok(())
}

async fn finish_drag_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    budget: &super::AdmissionRetryBudget<'_>,
    equipped_slot: Option<u8>,
    result: LoopMoveResult,
) -> LoopMoveResult {
    if equipped_slot.is_none()
        || !matches!(result, LoopMoveResult::Committed | LoopMoveResult::Unknown)
    {
        return result;
    }
    mark_drag_equipment_pending(admission, command).await;
    if result == LoopMoveResult::Committed
        && let Err(failure) = refresh_drag_equipment(admission, actor, command, budget).await
    {
        if let LoopMoveResult::HolderBusy(busy) = failure {
            super::park_command(busy);
        }
        return LoopMoveResult::Unknown;
    }
    result
}

pub(super) async fn reconcile_drag_equipment(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Result<bool, super::HolderBusy> {
    if !admission
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&command.game_session_id)
        .is_some_and(|clock| clock.equipment_move_refresh_pending)
    {
        return Ok(true);
    }
    let budget = super::AdmissionRetryBudget::for_item_command(admission.root);
    let _permit = match move_lane(admission, None).await {
        Ok(permit) => permit,
        Err(LoopMoveResult::HolderBusy(busy)) => return Err(busy),
        Err(_) => return Ok(false),
    };
    match refresh_drag_equipment(admission, actor, command, &budget).await {
        Ok(()) => Ok(true),
        Err(LoopMoveResult::HolderBusy(busy)) => Err(busy),
        Err(_) => Ok(false),
    }
}

fn loop_move_commit_result(
    committed: Result<
        Result<crate::durability::item_loop_move::LoopMoveReceipt, LoopMoveRefusal>,
        crate::durability::DurabilityError,
    >,
) -> LoopMoveResult {
    match committed {
        Ok(Ok(_)) => LoopMoveResult::Committed,
        Ok(Err(refusal)) => LoopMoveResult::Refused(refusal),
        // A refused checkout wrote nothing, teleported or not: queue in the holder FIFO.
        Err(error) => super::checkout_outcome(&error).map_or_else(
            || {
                if retryable_move_error(&error) {
                    LoopMoveResult::Retry
                } else {
                    LoopMoveResult::Unknown
                }
            },
            LoopMoveResult::HolderBusy,
        ),
    }
}

fn item_move_current(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    native: &crate::content::native_gameplay::NativeGameplayState,
    encounter_pending: bool,
) -> bool {
    let session = fence.game_session_id;
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
        && admission
            .activity_runtimes
            .connection(session)
            .is_none_or(|current| {
                current.runtime_actor == Some(actor) && current.item_fence == Some(fence)
            })
        && native_for_move(
            runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
        )
        .is_some_and(|current| std::ptr::eq(current, native))
        && !admission.states.newhaven_travel.held(session)
        && !admission.states.dawnport_departures.held(session)
        && !admission.states.player_trades.open(session)
        && admission.has_pending_quest_callback(session) == encounter_pending
}

fn corpse_throw_clear(
    scene: &LoopGroundOverlay,
    map: &crate::map::boot::BundleMap,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> bool {
    use crate::foundation::MovementLocalPosition;
    let start = MovementLocalPosition {
        x: from.0,
        y: from.1,
        floor: from.2,
    };
    let end = MovementLocalPosition {
        x: to.x,
        y: to.y,
        floor: to.floor,
    };
    crate::spell::world_execution::source_sight_steps(start, end).is_ok_and(|steps| {
        let facts = scene.facts(&map.facts);
        steps.into_iter().all(|(position, exempt)| {
            if exempt {
                return true;
            }
            let (Ok(x), Ok(y), Ok(floor)) = (
                u16::try_from(position.x),
                u16::try_from(position.y),
                i8::try_from(position.floor),
            ) else {
                return false;
            };
            view::compose_tile(scene.overlay(), &facts, TilePos { x, y, floor })
                .is_ok_and(|tile| view::RoofFacts::of(tile.as_ref()).look_through)
        })
    })
}

/// The 10-byte cell of a drop onto `to`: a base tile of the bundle in reach of the actor at
/// `at`; otherwise the refusal.
fn drop_cell(
    base: &WorldBase,
    at: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    if !in_reach(at, (to.x, to.y, to.floor)) {
        return Err(LoopMoveResult::TooFar);
    }
    let tile = match (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    ) {
        (Ok(x), Ok(y), Ok(floor)) => base.tile(x, y, floor),
        _ => None,
    };
    if tile.is_none() {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    Ok(ground_cell(to.x, to.y, to.floor))
}

/// Finite source-script relocation may span a small authored room. Both cells
/// must exist on the same floor; ordinary item drops still use drop_cell.
pub(super) fn source_drop_cell(
    base: &WorldBase,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    if from.2 != to.floor || from.0.abs_diff(to.x) > 32 || from.1.abs_diff(to.y) > 32 {
        return Err(LoopMoveResult::TooFar);
    }
    checked_source_drop_cell(base, from, to)
}

pub(super) fn checked_source_drop_cell(
    base: &WorldBase,
    from: (i32, i32, i16),
    to: WorldTilePosition,
) -> Result<Vec<u8>, LoopMoveResult> {
    let source = (
        u16::try_from(from.0),
        u16::try_from(from.1),
        i8::try_from(from.2),
    );
    if !matches!(source, (Ok(x), Ok(y), Ok(floor)) if base.tile(x,y,floor).is_some()) {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    // Validate the actual destination; no fictitious player/source position is used.
    let destination = (
        u16::try_from(to.x),
        u16::try_from(to.y),
        i8::try_from(to.floor),
    );
    if !matches!(destination, (Ok(x), Ok(y), Ok(floor)) if base.tile(x,y,floor).is_some()) {
        return Err(LoopMoveResult::Refused(LoopMoveRefusal::Blocked));
    }
    Ok(ground_cell(to.x, to.y, to.floor))
}

#[derive(Clone, Copy)]
pub(super) enum SourceItemOrigin {
    Door {
        tile: TilePos,
        key: u64,
        revision: u64,
    },
    Rope {
        tile: TilePos,
        hole: u64,
    },
}

impl SourceItemOrigin {
    fn tile(self) -> TilePos {
        match self {
            Self::Door { tile, .. } | Self::Rope { tile, .. } => tile,
        }
    }

    fn drop_cell(self, base: &WorldBase, to: WorldTilePosition) -> Result<Vec<u8>, LoopMoveResult> {
        let from = self.tile();
        let cell = (i32::from(from.x), i32::from(from.y), i16::from(from.floor));
        match self {
            Self::Door { .. } => source_drop_cell(base, cell, to),
            Self::Rope { .. } => {
                let dx = cell.0.abs_diff(to.x);
                let dy = cell.1.abs_diff(to.y);
                if to.floor != cell.2 + 1 || dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
                    return Err(LoopMoveResult::TooFar);
                }
                checked_source_drop_cell(base, cell, to)
            }
        }
    }
}

pub(super) struct SourceRelocationControlLost;

/// A qualified source script uses the existing item-loop receipt/custody writer.
/// Its caller holds the lane and proves the authored source/destination pair;
/// voluntary moves retain their ordinary one-cell reach check.
#[allow(
    clippy::too_many_arguments,
    reason = "one fenced source script item relocation"
)]
pub(super) async fn relocate_source_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    origin: SourceItemOrigin,
    to: TilePos,
) -> Result<LoopMoveResult, SourceRelocationControlLost> {
    let control_lost = std::sync::atomic::AtomicBool::new(false);
    let outcome = relocate_source_item_attempt(
        admission,
        permit,
        actor,
        command,
        item,
        origin,
        to,
        &control_lost,
    )
    .await;
    if matches!(outcome, LoopMoveResult::Refused(_))
        && control_lost.load(std::sync::atomic::Ordering::Relaxed)
    {
        return Err(SourceRelocationControlLost);
    }
    Ok(outcome)
}

#[allow(
    clippy::too_many_arguments,
    reason = "one fenced source script item relocation"
)]
async fn relocate_source_item_attempt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    origin: SourceItemOrigin,
    to: TilePos,
    control_lost: &std::sync::atomic::AtomicBool,
) -> LoopMoveResult {
    let from = origin.tile();
    let destination = oteryn_protocol_oteryn::item_view::WorldTilePosition {
        x: i32::from(to.x),
        y: i32::from(to.y),
        floor: i16::from(to.floor),
    };
    if matches!(item, ItemKey::MapBase { .. }) {
        return map_pickup::move_map_item(
            admission,
            actor,
            command,
            LoopMove {
                item,
                count: None,
                target: LoopTarget::Ground(destination),
                slot: None,
            },
            permit,
            Some((
                origin,
                control_lost,
                super::session_ingress::MapPickupReply::ItemUse,
            )),
        )
        .await;
    }
    let ItemKey::Instance(item) = item else {
        return LoopMoveResult::Refused(LoopMoveRefusal::NotSupported);
    };
    let Some(fence) = command.item_fence else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let Ok(command_id) = CommandId::new(command.command_id) else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let (native, ground, proof) = {
        let (mut runtime, states) = ground_teleport::move_guards(admission).await;
        match runtime.player_control_facts(actor, command.game_session_id) {
            Ok(facts) if facts.control_loss.is_some() => {
                control_lost.store(true, std::sync::atomic::Ordering::Relaxed);
                return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
            }
            Ok(_) => {}
            Err(_) => return LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
        }
        let native = native_for_move(
            &runtime,
            admission.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        );
        let Some(at) = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
        else {
            return LoopMoveResult::Refused(LoopMoveRefusal::NotSupported);
        };
        let map = at.map;
        let frame = runtime.content_pin().frame_binding_digest();
        let ground = match origin.drop_cell(map.overlay.base(), destination) {
            Ok(cell) => cell,
            Err(refusal) => return refusal,
        };
        (
            native,
            LoopGround {
                spatial_position: ground,
                map_revision: map_revision(map.overlay.base()),
                content_revision: sha256_revision(runtime.content_pin().server_artifact_digest()),
                placement_context: frame.to_vec(),
            },
            ground_teleport::GroundDropProof {
                actor,
                fence,
                origin: (at.at.x, at.at.y, at.at.floor),
                entry: destination,
                hops: None,
                script: Some(origin),
                control_lost: Some(control_lost),
                corpse_source: None,
                bundle: map.overlay.base().digest(),
                frame,
            },
        )
    };
    let Some(native) = native else {
        return LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
    };
    let request = LoopMoveRequest {
        item,
        count: None,
        pickup_cell: Some(ground_cell(
            i32::from(from.x),
            i32::from(from.y),
            i16::from(from.floor),
        )),
        destination: LoopDestination::Ground(ground),
    };
    let reference = CommandRef::new(command.game_session_id, command_id);
    let weights = NativeItemWeights(native).for_admission(admission);
    let offering = if from != to {
        ground_add::commit(
            admission,
            permit,
            fence,
            reference,
            &weights,
            &request,
            destination,
        )
        .await
    } else {
        None
    };
    let result = match offering {
        Some(receipt) => receipt,
        None => {
            admission
                .root
                .commit_item_loop_teleport(
                    permit,
                    admission.character,
                    admission.holder,
                    &fence,
                    CommandRef::new(command.game_session_id, command_id),
                    &NativeItemWeights(native).for_admission(admission),
                    request,
                    None,
                    &[],
                    &|| proof.current(admission),
                )
                .await
        }
    };
    if !matches!(result, Ok(Err(_))) {
        admission.states.loop_ground.invalidate();
    }
    if (from.x, from.y, from.floor) == (33063, 31624, -15)
        && matches!(result, Ok(Ok(_)))
        && !parchment::publish(admission, fence).await
    {
        return LoopMoveResult::Unknown;
    }
    match result {
        Ok(Ok(_)) => {
            admission
                .states
                .browse_fields
                .committed_move(ItemKey::Instance(item), Some(destination));
            LoopMoveResult::Committed
        }
        Ok(Err(reason)) => LoopMoveResult::Refused(reason),
        // The holder checkout was refused: nothing was issued; queue in the holder FIFO.
        Err(error) => super::checkout_outcome(&error).map_or_else(
            || {
                if retryable_move_error(&error) {
                    LoopMoveResult::Retry
                } else {
                    LoopMoveResult::Unknown
                }
            },
            LoopMoveResult::HolderBusy,
        ),
    }
}

/// A carried container or a container below a proven Ground root, with direct entries.
/// Ground reach uses the actor's current same-floor position under the Channel lane.
/// Reach follows the current Ground root; other external sources remain unavailable.
pub(super) async fn observe_container(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
) -> Option<ContainerObservation> {
    observe_container_with_house_capacity(admission, actor, fence, target, false).await
}

pub(super) async fn observe_container_with_house_capacity(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
) -> Option<ContainerObservation> {
    admission
        .root
        .with_background_operation(observe_container_with_house_capacity_inner(
            admission,
            actor,
            fence,
            target,
            house_capacity_v2,
        ))
        .await
}

async fn observe_container_with_house_capacity_inner(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
) -> Option<ContainerObservation> {
    let named_house = if let Some(current) = fence.filter(|current| {
        matches!(
            current.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        )
    }) {
        admission
            .runtime
            .lock()
            .await
            .house_actor_state(actor, current.game_session_id)
            .is_ok()
    } else {
        false
    };
    if named_house {
        return house_container::observe(admission, actor, fence, target, house_capacity_v2).await;
    }
    let inbox = match target {
        ItemKey::Inbox => Some(crate::durability::item_loop_move::MailInboxRead::Locker),
        ItemKey::InboxEntry(item) => Some(
            crate::durability::item_loop_move::MailInboxRead::Parcel(item),
        ),
        _ => None,
    };
    if matches!(target, ItemKey::BrowseField { .. }) {
        return super::browse_field::observe(admission, actor, fence, target).await;
    }
    if matches!(target, ItemKey::MapBase { .. }) {
        return map_sources::observe(admission, actor, fence, target).await;
    }
    let fence = fence?;
    // A busy holder met under the lane is retried here, after the lane is released.
    let budget = super::AdmissionRetryBudget::for_command(admission.root);
    loop {
        let observed = super::without_holder_wait(async {
            Ok(if let Some(requested) = inbox {
                if let Some(_permit) = super::flag_lane_checkout(
                    admission.try_spell_lane_permit().await.checkout_outcome(),
                ) {
                    super::inbox_container::observe(admission, actor, fence, requested).await
                } else {
                    None
                }
            } else if let ItemKey::Instance(container) = target {
                observe_loop_container(admission, actor, fence, container).await
            } else {
                None
            })
        })
        .await;
        match observed {
            Ok(observed) => return observed,
            Err(busy) => {
                if !budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
                {
                    super::park_command(busy);
                    return None;
                }
            }
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CONTAINER_USE_CHECKOUT_PROBE:
        std::cell::Cell<Option<std::sync::Arc<super::composed_admission::HolderCheckoutProbe>>>;
}

async fn observe_loop_container(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    container: [u8; 16],
) -> Option<ContainerObservation> {
    // Retain the Channel lane across current position and durable custody reads.
    // The resulting view is historical data, never permission for a later write.
    let permit = crate::gameplay_transport::flag_lane_checkout(
        admission.try_spell_lane_permit().await.checkout_outcome(),
    )?;
    if admission
        .runtime
        .lock()
        .await
        .player_control_facts(actor, fence.game_session_id)
        .is_err()
    {
        return Some(ContainerObservation::Gone);
    }
    let index = pinned_index(
        &*admission.runtime.lock().await,
        admission.active_generation,
    )?;
    let native = admission.active_generation?.native_gameplay()?;
    #[cfg(test)]
    let probe = CONTAINER_USE_CHECKOUT_PROBE
        .try_with(std::cell::Cell::take)
        .ok()
        .flatten();
    #[cfg(test)]
    if let Some(probe) = &probe {
        probe.pause().await;
    }
    let carried = admission
        .root
        .read_item_loop_container(admission.character, fence.character_id, container)
        .await;
    #[cfg(test)]
    if matches!(&carried, Err(error) if error.is_holder_unavailable())
        && let Some(probe) = &probe
    {
        probe.blocked();
    }
    let carried = carried.map_err(super::flag_checkout).ok()?;
    let is_carried = carried.is_some();
    let mut browse_parent = None;
    let (read, reachable) = if let Some(read) = carried {
        (read, true)
    } else {
        // Carried views use the Character owner's custody read, including for
        // sessions admitted without a fresh-admission receipt. Only the new
        // Ground path needs the fresh-session proof for external reach.
        let current = super::FreshAdmissionStore::from_root(admission.root.clone())
            .current_session_at(fence.game_session_id)
            .await
            .map_err(super::flag_checkout)
            .ok()?
            .0;
        if current.session_state() != super::GameSessionState::Active
            || super::item_fence_of(current) != Some(fence)
        {
            return Some(ContainerObservation::Gone);
        }
        let (base, at, content_revision, placement_context) = {
            let mut runtime = admission.runtime.lock().await;
            let pin = runtime.content_pin();
            let content_revision = sha256_revision(pin.server_artifact_digest());
            let placement_context = pin.frame_binding_digest().to_vec();
            let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
            (
                at.map.overlay.base().clone(),
                (at.at.x, at.at.y, at.at.floor),
                content_revision,
                placement_context,
            )
        };
        let overlay = loop_ground_in_lane(admission, &permit, &base, index)
            .await
            .map_err(|error| {
                if let LaneGroundError::HolderBusy(busy) = error {
                    super::flag_busy(busy);
                }
            })
            .ok()?;
        let Some(root) = admission
            .root
            .read_item_loop_ground_container_root(admission.character, fence, container)
            .await
            .map_err(super::flag_checkout)
            .ok()?
        else {
            return Some(ContainerObservation::Gone);
        };
        let Some((cell, _)) = overlay.ground_entry(&root) else {
            return Some(ContainerObservation::Gone);
        };
        browse_parent = Some(ItemKey::BrowseField {
            x: i32::from(cell.x),
            y: i32::from(cell.y),
            floor: -i16::from(cell.floor),
        });
        let reachable = in_reach(
            at,
            (i32::from(cell.x), i32::from(cell.y), i16::from(cell.floor)),
        );
        let Some(read) = admission
            .root
            .read_item_loop_ground_container(
                admission.character,
                fence,
                container,
                root,
                LoopGround {
                    spatial_position: ground_cell(
                        i32::from(cell.x),
                        i32::from(cell.y),
                        i16::from(cell.floor),
                    ),
                    map_revision: map_revision(&base),
                    content_revision,
                    placement_context,
                },
            )
            .await
            .map_err(super::flag_checkout)
            .ok()?
        else {
            return Some(ContainerObservation::Gone);
        };
        (read, reachable)
    };
    // Ground custody reads can wait on physical item/location locks while
    // reconnect advances the durable session. Recheck before publishing.
    if !is_carried {
        let current = super::FreshAdmissionStore::from_root(admission.root.clone())
            .current_session_at(fence.game_session_id)
            .await
            .map_err(super::flag_checkout)
            .ok()?
            .0;
        if current.session_state() != super::GameSessionState::Active
            || super::item_fence_of(current) != Some(fence)
        {
            return Some(ContainerObservation::Gone);
        }
    }
    if admission
        .runtime
        .lock()
        .await
        .player_control_facts(actor, fence.game_session_id)
        .is_err()
    {
        return Some(ContainerObservation::Gone);
    }
    let capacity = generation_item_facts(native, &read.container.definition)
        .ok()
        .and_then(|facts| facts.container_capacity)
        .and_then(|capacity| u8::try_from(capacity).ok())
        .filter(|capacity| (1..=MAX_CONTAINER_VIEW_ENTRIES).contains(&usize::from(*capacity)));
    let Some(capacity) = capacity else {
        // USE uses NotAContainer as evidence of carried custody for consumption.
        return Some(if is_carried {
            ContainerObservation::NotAContainer
        } else {
            ContainerObservation::Gone
        });
    };
    if !reachable {
        return Some(ContainerObservation::TooFar);
    }
    let entries = read
        .entries
        .iter()
        .take(usize::from(capacity))
        .map(|entry| {
            Some(ViewItem {
                appearance_id: super::item_view::appearance_of(&entry.item.definition),
                key: ItemKey::Instance(entry.item.item_instance_id),
                item_definition_ref: definition_ref(index, &entry.item.definition)?,
                count: NonZeroU32::new(entry.item.quantity)?,
                sub_type: read
                    .fluids
                    .get(&entry.item.item_instance_id)
                    .copied()
                    .map_or(0, u32::from),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ContainerObservation::Container {
        carried: is_carried,
        parent: read.parent.map(ItemKey::Instance).or(browse_parent),
        capacity,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forge_world_open_projection_handles_cold_held_and_parked_states()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::gameplay_transport::{
            actor_spell::tests::runtime_with_player, forge_world_open::stack_projection,
        };
        use oteryn_protocol_oteryn::forge_world_open::Status;

        let (runtime, _, session) = runtime_with_player(0x57);
        let scope = runtime.binding().runtime_scope();
        let lane = SpellLane::for_scope(scope);
        let (bytes, pins) = crate::map::boot::tests::bundle();
        let base = Arc::new(crate::map::load(&bytes, &pins)?);
        let cache = LoopGroundCache::default();
        let lookup = || stack_projection(&lane, &runtime, &cache, &base);
        assert_eq!(lookup().err(), Some(Status::Busy), "cold cache");
        assert!(lane.try_acquire_unparked().is_some());

        let pin = runtime.content_pin();
        let projection = Arc::new(LoopGroundOverlay {
            seal_reset_at: None,
            overlay: ChannelOverlay::for_scope(base.clone(), scope),
            facts: HashMap::new(),
            ordinals: HashMap::new(),
            native_pickup_cells: HashMap::new(),
            ground_corpses: HashSet::new(),
            player_corpses: HashSet::new(),
            field_pin: (
                pin.server_artifact_digest(),
                pin.frame_binding_digest(),
                runtime.binding().scope_generation().get(),
            ),
            taken_sources: Default::default(),
            ground_push_definition: None,
        });
        cache.store(cache.epoch().ok_or("cache epoch")?, &projection);
        let (observation, current) =
            lookup().map_err(|status| format!("warm cache: {status:?}"))?;
        assert!(Arc::ptr_eq(&current, &projection));
        drop(observation);

        let mut permit = lane.try_acquire_unparked().ok_or("free writer lane")?;
        assert_eq!(lookup().err(), Some(Status::Busy), "held lane");
        let attempt = CommandRef::new(session, CommandId::new(1)?);
        permit
            .open_commit_window(attempt, |attempt| Box::new(attempt))
            .park();
        drop(permit);

        assert_eq!(lookup().err(), Some(Status::Busy), "parked lane");
        let Err(unresolved) =
            tokio::time::timeout(std::time::Duration::from_secs(1), lane.acquire()).await?
        else {
            return Err("Forge lookup consumed the parked attempt".into());
        };
        let (_, parked) = unresolved.into_resolution();
        assert_eq!(parked.downcast_ref(), Some(&attempt));
        Ok(())
    }

    #[test]
    fn sewer_ground_projection_retains_callback_identity_and_pinned_removal()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::tests as fixture;
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let facts = crate::map::facts::BundleFacts::palette(&bundle.manifest, |key| {
            fixture::items(if key == "oteryn:item.tibia.i435" {
                "item:coin"
            } else {
                key
            })
        })
        .map_err(|error| format!("{error:?}"))?;
        let pos = TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        let pinned = facts.pinned();
        let ground = HashMap::new();
        let projection = LoopGroundFacts {
            inner: &pinned,
            ground: &ground,
            ground_push_definition: None,
        };
        let entries = projection.movement_items(pos);
        assert_eq!(entries, facts.movement_items(pos));
        let [entry] = entries.as_slice() else {
            return Err("one sewer".into());
        };
        let view::EntrySource::Added(id) = entry.source else {
            return Err("added sewer".into());
        };
        assert_eq!(projection.movement_item(id.get()), Some((pos, id)));
        assert!(facts.remove_movement_item(pos, id.get(), 435));
        assert_eq!(
            projection.movement_items(pos),
            entries,
            "pinned map retains the issued handle"
        );
        let current = LoopGroundFacts {
            inner: &facts,
            ground: &ground,
            ground_push_definition: None,
        };
        assert!(current.movement_items(pos).is_empty());
        assert_eq!(
            current.movement_item(id.get()),
            None,
            "removed handle is stale"
        );
        Ok(())
    }

    #[test]
    fn committed_corpse_survives_owner_generation_but_not_foreign_frame_or_scope()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::item_loop_move::LoopGroundItem;
        use crate::durability::item_mint::{GroundItemInstance, GroundPlacement};
        use crate::foundation::WorldId;
        let id = |tag| [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world = WorldId::decode(&id(1))?;
        let scope = crate::foundation::RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(2),
        };
        let index = ItemDefinitionIndex::decode(br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"],["oteryn:item.tibia.i48416","definition-r1"]]}"#)?;
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            ("oteryn:item.tibia.i48416", 1),
            ("oteryn:item.tibia.i3031", 0),
        );
        let base = Arc::new(crate::map::load(&bytes, &pins)?);
        let pin = ([7; 32], [8; 32], 2);
        let item = LoopGroundItem {
            native_corpse: true,
            player_corpse: false,
            source_native_ground: false,
            source_plain_corpse: false,
            field_collision: None,
            stack_ordinal: 1,
            item: GroundItemInstance {
                item_instance_id: id(3),
                world_id: world,
                runtime_scope: scope,
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i48416".into(),
                    revision_ref: "definition-r1".into(),
                },
                quantity: 1,
                runtime_scope_ownership_generation: 1,
                ground: GroundPlacement {
                    spatial_position: ground_cell(1, 0, 7),
                    corpse_ref: vec![1],
                    map_revision: sha256_revision(
                        Sha256::digest(map_revision(&base).as_bytes()).into(),
                    ),
                    content_revision: sha256_revision(pin.0),
                    native_room_placement_context: pin.1.to_vec(),
                },
                minted_transaction_id: id(4),
            },
        };
        let tile = TilePos {
            x: 1,
            y: 0,
            floor: -7,
        };
        let project = |item| {
            LoopGroundOverlay::build_with_native(base.clone(), scope, &index, pin, vec![item], None)
        };
        assert!(
            project(item.clone()).overlay().has_added_item(tile),
            "accepted corpse history survives owner replacement"
        );
        assert_eq!(
            project(item.clone()).pickup_cell(&id(3)),
            Some(ground_cell(1, 0, 7))
        );
        let mut moved = item.clone();
        moved.item.ground.map_revision = map_revision(&base);
        moved.item.ground.spatial_position = ground_cell(1, 0, -7);
        assert!(
            project(moved.clone()).overlay().has_added_item(tile),
            "an ordinary ground move keeps the same corpse visible in map coordinates"
        );
        let moved_view = Arc::new(project(moved.clone()));
        assert_eq!(moved_view.pickup_cell(&id(3)), Some(ground_cell(1, 0, -7)));
        assert!(
            !moved_view
                .facts
                .get(&id(3))
                .ok_or("moved corpse facts")?
                .pickupable
        );
        let cache = LoopGroundCache::default();
        cache.store(cache.cached().0, &moved_view);
        cache.reconcile_ground_corpses(scope, &[id(3)]);
        assert!(cache.cached().1.is_some());
        cache.reconcile_ground_corpses(scope, &[]);
        assert!(
            cache.cached().1.is_none(),
            "the timer removes a stale relocated corpse"
        );
        moved.item.ground.native_room_placement_context = vec![9; 32];
        assert!(!project(moved).overlay().has_added_item(tile));
        let mut foreign = item.clone();
        foreign.item.ground.native_room_placement_context = vec![9; 32];
        assert!(!project(foreign).overlay().has_added_item(tile));
        let mut foreign = item.clone();
        foreign.item.runtime_scope = crate::foundation::RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(5),
        };
        assert!(!project(foreign).overlay().has_added_item(tile));
        let mut future = item.clone();
        future.item.runtime_scope_ownership_generation = pin.2 + 1;
        assert!(
            !project(future).overlay().has_added_item(tile),
            "future owner history is not visible under an older current fence"
        );
        let mut field = item;
        field.native_corpse = false;
        field.field_collision = Some((false, false));
        assert!(
            !project(field.clone()).overlay().has_added_item(tile),
            "fields still require the live owner generation"
        );
        field.item.runtime_scope_ownership_generation = pin.2;
        assert!(
            project(field).overlay().has_added_item(tile),
            "current native fields convert coordinates and revision exactly once"
        );
        Ok(())
    }

    #[test]
    fn projection_retries_only_temporary_holder_refusal() -> Result<(), Box<dyn std::error::Error>>
    {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let attempts = std::cell::Cell::new(0);
                let result = projection_read(
                    || {
                        let attempt = attempts.get() + 1;
                        attempts.set(attempt);
                        std::future::ready(if attempt < 3 { Err(true) } else { Ok(42) })
                    },
                    |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
                )
                .await;
                assert_eq!(result, Some(42));
                assert_eq!(attempts.get(), 3);
                let attempts = std::cell::Cell::new(0);
                let result = projection_read(
                    || {
                        attempts.set(attempts.get() + 1);
                        std::future::ready(Err::<u8, _>(false))
                    },
                    |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
                )
                .await;
                assert_eq!(result, None);
                assert_eq!(
                    attempts.get(),
                    1,
                    "an authority or stored-state refusal is never retried as resource contention"
                );
            });
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn holder_fifo_contract_tests_projection_does_not_wait_inside_lane_attempt() {
        let started = tokio::time::Instant::now();
        let attempts = std::cell::Cell::new(0);
        let outcome = crate::gameplay_transport::without_holder_wait(async {
            Ok(projection_read(
                || {
                    attempts.set(attempts.get() + 1);
                    std::future::ready(Err::<(), _>(true))
                },
                |temporary| temporary.then(crate::gameplay_transport::HolderBusy::for_test),
            )
            .await)
        })
        .await;
        assert_eq!(
            outcome,
            Err(crate::gameplay_transport::HolderBusy::for_test())
        );
        assert_eq!(attempts.get(), 1);
        assert_eq!(tokio::time::Instant::now(), started);
    }

    #[test]
    fn the_ground_cell_codec_is_the_item_owners() {
        let cell = ground_cell(1000, 2000, -7);
        let decoded = crate::durability::spell_items_abi::decode_ground_cell(&cell).map_err(|_| ());
        assert_eq!(
            decoded.map(|cell| (cell.x, cell.y, cell.z)),
            Ok((1000, 2000, -7))
        );
    }

    #[test]
    fn reach_is_one_tile_on_the_actors_floor() {
        assert!(in_reach((10, 10, -7), (11, 9, -7)));
        assert!(in_reach((10, 10, -7), (10, 10, -7)));
        assert!(!in_reach((10, 10, -7), (12, 10, -7)));
        assert!(!in_reach((10, 10, -7), (10, 10, -6)));
    }

    #[test]
    fn the_content_revision_is_the_prefixed_digest() {
        let revision = sha256_revision([0xab; 32]);
        assert_eq!(revision.len(), 71);
        assert!(revision.starts_with("sha256:abab"));
    }
}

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
//!   not shown. A failed durable read fails the first map view of a session closed. While
//!   [`live_ground`] keeps the Ground read in the background, a live poll shows what memory has.
//! - **Containers (capability 14).** [`observe_container`] reads carried containers and proven
//!   Ground container trees within one tile on the actor's floor, under the Channel lane.

mod capture_pickup;
mod dreamer_ring;
pub(super) mod elemental_arrival;
mod floor_assembly;
mod from_memory;
mod fuse_push;
mod ground_add;
mod ground_teleport;
mod house_container;
pub(super) mod live_ground;
#[cfg(test)]
pub(super) use house_container::{HOUSE_MOVE_COMMIT_FAULT, HouseMoveCommitFault};
#[path = "loop_map_pickup.rs"]
pub(super) mod map_pickup;
mod map_sources;
mod parchment;
mod seed_drop;

use super::ComposedFreshAdmission;
use super::channel_journal::Corpses;
use super::connection::UseCommand;
use super::container_view::ContainerObservation;
use super::equipment_move::native_for_move;
use super::item_move::{LoopMove, LoopMoveRefusal, LoopMoveReplay, LoopMoveResult, LoopTarget};
use super::item_ref_admission::{
    NativeItemWeights, definition_ref, generation_item_facts, pinned_index,
};
use super::item_use::from_memory::Remembered;
use super::item_view::{ItemKey, ViewItem};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_loop_move::{
    ItemLoopContent, LoopDestination, LoopGround, LoopGroundItem, LoopMoveRequest,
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ElementalCorpses {
    #[serde(borrow)]
    keys: [&'static str; 4],
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EquippedQuivers {
    #[serde(rename = "source")]
    _source: serde::de::IgnoredAny,
    #[serde(borrow)]
    quivers: [&'static str; 8],
}
struct LoopMoveContent {
    corpse_keys: [&'static str; 4],
    quivers: [&'static str; 8],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static LOOP_ITEMS: std::sync::LazyLock<LoopMoveContent> = std::sync::LazyLock::new(|| {
    let corpses: ElementalCorpses = serde_json::from_str(include_str!(
        "../../../../../content/items/elemental-corpses.json"
    ))
    .expect("invalid elemental corpse keys");
    let quivers: EquippedQuivers = serde_json::from_str(include_str!(
        "../../../../../content/items/equipped-quivers.json"
    ))
    .expect("invalid equipped quiver keys");
    let mut items = LoopMoveContent {
        corpse_keys: corpses.keys,
        quivers: quivers.quivers,
    };
    items.corpse_keys.sort_unstable();
    items.quivers.sort_unstable();
    items
});

#[test]
fn loop_move_content_invariants() {
    assert_eq!(LOOP_ITEMS.corpse_keys.len(), 4);
    assert!(
        LOOP_ITEMS
            .corpse_keys
            .iter()
            .enumerate()
            .all(|(i, row)| !LOOP_ITEMS.corpse_keys[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(LOOP_ITEMS.quivers.len(), 8);
    assert!(
        LOOP_ITEMS
            .quivers
            .iter()
            .enumerate()
            .all(|(i, row)| !LOOP_ITEMS.quivers[..i].iter().any(|prior| prior == row))
    );
}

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
        if !LOOP_ITEMS
            .corpse_keys
            .binary_search(&definition.production_key.as_str())
            .is_ok()
            && !crate::durability::item_loop_move::rat_drag_stage(&definition.production_key)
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
            && LOOP_ITEMS
                .quivers
                .binary_search(&definition.production_key.as_str())
                .is_ok()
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

/// The server artifact, the frame and the scope generation that one projection belongs to.
type GroundPin = ([u8; 32], [u8; 32], u64);

/// The loop Ground items of one Channel as a map overlay over the bundle base, with the facts
/// the map view shows each with.
#[derive(Debug)]
pub struct LoopGroundOverlay {
    /// What it was built from: the stored rows and what memory had of drops and pickups.
    rows: Arc<Vec<LoopGroundItem>>,
    overlay: ChannelOverlay,
    facts: HashMap<[u8; 16], EntryFacts>,
    ordinals: HashMap<[u8; 16], u64>,
    native_pickup_cells: HashMap<[u8; 16], Vec<u8>>,
    ground_corpses: HashSet<[u8; 16]>,
    player_corpses: HashSet<[u8; 16]>,
    field_pin: GroundPin,
    taken_sources: std::collections::BTreeSet<u64>,
    ground_push_definition: Option<NonZeroU32>,
    seal_reset_at: Option<std::time::Instant>,
    /// How many unsaved drops had gone back before this was read.
    drops_lost: u64,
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
        field_pin: GroundPin,
        mut items: Vec<LoopGroundItem>,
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

                let key = MOVEMENT_ITEMS.ground_push;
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
        let rows = Arc::new(items.clone());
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
            rows,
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
            drops_lost: 0,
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
    /// The last one that was read, also after a change. Only good for a rough look.
    last: Option<Arc<LoopGroundOverlay>>,
    /// The epoch at which the read of `last` began.
    last_epoch: u64,
    /// What live polls show while there is no `current`.
    memory: Option<live_ground::MemoryGround>,
    /// What live polls have shown of memory since the running background read began.
    since_refresh: Option<live_ground::Unsaved>,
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
    /// One live poll at a time builds the picture that all of them share.
    merging: tokio::sync::Mutex<()>,
    /// Whether the background keeps the Ground read, so that a live poll need not.
    kept: std::sync::atomic::AtomicBool,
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

    /// Whether the current projection shows that `item` is no corpse on this Ground.
    /// False without a current projection: the caller then reads Ground custody.
    pub(super) fn excludes_corpse(&self, item: &[u8; 16]) -> bool {
        self.cached()
            .1
            .is_some_and(|ground| !ground.ground_corpses.contains(item))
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
        live: &std::collections::BTreeSet<[u8; 16]>,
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

    /// The Ground is read again if the last read has one of `gone`.
    pub(super) fn forget_corpses(&self, gone: &std::collections::BTreeSet<[u8; 16]>) {
        if let Ok(mut state) = self.state.lock()
            && state.current.as_ref().is_some_and(|current| {
                gone.iter().any(|item| {
                    current.ground_corpses.contains(item) || current.player_corpses.contains(item)
                })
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

    /// The Ground as it was read last. Something may have changed since.
    fn last_read(&self) -> Option<Arc<LoopGroundOverlay>> {
        self.state.lock().ok()?.last.clone()
    }

    fn store(&self, epoch: u64, built: &Arc<LoopGroundOverlay>) {
        if let Ok(mut state) = self.state.lock()
            && state.epoch == epoch
        {
            state.current = Some(built.clone());
            state.last = Some(built.clone());
            state.last_epoch = epoch;
            state.memory = None;
            state.synchronize_sculpture = false;
        }
    }
}
/// [`projection_read`] for a player's view: background passes yield the holder to it while it
/// waits, as they do for every other foreground owner.
pub(super) async fn foreground_projection_read<T, E, F, Fut>(
    root: &crate::durability::DurabilityRoot,
    read: F,
    busy: impl Fn(&E) -> Option<super::HolderBusy>,
) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let _foreground = root.foreground_demand().ok();
    projection_read(read, busy).await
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

include!("loop_move/ground_projection.rs");
include!("loop_move/item_movement.rs");
include!("loop_move/movement_support.rs");
include!("loop_move/container_observation.rs");

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MovementItemsContent {
    ground_push: &'static str,
    gold_pouch: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static MOVEMENT_ITEMS: std::sync::LazyLock<MovementItemsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/movement-roles.json"
    ))
    .expect("invalid items/movement-roles content")
});

#[test]
fn load_movement_items_content() {
    assert!(!MOVEMENT_ITEMS.ground_push.is_empty());
}

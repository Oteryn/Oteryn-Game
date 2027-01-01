//! Core part of `gameplay_transport::loop_move`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementItemsContent {
    pub ground_push: &'static str,
    pub gold_pouch: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static MOVEMENT_ITEMS: std::sync::LazyLock<MovementItemsContent> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/movement-roles.json"
        ))
        .expect("invalid items/movement-roles content")
    });

#[test]
fn load_movement_items_content() {
    assert!(!MOVEMENT_ITEMS.ground_push.is_empty());
}

pub mod elemental_arrival;
pub mod from_memory;
pub mod live_ground;
pub mod map_pickup;
pub mod step_ground;

use super::connection::UseCommand;
use super::item_ref_admission::NativeItemWeights;
use super::item_ref_admission::definition_ref;
use super::item_use::from_memory::Remembered;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_loop_move::LoopGroundItem;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_transfer::ItemDefinitionFacts;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::AdmissionOwners;
use crate::map::WorldBase;
use crate::map::overlay::AddedItem;
use crate::map::overlay::ChannelOverlay;
use crate::map::overlay::EntryId;
use crate::map::overlay::TilePos;
use crate::map::overlay::map_revision;
use crate::map::view;
use crate::map::view::EntryFacts;
use crate::map::view::MapFacts;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use sha2::Digest;
use sha2::Sha256;
use std::collections::HashMap;
use std::collections::HashSet;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::Mutex;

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
    fn blocks_step(&self, definition: &TypedDefinitionRef) -> bool {
        self.0
            .item_policy(&definition.production_key, &definition.revision_ref)
            .is_none_or(|policy| policy.record().attributes.blocks_movement != Some(false))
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
pub type GroundPin = ([u8; 32], [u8; 32], u64);

/// The loop Ground items of one Channel as a map overlay over the bundle base, with the facts
/// the map view shows each with.
#[derive(Debug)]
pub struct LoopGroundOverlay {
    /// What it was built from: the stored rows and what memory had of drops and pickups.
    pub rows: Arc<Vec<LoopGroundItem>>,
    pub overlay: ChannelOverlay,
    pub facts: HashMap<[u8; 16], EntryFacts>,
    pub ordinals: HashMap<[u8; 16], u64>,
    pub native_pickup_cells: HashMap<[u8; 16], Vec<u8>>,
    pub ground_corpses: HashSet<[u8; 16]>,
    pub player_corpses: HashSet<[u8; 16]>,
    pub field_pin: GroundPin,
    pub taken_sources: std::collections::BTreeSet<u64>,
    pub ground_push_definition: Option<NonZeroU32>,
    pub seal_reset_at: Option<std::time::Instant>,
    /// How many unsaved drops had gone back before this was read.
    pub drops_lost: u64,
}

impl LoopGroundOverlay {
    pub fn appearance(&self, item: [u8; 16]) -> Option<u32> {
        self.facts
            .get(&item)
            .map(|entry| u32::from(entry.appearance_id))
    }

    pub fn build_with_native(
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
    pub fn ground_ordinal(&self, item: &[u8; 16]) -> Option<u64> {
        self.ordinals.get(item).copied()
    }

    /// Where a loop Ground item lies.
    pub fn ground_entry(&self, item: &[u8; 16]) -> Option<(TilePos, EntryId)> {
        self.overlay.ground_entry(item)
    }

    pub fn player_corpse_cell(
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
    pub inner: &'a F,
    pub ground: &'a HashMap<[u8; 16], EntryFacts>,
    pub ground_push_definition: Option<NonZeroU32>,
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
pub struct CacheState {
    pub published_parchment_removal: Option<[u8; 16]>,
    pub synchronize_sculpture: bool,
    pub epoch: u64,
    /// Advances with `epoch`, except for a change that no step could meet.
    pub hazard_epoch: u64,
    /// Advances when a map cask may have been used up.
    pub cask_epoch: u64,
    /// The cells a step reads from the store.
    pub step_ground: Option<Arc<step_ground::StepGround>>,
    pub current: Option<Arc<LoopGroundOverlay>>,
    /// The last one that was read, also after a change. Only good for a rough look.
    pub last: Option<Arc<LoopGroundOverlay>>,
    /// The epoch at which the read of `last` began.
    pub last_epoch: u64,
    /// What live polls show while there is no `current`.
    pub memory: Option<live_ground::MemoryGround>,
    /// What live polls have shown of memory since the running background read began.
    pub since_refresh: Option<live_ground::Unsaved>,
    pub cask_collision: Option<CaskCollisionPin>,
    pub pending_origins: std::collections::BTreeMap<u64, CommandRef>,
    pub uncertain_origins: std::collections::BTreeMap<u64, Arc<map_pickup::UncertainOrigin>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CaskCollisionPin {
    pub scope: crate::foundation::RuntimeScopeRefV1,
    pub generation: u64,
    pub bundle: [u8; 32],
    pub reset_epoch: u64,
    pub cask_epoch: u64,
}

/// The Channel's loop Ground overlay, read once after each change. A leaf lock, never held
/// across an await.
#[derive(Debug, Default)]
pub struct LoopGroundCache {
    pub state: Mutex<CacheState>,
    /// One live poll at a time builds the picture that all of them share.
    pub merging: tokio::sync::Mutex<()>,
    /// Whether the background keeps the Ground read, so that a live poll need not.
    pub kept: std::sync::atomic::AtomicBool,
    /// Wakes the background that reads the list of a step's cells.
    pub hazard: tokio::sync::Notify,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_parchment_publication: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_after_parchment_mint: std::sync::atomic::AtomicBool,
}

/// Cancellation after a COMMIT must also discard any pre-commit map projection.
pub struct GroundChange<'a>(pub Option<&'a LoopGroundCache>);
impl Drop for GroundChange<'_> {
    fn drop(&mut self) {
        if let Some(cache) = self.0 {
            cache.invalidate();
        }
    }
}

/// A failed or cancelled write may still commit Ground custody.
pub struct SculptureGroundChange<'a>(pub &'a LoopGroundCache);

impl Drop for SculptureGroundChange<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.synchronize_sculpture = true;
        }
        self.0.invalidate();
    }
}

impl LoopGroundCache {
    pub fn sculpture_change(&self) -> SculptureGroundChange<'_> {
        SculptureGroundChange(self)
    }

    /// A drop or pickup may have changed the Ground: the next read rebuilds.
    /// It may also have put something there that a step meets.
    pub fn invalidate(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.epoch = state.epoch.wrapping_add(1);
            state.hazard_epoch = state.hazard_epoch.wrapping_add(1);
            state.current = None;
        }
        self.hazard.notify_one();
    }

    /// Whether the current projection shows that `item` is no corpse on this Ground.
    /// False without a current projection: the caller then reads Ground custody.
    pub fn excludes_corpse(&self, item: &[u8; 16]) -> bool {
        self.cached()
            .1
            .is_some_and(|ground| !ground.ground_corpses.contains(item))
    }

    pub fn epoch(&self) -> Option<u64> {
        self.state.lock().ok().map(|state| state.epoch)
    }

    /// An unresolved map MINT origin is still part of the scene census even
    /// while its visual origin is hidden. None means the cache lock failed.
    pub fn pending_origin(&self, key: u64) -> Option<Option<CommandRef>> {
        self.state
            .lock()
            .ok()
            .map(|state| state.pending_origins.get(&key).copied())
    }

    /// Read only a non-invalidated projection of this exact live Channel pin.
    pub fn current_for(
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
    pub fn reconcile_ground_corpses(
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
    pub fn forget_corpses(&self, gone: &std::collections::BTreeSet<[u8; 16]>) {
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

    pub fn cached(&self) -> (u64, Option<Arc<LoopGroundOverlay>>, bool) {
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
    pub fn last_read(&self) -> Option<Arc<LoopGroundOverlay>> {
        self.state.lock().ok()?.last.clone()
    }

    /// The Ground that decides a throw. The way to a tile that is not `beside` the thrower may
    /// have been closed since the last read, so only a picture of now shows it.
    pub fn throw_picture(&self, beside: bool) -> Option<Arc<LoopGroundOverlay>> {
        if beside {
            self.last_read()
        } else {
            self.cached().1
        }
    }

    pub fn store(&self, epoch: u64, built: &Arc<LoopGroundOverlay>) {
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

/// The 10-byte Ground cell codec of the item owner (x i32 BE, y i32 BE, floor i16 BE).
pub fn ground_cell(x: i32, y: i32, floor: i16) -> Vec<u8> {
    let mut cell = Vec::with_capacity(10);
    cell.extend_from_slice(&x.to_be_bytes());
    cell.extend_from_slice(&y.to_be_bytes());
    cell.extend_from_slice(&floor.to_be_bytes());
    cell
}

pub fn sha256_revision(digest: [u8; 32]) -> String {
    let mut revision = String::with_capacity(71);
    revision.push_str("sha256:");
    for byte in digest {
        revision.push_str(&format!("{byte:02x}"));
    }
    revision
}

/// Why a lane-held Ground read returned no projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneGroundError {
    /// Retry outside the lane through the holder FIFO.
    HolderBusy(super::HolderBusy),
    /// The projection cannot be built for this scope or pin.
    Unavailable,
}

pub struct SourceRelocationControlLost;

/// One move of command 9 through the loop owner. A dead actor, a pending spell commit, another
/// Channel generation, a fixture World for a Ground move, a session without an item fence or a
/// unsupported source is refused before any durable write; a Ground cell out
/// of reach is `TooFar`; a durable failure is `Unknown`.
/// A transient durability error other than a refused holder checkout, which is
/// [`super::checkout_outcome`]'s alone.
pub fn retryable_move_error(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    matches!(
        error,
        DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
    )
}

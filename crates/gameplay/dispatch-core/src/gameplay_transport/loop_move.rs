//! Core part of `gameplay_transport::loop_move`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod elemental_arrival;

use super::item_ref_admission::NativeItemWeights;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::ItemDefinitionFacts;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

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

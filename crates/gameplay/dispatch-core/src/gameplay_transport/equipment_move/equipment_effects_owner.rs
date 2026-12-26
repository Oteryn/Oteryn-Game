//! Core part of `gameplay_transport::equipment_move::equipment_effects_owner`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod combat_charges;

use crate::content::ReferenceEquipmentSlot;
use crate::content::ReferenceItemField;
use crate::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_domain::domain::death::EquipmentSlot;

/// Durable slot codes are neither wire discriminants nor death draw indexes.
pub fn canonical_slot(slot: u8) -> Option<(EquipmentSlot, ReferenceEquipmentSlot)> {
    Some(match slot {
        1 => (EquipmentSlot::Head, ReferenceEquipmentSlot::Head),
        7 => (EquipmentSlot::Necklace, ReferenceEquipmentSlot::Amulet),
        9 => (EquipmentSlot::Container, ReferenceEquipmentSlot::Container),
        2 => (EquipmentSlot::Armor, ReferenceEquipmentSlot::Torso),
        5 => (EquipmentSlot::RightHand, ReferenceEquipmentSlot::Weapon),
        6 => (EquipmentSlot::LeftHand, ReferenceEquipmentSlot::Shield),
        3 => (EquipmentSlot::Legs, ReferenceEquipmentSlot::Legs),
        4 => (EquipmentSlot::Feet, ReferenceEquipmentSlot::Feet),
        8 => (EquipmentSlot::Ring, ReferenceEquipmentSlot::Ring),
        10 => (EquipmentSlot::Ammo, ReferenceEquipmentSlot::Extra),
        _ => return None,
    })
}

pub fn in_own_slot(
    semantics: &crate::content::ReferenceItemSemantics,
    semantic_slot: ReferenceEquipmentSlot,
) -> bool {
    matches!(&semantics.equipment, ReferenceItemField::Known(group)
    if matches!(&group.patterns, ReferenceItemField::Known(patterns)
        if patterns.iter().any(|pattern| match pattern.primary_slot {
            ReferenceItemField::Known(primary) => primary == semantic_slot
                || matches!((primary, semantic_slot), (ReferenceEquipmentSlot::Weapon, ReferenceEquipmentSlot::Shield) | (ReferenceEquipmentSlot::Shield, ReferenceEquipmentSlot::Weapon)),
            _ => false,
        })))
}

/// Speed from the qualified worn read. Resolve the imbuement cutoff when the
/// recipient uses the read, including after any intervening awaits.
pub struct WornEquipmentSpeed {
    base: i32,
    swiftness: Vec<(String, i32)>,
    availability: ImbuementAvailability,
}

impl WornEquipmentSpeed {
    pub fn new(
        base: i32,
        swiftness: Vec<(String, i32)>,
        availability: ImbuementAvailability,
    ) -> Self {
        Self {
            base,
            swiftness,
            availability,
        }
    }

    pub fn current(&self) -> i64 {
        i64::from(self.base)
            + self
                .swiftness
                .iter()
                .filter(|(occurrence, _)| !self.availability.is_suspended(occurrence))
                .map(|(_, points)| i64::from(*points))
                .sum::<i64>()
    }
}

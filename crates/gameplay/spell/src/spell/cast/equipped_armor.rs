//! ARMOR-MITIGATION-1 / SHIELD-DEFENCE-1 / EQUIP-PROTECTION-1: the worn armor total, the
//! hands' defence and the worn physical protection a creature hit on the player reads.

use super::PlayerSpellState;
use oteryn_gameplay_combat_rules::attack::formulas::DefenceSource;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::player_defence::HandDefence;
use oteryn_gameplay_content::content::ReferenceRationalPercent;

/// Values of the current fenced worn projection at an effect read.
#[derive(Debug)]
pub struct TimedEquipmentValues {
    pub skills: [u32; 8],
    pub speed: i32,
    pub protections: std::collections::BTreeMap<
        oteryn_gameplay_content::content::ReferenceResistanceKind,
        ReferenceRationalPercent,
    >,
    pub offence: EquippedOffence,
}

/// A live owner can expire or suspend individual occurrences between equipment
/// commits. Reads must be synchronous and independent of durability.
pub trait TimedEquipmentSource: std::fmt::Debug + Send + Sync {
    fn values(&self) -> std::sync::Arc<TimedEquipmentValues>;
    fn record_pvp_fight(&self, at_us: u64, until_us: u64);
    fn set_alive(&self, alive: bool);
}

/// Spell successors share the exact equipment projection installed by the owner.
#[derive(Debug, Clone)]
pub struct TimedEquipment(pub std::sync::Arc<dyn TimedEquipmentSource>);

impl PartialEq for TimedEquipment {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for TimedEquipment {}

impl PlayerSpellState {
    pub fn install_timed_equipment(&mut self, equipment: Option<TimedEquipment>) {
        self.timed_equipment = equipment;
    }

    pub fn record_timed_equipment_pvp_fight(&self, at_us: u64, until_us: u64) {
        if let Some(equipment) = &self.timed_equipment {
            equipment.0.record_pvp_fight(at_us, until_us);
        }
    }

    /// Called after the authoritative vitals transition has committed.
    pub fn sync_timed_equipment_life(&self, before: &Self) {
        let alive = self.health != 0;
        if alive != (before.health != 0)
            && let Some(equipment) = &self.timed_equipment
        {
            equipment.0.set_alive(alive);
        }
    }

    pub(in crate::spell) fn timed_equipment_values(
        &self,
    ) -> Option<std::sync::Arc<TimedEquipmentValues>> {
        self.timed_equipment
            .as_ref()
            .map(|equipment| equipment.0.values())
    }

    /// Install the equipment owner's current active-form mana shield contribution.
    pub fn install_equipped_mana_shield(&mut self, active: bool) {
        self.equipped_mana_shield = active;
    }

    /// The armor of the worn equipment (`Player::getArmor`), installed at admission and after
    /// every committed equipment move; 0 before any install.
    #[must_use]
    pub const fn equipped_armor(&self) -> u32 {
        self.equipped_armor
    }

    /// Replace the worn armor with the total of a fresh committed equipment read.
    pub fn install_equipped_armor(&mut self, armor: u32) {
        self.equipped_armor = armor;
    }

    /// What the hands defend with (`Player::getShieldAndWeapon`), installed with the armor;
    /// `None` before any install or while a held item's weapon facts are not known.
    #[must_use]
    pub const fn equipped_defence(&self) -> Option<HandDefence> {
        self.equipped_defence
    }

    /// What the hands block a hit with: their defence and the selected defence perks of the held
    /// weapon's proficiency (Crystal player.cpp:647-689 `getDefense`). A shield blocks with the
    /// weapon's shield perk only; bare hands have no perk.
    #[must_use]
    pub fn blocking_defence(&self) -> Option<HandDefence> {
        let hand = self.equipped_defence?;
        let (defence, shield) = self.wheel_equipment.map_or((0, 0), |hands| {
            (hands.proficiency_defense, hands.proficiency_shield_modifier)
        });
        let perks = match hand.source {
            DefenceSource::Shield => shield,
            DefenceSource::Weapon | DefenceSource::WeaponWithoutDefence => {
                defence.saturating_add(shield)
            }
            DefenceSource::Fist | DefenceSource::Creature => 0,
        };
        Some(HandDefence {
            value: hand.value.saturating_add_signed(perks),
            ..hand
        })
    }

    /// Replace the hands' defence with that of a fresh committed equipment read.
    pub fn install_equipped_defence(&mut self, defence: Option<HandDefence>) {
        self.equipped_defence = defence;
    }

    /// The summed physical protection of the worn equipment (EQUIP-0 §3.3), installed with the
    /// armor; `None` before any install or while nothing worn protects against physical damage.
    #[must_use]
    pub const fn equipped_physical_protection(&self) -> Option<ReferenceRationalPercent> {
        self.equipped_physical_protection
    }

    /// Replace the physical protection with that of a fresh committed equipment read.
    pub fn install_equipped_physical_protection(
        &mut self,
        protection: Option<ReferenceRationalPercent>,
    ) {
        self.equipped_physical_protection = protection;
    }

    /// Direct ice protection from the last committed equipment read; fields are separate.
    #[must_use]
    pub fn equipped_ice_protection(&self) -> Option<ReferenceRationalPercent> {
        self.equipped_element_protection(
            oteryn_gameplay_content::content::ReferenceResistanceKind::Ice,
        )
    }

    /// Replace direct ice protection on admission or a committed equipment move.
    pub fn install_equipped_ice_protection(
        &mut self,
        protection: Option<ReferenceRationalPercent>,
    ) {
        self.equipped_ice_protection = protection;
    }

    /// Direct energy protection from the last committed equipment read; fields are separate.
    #[must_use]
    pub fn equipped_energy_protection(&self) -> Option<ReferenceRationalPercent> {
        self.equipped_element_protection(
            oteryn_gameplay_content::content::ReferenceResistanceKind::Energy,
        )
    }

    /// Replace direct energy protection on admission or a committed equipment move.
    pub fn install_equipped_energy_protection(
        &mut self,
        protection: Option<ReferenceRationalPercent>,
    ) {
        self.equipped_energy_protection = protection;
    }

    /// Direct fire protection from the last committed equipment read; fields are separate.
    #[must_use]
    pub fn equipped_fire_protection(&self) -> Option<ReferenceRationalPercent> {
        self.equipped_element_protection(
            oteryn_gameplay_content::content::ReferenceResistanceKind::Fire,
        )
    }

    /// Replace direct fire protection on admission or a committed equipment move.
    pub fn install_equipped_fire_protection(
        &mut self,
        protection: Option<ReferenceRationalPercent>,
    ) {
        self.equipped_fire_protection = protection;
    }

    /// Direct holy protection from the last committed equipment read.
    #[must_use]
    pub fn equipped_holy_protection(&self) -> Option<ReferenceRationalPercent> {
        self.equipped_element_protection(
            oteryn_gameplay_content::content::ReferenceResistanceKind::Holy,
        )
    }

    /// Replace direct holy protection on admission or a committed equipment move.
    pub fn install_equipped_holy_protection(
        &mut self,
        protection: Option<ReferenceRationalPercent>,
    ) {
        self.equipped_holy_protection = protection;
    }

    /// Replace direct elemental protection from the current equipment owner.
    pub fn install_equipped_element_protection(
        &mut self,
        element: oteryn_gameplay_content::content::ReferenceResistanceKind,
        protection: Option<ReferenceRationalPercent>,
    ) {
        use oteryn_gameplay_content::content::ReferenceResistanceKind as Kind;
        match element {
            Kind::Physical => self.install_equipped_physical_protection(protection),
            Kind::Fire => self.install_equipped_fire_protection(protection),
            Kind::Ice => self.install_equipped_ice_protection(protection),
            Kind::Energy => self.install_equipped_energy_protection(protection),
            Kind::Holy => self.install_equipped_holy_protection(protection),
            _ => {
                if let Some(protection) = protection {
                    self.equipped_element_protections
                        .insert(element, protection);
                } else {
                    self.equipped_element_protections.remove(&element);
                }
            }
        }
    }

    /// Current protection against an admitted direct damage element; fields are separate.
    #[must_use]
    pub fn equipped_element_protection(
        &self,
        element: oteryn_gameplay_content::content::ReferenceResistanceKind,
    ) -> Option<ReferenceRationalPercent> {
        use oteryn_gameplay_content::content::ReferenceResistanceKind as Kind;
        if element != Kind::Physical
            && let Some(values) = self.timed_equipment_values()
        {
            return values.protections.get(&element).copied();
        }
        match element {
            Kind::Physical => self.equipped_physical_protection(),
            Kind::Fire => self.equipped_fire_protection,
            Kind::Ice => self.equipped_ice_protection,
            Kind::Energy => self.equipped_energy_protection,
            Kind::Holy => self.equipped_holy_protection,
            _ => self.equipped_element_protections.get(&element).copied(),
        }
    }

    /// PARITY-EQUIP-MODIFIERS-1: the critical hit and leech of the worn equipment, installed with
    /// the armor; zero before any install.
    #[must_use]
    pub fn equipped_offence(&self) -> EquippedOffence {
        self.timed_equipment_values().map_or_else(
            || self.equipped_offence.clone(),
            |values| values.offence.clone(),
        )
    }

    /// Replace the offence with that of a fresh committed equipment read.
    pub fn install_equipped_offence(&mut self, offence: EquippedOffence) {
        self.equipped_offence = offence;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::spell::Vocation;
    use crate::spell::cast::CharacterCastFacts;

    #[test]
    fn a_fresh_actor_wears_no_armor_until_an_install_replaces_it() {
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 8,
                magic_level: 0,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        let revision = state.revision();
        assert_eq!(state.equipped_armor(), 0);
        state.install_equipped_armor(17);
        assert_eq!(state.equipped_armor(), 17);
        state.install_equipped_armor(4);
        assert_eq!(state.equipped_armor(), 4, "an install replaces, never adds");
        assert_eq!(state.equipped_physical_protection(), None);
        let protection = ReferenceRationalPercent {
            numerator: 7,
            denominator: 1,
        };
        state.install_equipped_physical_protection(Some(protection));
        assert_eq!(state.equipped_physical_protection(), Some(protection));
        state.install_equipped_physical_protection(None);
        assert_eq!(state.equipped_physical_protection(), None);
        assert_eq!(state.equipped_offence(), EquippedOffence::default());
        let offence = EquippedOffence {
            critical_chance: 500,
            critical_damage: 2500,
            life_leech: 1800,
            mana_leech: 100,
            ..EquippedOffence::default()
        };
        state.install_equipped_offence(offence.clone());
        assert_eq!(state.equipped_offence(), offence);
        assert_eq!(state.revision(), revision, "armor is no vitals write");
    }

    #[test]
    fn a_leech_restores_up_to_the_maxima_in_one_vitals_write() {
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 8,
                magic_level: 0,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        assert_eq!(
            state.after_leech(10, 10),
            None,
            "full vitals restore nothing"
        );
        state.health = 100;
        state.mana = 85;
        let next = state.after_leech(20, 10).unwrap();
        assert_eq!((next.vitals().health, next.vitals().mana), (120, 90));
        assert_eq!(next.revision(), state.revision() + 1);
        assert_eq!(state.after_leech(0, 0), None);
        state.health = 0;
        assert_eq!(state.after_leech(20, 10), None, "the dead leech nothing");
    }
}

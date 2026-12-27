//! Core part of `gameplay_transport::spell_access_facts`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ActiveGeneration;
use crate::content::ProjectV2RangedWeapon;
use crate::durability::character_equipment::EquippedItem;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::CommandRef;

/// The durable part of [`load_owned_cast_facts_in_transaction`]: it reads under the cast's
/// transaction without any Channel guard. Only [`qualify_owned_cast_read`], under the guards,
/// turns it into cast facts (ARCH-SPELL-LOCK-2 §1.6).
pub struct OwnedCastRead {
    pub quiver_ammunition: Vec<EquippedItem>,
    pub raw: crate::durability::character_equipment::RawCastDurableFacts,
    pub wheel: Option<(
        crate::durability::character_wheel::CurrentWheelCastRead,
        std::sync::Arc<crate::durability::character_wheel::WheelRuleset>,
    )>,
}

impl OwnedCastRead {
    /// A read of a caster without a quiver and without a Wheel.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(
        raw: crate::durability::character_equipment::RawCastDurableFacts,
    ) -> Self {
        Self {
            quiver_ammunition: Vec::new(),
            raw,
            wheel: None,
        }
    }

    /// What a background read found about its caster, before a command asks for it.
    pub fn ahead(
        raw: crate::durability::character_equipment::RawCastDurableFacts,
        quiver_ammunition: Vec<EquippedItem>,
        wheel: Option<crate::durability::character_wheel::CurrentWheelCastRead>,
        ruleset: Option<std::sync::Arc<crate::durability::character_wheel::WheelRuleset>>,
    ) -> Self {
        Self {
            quiver_ammunition,
            raw,
            wheel: wheel.zip(ruleset),
        }
    }

    /// The fence that this read was made under.
    pub fn fence(&self) -> &CurrentCharacterItemFence {
        &self.raw.fence
    }

    /// Whether the Character still wears what this read found.
    pub fn wears(&self, worn: &crate::durability::character_equipment::EquipmentSnapshot) -> bool {
        let read = &self.raw.equipment;
        read.revision == worn.revision
            && read.combat_mode == worn.combat_mode
            && read.items == worn.items
    }

    /// The same facts for a later command of the session. The level is the played one, which
    /// the stored one follows, and `quiver` is what the quiver holds by now.
    pub fn for_command(
        &self,
        command: CommandRef,
        level: u32,
        quiver: Option<&[EquippedItem]>,
        active: &ActiveGeneration,
    ) -> Option<Self> {
        let native = active.native_gameplay()?;
        let mut raw = self.raw.clone();
        raw.command = command;
        raw.level = level;
        let wheel = match &self.wheel {
            Some((read, ruleset)) => Some((read.beside(&raw)?, std::sync::Arc::clone(ruleset))),
            None => None,
        };
        let quiver_ammunition = match quiver {
            Some(quiver) if draws_from_a_quiver(native, &raw.equipment) => quiver.to_vec(),
            _ => self.quiver_ammunition.clone(),
        };
        Some(Self {
            quiver_ammunition,
            raw,
            wheel,
        })
    }
}

pub fn draws_from_a_quiver(
    native: &crate::content::native_gameplay::NativeGameplayState,
    equipment: &crate::durability::character_equipment::EquipmentSnapshot,
) -> bool {
    equipment.items.iter().any(|item| {
        item.slot == 5
            && native
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .is_some_and(|policy| {
                    matches!(
                        policy.record().authoring.ranged,
                        Some(ProjectV2RangedWeapon::Distance { .. })
                    )
                })
    })
}

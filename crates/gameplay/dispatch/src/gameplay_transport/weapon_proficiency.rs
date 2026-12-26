//! The weapon proficiency of `oteryn-gameplay-dispatch-progression` as the other features use it.
use super::task_board::host::ClockCheckpointError;
use crate::spell::{SpellDefinition, owned_cast_facts::OwnedCastFacts};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::{
    KillDispatch, LiveProficiencyTrack, ProductionProficiencyCatalogue, ProficiencyAttackEffects,
    WeaponProficiencyDispatch,
};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::shaping;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency::ProductionProficiencyShaping;

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn load_proficiency_equipment(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Result<(), ClockCheckpointError> {
        self.progression()
            .load_proficiency_equipment(session, equipment)
            .await
    }

    pub(super) fn equipped_proficiency_defense(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<(Option<String>, i32, i32)> {
        self.progression()
            .equipped_proficiency_defense(session, equipment)
    }

    pub(super) async fn install_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        self.progression()
            .install_proficiency_equipment(runtime, actor, session, equipment)
            .await
    }

    pub(in crate::gameplay_transport) async fn install_house_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        self.progression()
            .install_house_proficiency_equipment(runtime, actor, session, fence, equipment)
            .await
    }

    pub(in crate::gameplay_transport) fn install_cast_proficiency(
        &self,
        spell: &SpellDefinition,
        owned: &mut OwnedCastFacts,
    ) {
        self.progression().install_cast_proficiency(spell, owned)
    }
}

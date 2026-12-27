//! EQUIP-0 §3–§4: derive only from the equipment owner and the Channel's pinned content.

use super::super::timed_item_clock::ClockCheckpointError;
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::native_gameplay::NativeGameplayState;
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::{ReferenceEquipmentSlot, ReferenceItemField};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_combat_rules::resolution::player_defence::HandDefence;
#[cfg(test)]
use oteryn_gameplay_content::content::item_abilities::item_ability_profile;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_items::equipment_effects::EquipmentEffects;

#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Mutex;

#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::imbuement::EquippedImbuement;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::cast::TimedEquipmentSource;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::in_own_slot;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::{equipment_effects_inner, equipped_offence_inner};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::speed_term_with_imbuements;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::equipped_offence;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::speed_term;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::{equipped_mantra};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::WornEquipmentSpeed;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::{AdmissionEffects, equipped_mana_shield};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::{equipped_armor, equipped_defence};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::equipment_effects;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::equipment_effects_owner::{
    equipped_regeneration, install_suppressions, install_worn_conditions,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::equipment_effects_owner::{
    equipped_invisibility, equipped_wheel_hands, install_prepared_effects, physical_protection,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::equipment_effects_owner::ADMISSION_IMBUEMENT_CHECKOUT;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn read_admission_effects(
        &self,
        session: crate::foundation::GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.movement().read_admission_effects(session).await
    }

    pub(in crate::gameplay_transport) async fn read_displayed_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.movement().read_displayed_effects(actor, session).await
    }

    pub(in crate::gameplay_transport) async fn read_admission_effects_within(
        &self,
        session: crate::foundation::GameSessionId,
        entry: Option<(&AdmissionRetryBudget<'_>, CurrentCharacterGameplayFence)>,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.movement()
            .read_admission_effects_within(session, entry)
            .await
    }

    pub(in crate::gameplay_transport) async fn read_house_admission_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.movement()
            .read_house_admission_effects(actor, session, fence)
            .await
    }

    pub(in crate::gameplay_transport) async fn read_house_equipment_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        clock: bool,
    ) -> Result<Option<AdmissionEffects>, ClockCheckpointError> {
        self.movement()
            .read_house_equipment_effects(actor, session, fence, clock)
            .await
    }

    pub(in crate::gameplay_transport) async fn read_activity_death_effects(
        &self,
        expected: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.movement().read_activity_death_effects(expected).await
    }

    pub(in crate::gameplay_transport) async fn read_fenced_equipment_effects(
        &self,
        expected: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ClockCheckpointError> {
        self.movement()
            .read_fenced_equipment_effects(expected)
            .await
    }

    pub(in crate::gameplay_transport) async fn install_admission_suppressions(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        self.movement()
            .install_admission_suppressions(runtime, actor, session, effects)
            .await
    }

    pub(in crate::gameplay_transport) async fn install_house_admission_suppressions(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        self.movement()
            .install_house_admission_suppressions(runtime, actor, session, fence, effects)
            .await
    }
}

#[cfg(test)]
#[path = "equipment_effects_owner_tests.rs"]
pub(in crate::gameplay_transport) mod tests;

#[path = "equipment_combat_charges.rs"]
pub(in crate::gameplay_transport) mod combat_charges;

#[path = "equipment_field.rs"]
mod field;

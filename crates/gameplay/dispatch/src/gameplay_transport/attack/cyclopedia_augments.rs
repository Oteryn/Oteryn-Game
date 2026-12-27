//! Read-only spell modifiers from the same owners used by a current cast.
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
use oteryn_gameplay_content::content::item_spell_augments::{
    ItemSpellAugment, ItemSpellAugmentKind as K,
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::cyclopedia::augments::{
    Capture, gem,
};
use oteryn_gameplay_progression::{wheel::WheelStages, wheel_effects::WheelRuntimeEffects};
use oteryn_protocol_oteryn::cyclopedia_character::offence::Snapshot;
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia_character::offence::{Effect, SourceKind};
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn capture_cyclopedia_augments(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
        native: &NativeGameplayState,
        wheel: Option<&WheelRuntimeEffects>,
        stages: &WheelStages,
    ) -> Result<Snapshot, ()> {
        self.combat()
            .capture_cyclopedia_augments(session, equipment, native, wheel, stages)
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "cyclopedia_augments_tests.rs"]
mod tests;

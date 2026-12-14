//! Only a qualified Ghulosh Instance gets the Crystal child policy and callback vector.
use super::*;
use crate::content::{
    bosses::activity_template::{QualifiedActivityRoomTemplate, library},
    native_creature_death_events::{QualifiedNativeDeathEvent, QualifiedNativeDeathEvents},
    native_gameplay::NativeGameplayState,
};

const SCRIPT: &str =
    "data-global/scripts/quests/the_secret_library_quest/library_area/creaturescripts_ghulosh.lua";
const SCRIPT_DIGEST: [u8; 32] = [
    0x80, 0x33, 0xc2, 0x9b, 0x76, 0x74, 0xdb, 0x17, 0xa8, 0x82, 0x59, 0xab, 0xe5, 0xe1, 0xdd, 0x54,
    0x1d, 0x7d, 0x8a, 0x5d, 0x4c, 0xce, 0xfe, 0x41, 0xb4, 0xcc, 0x94, 0xf2, 0xdb, 0x4f, 0xab, 0x9a,
];

impl NativeGameplayState {
    pub fn activity_creature_policies(
        &self,
        template: &QualifiedActivityRoomTemplate,
    ) -> Result<CompiledCreaturePolicies, CarrierError> {
        let mut policies = self.policies().clone();
        if !template.is_ghulosh() {
            return Ok(policies);
        }
        let deathgaze = policies
            .policies
            .iter_mut()
            .find(|policy| policy.definition_key == library::DEATHGAZE)
            .map(Arc::make_mut)
            .ok_or(CarrierError::InvalidSpawnDefinition)?;
        // The Secret Library Quest/Spoiler gives the Deathgaze no player
        // damage intake. Keep the native elemental table, including drown.
        // The existing attackability guard also rejects raw player agony.
        deathgaze.flags.attackable = false;

        let concentrated = policies
            .policies
            .iter_mut()
            .find(|policy| policy.definition_key == library::CONCENTRATED_DEATH)
            .map(Arc::make_mut)
            .ok_or(CarrierError::InvalidSpawnDefinition)?;
        // Crystal concentrated_death.lua:16-17,83-94.
        concentrated.maximum_health = 10_000;
        concentrated.resistances.clear();
        concentrated.damage_immunities.clear();

        for key in [library::BOOK, library::CONCENTRATED_DEATH] {
            let row = self
                .creature_profiles()
                .records
                .iter()
                .find(|record| record.profile.target.key == key)
                .ok_or(CarrierError::InvalidSpawnDefinition)?;
            policies
                .native_death_events
                .retain(|events| events.creature() != &row.profile.target);
            policies.native_death_events.push(Arc::new(
                QualifiedNativeDeathEvents::from_qualified_profile(
                    row.profile.clone(),
                    self.source_digest(),
                    vec![QualifiedNativeDeathEvent::from_qualified_source(
                        1,
                        library::DEATH_CALLBACK.into(),
                        SCRIPT.into(),
                        SCRIPT_DIGEST,
                    )],
                )
                .ok_or(CarrierError::InvalidSpawnDefinition)?,
            ));
        }
        Ok(policies)
    }
}

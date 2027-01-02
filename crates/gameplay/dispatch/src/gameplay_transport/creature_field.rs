//! Field entry and residual ticks use the actual native creature store/HP owner.
use super::{ComposedFreshAdmission, actor_spell::ChannelSpellStates};
use crate::durability::DurabilityError;
use crate::foundation::ChannelRuntimeV1;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn tick_creature_fields(
        &self,
        map: &mut crate::movement::monster_map::CurrentMonsterMap<'_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut super::attack::ChannelAttackStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
        native_health_names: &super::source_names::NativeHealthNamesData,
    ) -> Result<(), DurabilityError> {
        self.combat()
            .tick_creature_fields(
                map,
                runtime,
                states,
                attack,
                native,
                now,
                native_health_names,
            )
            .await
    }
}

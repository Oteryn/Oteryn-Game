//! Crystal 201189f8, data-global/scripts/quests/demon_helmet/movement-walls.lua.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn update_demon_helmet_walls(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        closing_only: bool,
    ) {
        self.quests()
            .update_demon_helmet_walls(runtime, states, map, closing_only);
    }
}

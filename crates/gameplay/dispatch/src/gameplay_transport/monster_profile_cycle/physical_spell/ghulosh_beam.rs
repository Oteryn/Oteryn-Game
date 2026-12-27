//! Ghulosh reads Map/Item DATA without holding the runtime or spell lane.
use super::*;
use crate::durability::spell_owner_commit::SpellLaneReadFence;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_detached_ghulosh_beam(
        &self,
        lane_fence: &SpellLaneReadFence,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<(), ()> {
        self.monsters()
            .drain_detached_ghulosh_beam(lane_fence, room, native, now)
            .await
    }
}

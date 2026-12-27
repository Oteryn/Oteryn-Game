//! Movement ingress for authored Ground scenes.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport::quest_callbacks) async fn step_ground_scene(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: CommandRef,
        entered: MovementPositionSnapshot,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
    ) -> Option<MovementPositionSnapshot> {
        self.quests()
            .step_ground_scene(permit, actor, command, entered, map, callback, key)
            .await
    }
}

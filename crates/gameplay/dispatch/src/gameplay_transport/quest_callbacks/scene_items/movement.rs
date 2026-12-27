//! Movement ingress for authored Ground scenes.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::movement::GroundSceneArrival;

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

    pub(super) async fn ground_arrival_lost(&self, arrival: GroundSceneArrival) -> bool {
        self.quests().ground_arrival_lost(arrival).await
    }

    pub(super) async fn publish_ground_scene_arrival(
        &self,
        map: &BundleMap,
        permit: &SpellLanePermit,
        arrival: GroundSceneArrival,
    ) -> Option<MovementPositionSnapshot> {
        self.quests()
            .publish_ground_scene_arrival(map, permit, arrival)
            .await
    }
}

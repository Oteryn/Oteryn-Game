//! Core part of `gameplay_transport::reward_bag_use`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_loop_move::LoopGround;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    pub fn blue_present_drop_tile(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<LoopGround> {
        let room = self.rooms().gate_ground_item_action()?;
        let map = self.bundle_map()?;
        let (positioned, current) = runtime
            .positioned_player_for_session(fence.game_session_id)
            .ok()??;
        if actor != positioned
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            return None;
        }
        LoopGround::from_native_owner(
            room,
            runtime,
            current.position(),
            &crate::map::overlay::map_revision(map.overlay.base()),
        )
        .ok()
    }
}

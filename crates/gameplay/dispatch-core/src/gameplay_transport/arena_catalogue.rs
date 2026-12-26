//! Core part of `gameplay_transport::arena_catalogue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::arena as wire;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn arena_catalogue_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return None;
        };
        if id == 0
            || wire::decode_catalogue_request(payload).is_err()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_ARENA_V1)
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return None;
        }
        // The catalogue is constant: the Channel does not wait for its bytes.
        drop(runtime);
        wire::encode_catalogue().ok()
    }
}

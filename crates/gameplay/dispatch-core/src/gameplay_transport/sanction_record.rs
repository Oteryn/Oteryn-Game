//! Core part of `gameplay_transport::sanction_record`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::foundation::CommandId;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::sanction_record as wire;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn sanction_record_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        wire::decode_query(payload)?;
        let fence = admitted.item_fence?;
        CommandId::new(id).ok()?;
        {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_SANCTION_RECORD_V1)
                || fence.game_session_id != admitted.game_session_id
                || fence.connection_generation.get() != admitted.continuity.connection_generation
                || admitted.world_id != binding.world_id()
                || Some(admitted.channel_id) != binding.channel_id()
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
            {
                return None;
            }
        }
        self.root
            .read_own_sanction_record(self.character, self.holder, fence)
            .await
            .ok()
            .flatten()
    }
}

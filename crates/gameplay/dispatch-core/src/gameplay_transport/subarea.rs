//! Core part of `gameplay_transport::subarea`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::cyclopedia as wire;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn current_subarea(
        &self,
        admitted: AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        if kind != wire::COMMAND_TYPE_SUBAREA_QUERY
            || !payload.is_empty()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_SUBAREA_V1)
        {
            return GuildReply::Rejected;
        }
        let Some(actor) = admitted.runtime_actor else {
            return GuildReply::Rejected;
        };
        let mut runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|f| f.control_loss.is_none())
        {
            return GuildReply::Rejected;
        }
        let Some(position) = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            self.movement_cells(),
            actor,
        ) else {
            return GuildReply::Rejected;
        };
        let base = position.map.overlay.base();
        if base.subareas.masks.is_empty() {
            return GuildReply::Rejected;
        }
        let membership = u16::try_from(position.at.x)
            .ok()
            .zip(u16::try_from(position.at.y).ok())
            .zip(i8::try_from(position.at.floor).ok())
            .and_then(|((x, y), floor)| base.subareas.resolve(x, y, floor));
        GuildReply::Payload(wire::encode_current_subarea(membership).to_vec())
    }
}

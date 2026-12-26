//! Core part of `gameplay_transport::death_protection`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;

pub fn query_fence(
    admitted: AdmittedSession,
) -> Option<crate::durability::item_transfer::CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    (fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation)
        .then_some(fence)
}

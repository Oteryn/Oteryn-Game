//! Core part of `gameplay_transport::weapon_proficiency_receipt`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ChannelId;

pub fn house_origin(
    admitted: AdmittedSession,
    fence: &CurrentCharacterItemFence,
) -> Option<ChannelId> {
    // The origin Channel still hosts the actor while the named House owns item custody.
    admitted
        .runtime_actor
        .is_some_and(|actor| actor.runtime_scope() != fence.runtime_scope)
        .then_some(admitted.channel_id)
}

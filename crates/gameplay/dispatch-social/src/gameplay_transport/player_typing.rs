//! S19: ephemeral typing broadcasts under the existing Channel and chat owners.
//!
//! Crystal 201189f8 game.cpp:13074-13084 selects player spectators, including the
//! speaker, with multifloor geometry from map/spectators.cpp:103-116,157-160,180-184.

use oteryn_protocol_oteryn::player_typing::CAPABILITY_PLAYER_TYPING_V1;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::player_typing::TypingUpdate;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::player_typing::TypingRuntime;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::player_typing::observes;

pub async fn execute(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    admitted: AdmittedSession,
    typing: bool,
) -> bool {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_PLAYER_TYPING_V1)
    {
        return false;
    }
    let Some(actor) = admitted.runtime_actor else {
        return false;
    };
    let runtime = owner.runtime.lock().await;
    owner.host.chat().typing.broadcast(
        &runtime,
        actor,
        admitted.game_session_id,
        admitted.continuity.connection_generation,
        typing,
    )
}

#[cfg(test)]
#[path = "player_typing_tests.rs"]
mod tests;

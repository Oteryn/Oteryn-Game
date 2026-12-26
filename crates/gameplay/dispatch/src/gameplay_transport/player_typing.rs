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

use super::chat_intent::host::{AdmittedSession, ComposedFreshAdmission};
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};

macro_rules! authority_methods {
    () => {
        fn player_typing_admit(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn player_typing(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _typing: bool,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }
        fn player_typing_next(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::player_typing::TypingUpdate>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn player_typing_admit(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) {
            let Some(actor) = admitted.runtime_actor else {
                return;
            };
            let runtime = self.runtime.lock().await;
            self.states.chat.typing.admit(
                &runtime,
                actor,
                admitted.game_session_id,
                admitted.continuity.connection_generation,
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(oteryn_protocol_oteryn::player_typing::CAPABILITY_PLAYER_TYPING_V1),
            );
        }
        async fn player_typing(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            typing: bool,
        ) -> bool {
            $crate::gameplay_transport::player_typing::execute(self, admitted, typing).await
        }
        async fn player_typing_next(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<oteryn_protocol_oteryn::player_typing::TypingUpdate> {
            self.states.chat.typing.next(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
            )
        }
    };
}
pub(super) use composed_methods;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::player_typing::TypingRuntime;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::player_typing::observes;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    owner.states.chat.typing.broadcast(
        &runtime,
        actor,
        admitted.game_session_id,
        admitted.continuity.connection_generation,
        typing,
    )
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "player_typing_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "player_typing_wire_tests.rs"]
mod wire_tests;

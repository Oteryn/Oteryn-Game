//! Registers the typing broadcasts of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;

#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_social::gameplay_transport::player_typing;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::player_typing::{CAPABILITY_PLAYER_TYPING_V1, TypingUpdate};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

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

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    typing: bool,
) -> bool {
    player_typing::execute(&owner.social(), admitted, typing).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "player_typing_wire_tests.rs"]
mod wire_tests;

//! Registers the push of `oteryn-gameplay-dispatch-movement`.
use super::ComposedFreshAdmission;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::creature_push::CreaturePushDisposition;
#[cfg(test)]
use oteryn_protocol_oteryn::creature_push::CreaturePushIntent;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::creature_push::PUSH_DELAY;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::creature_push::PUSH_DELAY_STARTED;
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::creature_push::PushTiming;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn push_creature_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: CreaturePushIntent,
    ) -> CreaturePushDisposition {
        self.movement()
            .push_creature_now(actor, session, intent)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn push_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target_ref: EntityRef,
        to_x: i32,
        to_y: i32,
        wire_floor: Option<i16>,
        timing: PushTiming,
    ) -> CreaturePushDisposition {
        self.movement()
            .push_now(actor, session, target_ref, to_x, to_y, wire_floor, timing)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn push_creature(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _session: $crate::foundation::GameSessionId,
            _intent: oteryn_protocol_oteryn::creature_push::CreaturePushIntent,
        ) -> impl std::future::Future<
            Output = oteryn_protocol_oteryn::creature_push::CreaturePushDisposition,
        > {
            async { oteryn_protocol_oteryn::creature_push::CreaturePushDisposition::Rejected }
        }

        fn push_creature_on_target_floor(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _session: $crate::foundation::GameSessionId,
            _intent: oteryn_protocol_oteryn::world_interaction::PushIntent,
        ) -> impl std::future::Future<
            Output = oteryn_protocol_oteryn::creature_push::CreaturePushDisposition,
        > {
            async { oteryn_protocol_oteryn::creature_push::CreaturePushDisposition::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn push_creature(
            &self,
            actor: $crate::foundation::ExactActorRef,
            session: $crate::foundation::GameSessionId,
            intent: oteryn_protocol_oteryn::creature_push::CreaturePushIntent,
        ) -> oteryn_protocol_oteryn::creature_push::CreaturePushDisposition {
            let destination = intent.destination;
            self.push_now(
                actor,
                session,
                intent.target,
                destination.x,
                destination.y,
                Some(destination.floor),
                $crate::gameplay_transport::creature_push::PushTiming::Schedule,
            )
            .await
        }

        async fn push_creature_on_target_floor(
            &self,
            actor: $crate::foundation::ExactActorRef,
            session: $crate::foundation::GameSessionId,
            intent: oteryn_protocol_oteryn::world_interaction::PushIntent,
        ) -> oteryn_protocol_oteryn::creature_push::CreaturePushDisposition {
            self.push_now(
                actor,
                session,
                intent.target,
                intent.to_x,
                intent.to_y,
                None,
                $crate::gameplay_transport::creature_push::PushTiming::Schedule,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

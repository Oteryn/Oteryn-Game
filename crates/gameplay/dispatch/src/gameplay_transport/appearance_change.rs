//! Native appearance commands. Retained intents never rebase at a newer Character root.
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::catalogue;
#[path = "appearance_change/familiar.rs"]
mod familiar;
#[path = "appearance_change/observation.rs"]
pub mod observation;
#[path = "appearance_change/offer.rs"]
pub(super) mod offer;
use super::connection::UseCommand;
use super::*;
use crate::content::native_gameplay::NativeCosmeticsView;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::MOUNT_RUNTIME_TURN;
use oteryn_protocol_oteryn::{appearance as wire, refusal_detail::RefusalDetail};

pub(crate) async fn dispatch_mount<A: super::connection::FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
) -> Result<(), RefusalDetail> {
    let riding = oteryn_protocol_oteryn::actor_motion::decode_mount(payload)
        .map_err(|_| RefusalDetail::InvalidRequest)?;
    authority.mount(actor, command, riding).await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn set_mount(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        riding: bool,
    ) -> Result<(), RefusalDetail> {
        self.items().set_mount(actor, command, riding).await
    }

    #[cfg(test)]
    pub(super) async fn refresh_riding(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<()> {
        self.items().refresh_riding(actor, command).await
    }

    pub(super) fn appearance_context(&self) -> Option<(wire::Context, NativeCosmeticsView)> {
        self.owners.appearance_context()
    }

    pub(super) async fn change_appearance(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        change: wire::Change,
    ) -> Option<wire::ChangeResult> {
        self.items().change_appearance(actor, command, change).await
    }

    pub(super) async fn refresh_recovered_appearance(
        &self,
        admitted: super::connection::AdmittedSession,
        actor: ExactActorRef,
    ) {
        self.items()
            .refresh_recovered_appearance(admitted, actor)
            .await;
    }
}

macro_rules! authority_methods {
    () => {
        fn mount(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _riding: bool) -> impl std::future::Future<Output=Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail>> { async { Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable) } }
        fn appearance_available(&self) -> bool { false }
        fn appearance_observation(&self, _actor: crate::foundation::ExactActorRef, _session: crate::foundation::GameSessionId, _entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { async { None } }
        fn appearance_observation_projected(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, _empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { self.appearance_observation(actor, session, entities) }
        fn appearance_observation_projected_result(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>, _periodic: bool) -> impl std::future::Future<Output=Result<$crate::gameplay_transport::appearance_change::observation::Observation, $crate::gameplay_transport::appearance_change::observation::ObservationError>> { async move { self.appearance_observation_projected(actor, session, empty_outfit, entities).await.ok_or($crate::gameplay_transport::appearance_change::observation::ObservationError::Unavailable) } }
        fn familiar_appearance(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _kind: u32, _payload: &[u8]) -> impl std::future::Future<Output=Option<Vec<u8>>> { async { None } }
        fn appearance_change(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _change: oteryn_protocol_oteryn::appearance::Change) -> impl std::future::Future<Output=Option<oteryn_protocol_oteryn::appearance::ChangeResult>> { async { Some(oteryn_protocol_oteryn::appearance::ChangeResult::Rejected) } }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn mount(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            riding: bool,
        ) -> Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.set_mount(actor, command, riding).await
        }
        fn appearance_available(&self) -> bool {
            self.appearance_context().is_some()
        }
        async fn appearance_observation(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            entities: Vec<EntityRef>,
        ) -> Option<appearance_change::observation::Observation> {
            appearance_change::observation::observe(self, actor, session, false, entities).await
        }
        async fn appearance_observation_projected(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            empty_outfit: bool,
            entities: Vec<EntityRef>,
        ) -> Option<appearance_change::observation::Observation> {
            appearance_change::observation::observe(self, actor, session, empty_outfit, entities)
                .await
        }
        async fn appearance_observation_projected_result(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            empty_outfit: bool,
            entities: Vec<EntityRef>,
            periodic: bool,
        ) -> Result<
            appearance_change::observation::Observation,
            appearance_change::observation::ObservationError,
        > {
            appearance_change::observation::observe_result(
                self,
                actor,
                session,
                empty_outfit,
                entities,
                periodic,
            )
            .await
        }
        async fn familiar_appearance(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.familiar_appearance_command(actor, command, kind, payload)
                .await
        }

        async fn appearance_change(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            change: oteryn_protocol_oteryn::appearance::Change,
        ) -> Option<oteryn_protocol_oteryn::appearance::ChangeResult> {
            Box::pin(self.change_appearance(actor, command, change)).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::AppearanceCommands;

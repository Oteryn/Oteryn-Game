//! Registers the hirelings of `oteryn-gameplay-dispatch-npc`.
use super::AdmissionRetryBudget;
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand};
use crate::durability::house_hireling::HirelingLampInput;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::hireling as wire;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) use oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::*;

macro_rules! authority_methods {
    () => {
        fn hireling_available(&self) -> bool {
            false
        }
        fn hireling(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: u64,
            _: oteryn_protocol_oteryn::hireling::Request,
        ) -> impl std::future::Future<Output = Option<bool>> {
            async { Some(false) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn hireling_available(&self) -> bool {
            self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .is_some()
        }
        async fn hireling(
            &self,
            admitted: connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::hireling::Request,
        ) -> Option<bool> {
            hireling::execute(self, admitted, command, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    request: wire::Request,
) -> Option<bool> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::execute(
        &owner.npc(),
        admitted,
        command,
        request,
    )
    .await
}

pub(super) async fn refresh(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<bool> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::refresh(
        &owner.npc(),
        actor,
        command,
    )
    .await
}

pub(super) async fn use_lamp(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    lamp: [u8; 16],
    input: HirelingLampInput,
) -> Option<UseDisposition> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::use_lamp(
        &owner.npc(),
        actor,
        command,
        lamp,
        input,
    )
    .await
}

pub(super) async fn replay_lamp(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    input: HirelingLampInput,
) -> Result<Option<UseDisposition>, ()> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::replay_lamp(
        &owner.npc(),
        actor,
        command,
        input,
    )
    .await
}

pub(super) async fn recall_lost_houses(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    budget: &AdmissionRetryBudget<'_>,
) -> Option<()> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::recall_lost_houses(
        &owner.npc(),
        budget,
    )
    .await
}

pub(super) async fn resolve_pending_lamp(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::resolve_pending_lamp(
        &owner.npc(),
        actor,
        session,
    )
    .await
}

pub(super) async fn recover_pending_lamp_ingress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> bool {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling::recover_pending_lamp_ingress(
        &owner.npc(),
        admitted,
    )
    .await
}

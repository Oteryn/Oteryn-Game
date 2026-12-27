//! The bed owner of `oteryn-gameplay-dispatch-house`.
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use super::{AdmissionRetryBudget, ComposedFreshAdmission, connection};
use crate::durability::bed_sleep::{BedReservation, BedUseOutcome, BedUsePlacement};
use crate::durability::consume_transform::HouseActionContext;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::bed::BedSleepIntent;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::bed_sleep_production::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn production_bed_sleep(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: BedSleepIntent,
        target: ItemKey,
    ) -> Result<UseOutcome, crate::durability::DurabilityError> {
        self.house()
            .production_bed_sleep(actor, command, intent, target)
            .await
    }

    pub(super) async fn production_bed_skill(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        skill: u8,
        target: ItemKey,
        reservation: Option<BedReservation>,
    ) -> Result<UseOutcome, crate::durability::DurabilityError> {
        self.house()
            .production_bed_skill(actor, command, skill, target, reservation)
            .await
    }

    pub(super) async fn production_bed_use(
        &self,
        admitted: connection::AdmittedSession,
        command_id: u64,
        context: HouseActionContext,
        placement: BedUsePlacement,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<BedUseOutcome, crate::durability::DurabilityError> {
        self.house()
            .production_bed_use(admitted, command_id, context, placement, budget)
            .await
    }

    pub(super) async fn reconcile_bed_use(
        &self,
        lost: &connection::AdmittedSession,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), connection::AdmissionRefusal> {
        self.house().reconcile_bed_use(lost, budget).await
    }

    pub(super) fn bed_use_placement(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        admitted: connection::AdmittedSession,
        target: ItemKey,
        changes: &[super::world_map::HouseBaseMapEntry],
    ) -> Result<Option<BedUsePlacement>, UseDisposition> {
        self.house()
            .bed_use_placement(runtime, admitted, target, changes)
    }
}

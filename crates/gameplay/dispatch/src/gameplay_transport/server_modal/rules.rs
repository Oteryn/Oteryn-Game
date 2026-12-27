//! The bed rules of `oteryn-gameplay-dispatch-house`.
use super::{BedUseError, ComposedFreshAdmission, ServerModalOutcome, owner::Root};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::bed_sleep::{BedAccessEvidence, BedUsePlacement};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1};
use crate::gameplay_transport::{
    connection::{AdmittedSession, UseOutcome},
    item_view::ItemKey,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::rules::{
    BedSelection, Selection, bed_dialog, bed_target_reachable,
};
use oteryn_gameplay_dispatch_house::gameplay_transport::server_modal::rules as package;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::server_modal::{Answer, Dialog};
use oteryn_protocol_oteryn::world_object::UseTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn offer_bed_modal(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        target: UseTarget,
        resolved: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, BedUseError> {
        self.house()
            .offer_bed_modal(admitted, command_id, target, resolved)
            .await
    }
}

pub(super) async fn answer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    root: Root,
    command_id: u64,
    payload: &[u8],
) -> Option<Option<ServerModalOutcome>> {
    package::answer(&owner.house(), admitted, root, command_id, payload).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "rules_tests.rs"]
mod tests;

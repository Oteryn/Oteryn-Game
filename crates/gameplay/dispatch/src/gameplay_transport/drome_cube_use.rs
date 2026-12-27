//! W09: the existing item-use owner handles Cube USE, including retained unknown commits.
//! Historical receipts precede live handles. Every new/retried write re-proves current
//! authority; a saved PREPARE request is data, never a replacement for the current fences.

#[cfg(test)]
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseRequest};
#[cfg(test)]
use crate::durability::item_use::{ItemUseFlaskPlan, ItemUseKind};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::connection::{UseCommand, UseOutcome, reject_unavailable_use};
use crate::gameplay_transport::item_craft::retry_item_use_holder;
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::{AdmissionRetryBudget, ComposedFreshAdmission};
#[cfg(test)]
use oteryn_gameplay_items::drome_cube::DROME_CUBE_KEY;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

#[path = "drome_cube_use/gate.rs"]
mod gate;
#[path = "drome_cube_use/ports.rs"]
mod ports;
pub(in crate::gameplay_transport) use ports::{authority_methods, composed_methods};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::drome_cube::item_use_commit_unknown;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::drome_cube::{outcome};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::drome_cube::test_faults;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_drome_cube_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_drome_cube_impl(actor, command, intent, source)
            .await
    }
}

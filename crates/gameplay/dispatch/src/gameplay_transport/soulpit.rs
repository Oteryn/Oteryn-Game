//! W07 uses the existing Item USE/use-with command and the existing Type2 craft owner.
//! The client selects carried handles; pinned content and durable custody select the outcome.

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

mod cadence;
#[cfg(test)]
mod completion_notice;
mod entry;
mod handoff;
mod handoff_owner;
pub(super) use handoff_owner::NativeSoulpitHandoff as SharedSoulpitOwner;
#[cfg(test)]
mod owner_runtime;
mod passages;
pub mod runtime;
mod scene;
#[cfg(test)]
mod source_owner_compat;
pub use handoff::{
    BossActivityHandoff, BossActivityHandoffSlot, SoulpitCoreSelection, SoulpitEntryIntent,
    SoulpitSelection,
};
use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::outcome;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::{
    SOUL_CORE_CANDIDATE_CHECKOUT, SOULPIT_TEST_HANDOFF_ID,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn dispatch_soulpit_items(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(result) = self
            .use_soulpit_obelisk(actor, command, intent, source, target)
            .await?
        {
            return Ok(Some(result));
        }
        self.use_soul_core(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn use_soul_core(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.activities()
            .use_soul_core(actor, command, intent, source, target)
            .await
    }
}

//! Dispatch owner adapter for Store commands.

use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::item_ref_admission::{NativeInboxItemWeights, NativeItemWeights, pinned_index};
use crate::durability::item_transfer::{CurrentCharacterItemFence, ItemWeightLookup};
use crate::durability::prey::PreyStoreDelivery;
use crate::durability::store::{DeliveryReceipt, StoreClaimSource};
use crate::foundation::{
    AuthenticatedTransportRefV1, CommandRef, ExactActorRef, GameSessionAuthoritySnapshot,
    GameSessionId,
};
use oteryn_gameplay_dispatch_core::rest_seam::{StoreCallbacks, StoreFuture};
use oteryn_gameplay_dispatch_rest::store::StoreContext;
use std::num::NonZeroU32;

pub(super) use oteryn_gameplay_dispatch_rest::store::{
    StorePlatform, uuid_bytes, with_store_offer,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_rest::store::{
    active_catalogue_revision, platform_unit_kind, receipt_outbox,
};

macro_rules! authority_methods {
    () => {
        fn store_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _command_type: u32,
            _payload: Vec<u8>,
        ) -> impl std::future::Future<Output = (oteryn_protocol_oteryn::CommandStatus, Vec<u8>)> {
            async { (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new()) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn store_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            payload: Vec<u8>,
        ) -> (oteryn_protocol_oteryn::CommandStatus, Vec<u8>) {
            store::execute(self, admitted, command_id, command_type, &payload).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> (oteryn_protocol_oteryn::CommandStatus, Vec<u8>) {
    let context = StoreContext {
        root: owner.root,
        character: owner.character,
        holder: owner.holder,
        runtime: &owner.runtime,
        active_generation: owner.active_generation,
        store: owner.store.as_ref(),
        store_purchases: owner.store_purchases,
        callbacks: owner,
    };
    oteryn_gameplay_dispatch_rest::store::execute(
        &context,
        admitted,
        command_id,
        command_type,
        payload,
    )
    .await
}

impl StoreCallbacks for ComposedFreshAdmission<'_, '_, '_> {
    fn item_fence(
        &self,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
    ) -> Option<CurrentCharacterItemFence> {
        super::item_fence_of(current)
    }

    fn deliver_prey_expansion(
        &self,
        admitted: AdmittedSession,
        delivery: PreyStoreDelivery,
    ) -> StoreFuture<'_, DeliveryReceipt> {
        Box::pin(ComposedFreshAdmission::deliver_prey_expansion(
            self, admitted, delivery,
        ))
    }

    fn inbox_weights(&self) -> Option<Box<dyn ItemWeightLookup + '_>> {
        let native = self.active_generation?.native_gameplay()?;
        Some(Box::new(NativeInboxItemWeights::new(native, self)))
    }

    fn claim_inbox_item(
        &self,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        delivery: [u8; 16],
    ) -> StoreFuture<'_, StoreClaimSource> {
        Box::pin(async move {
            let native = self.active_generation?.native_gameplay()?;
            let permit = self.spell_lane_permit().await?;
            self.root
                .commit_store_inbox_retrieval(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    command,
                    &NativeItemWeights(native).for_admission(self),
                    item,
                    delivery,
                )
                .await
                .ok()?
                .ok()?
        })
    }

    fn hireling_lamp_definition(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> StoreFuture<'_, NonZeroU32> {
        Box::pin(async move {
            let runtime = self.runtime.lock().await;
            runtime.house_actor_state(actor, session).ok()?;
            let index = pinned_index(&runtime, self.active_generation)?;
            let key = crate::durability::house_hireling::HIRELING_LAMP_KEY;
            index.definition_ref("Item", key, index.revision(key)?)
        })
    }
}

#[cfg(test)]
#[path = "store_admission_tests.rs"]
mod tests;

//! Callbacks from Store dispatch into the composed gameplay owners.

use crate::connection::AdmittedSession;
use crate::{AuthenticatedTransportRefV1, CurrentCharacterItemFence, ExactActorRef, GameSessionId};
use oteryn_gameplay_durability::durability::{
    item_transfer::ItemWeightLookup,
    prey::PreyStoreDelivery,
    store::{DeliveryReceipt, StoreClaimSource},
};
use oteryn_gameplay_entities::{CommandRef, GameSessionAuthoritySnapshot};
use std::{future::Future, num::NonZeroU32, pin::Pin};

pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Option<T>> + Send + 'a>>;

pub trait StoreCallbacks: Sync {
    fn item_fence(
        &self,
        current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
    ) -> Option<CurrentCharacterItemFence>;

    fn deliver_prey_expansion(
        &self,
        admitted: AdmittedSession,
        delivery: PreyStoreDelivery,
    ) -> StoreFuture<'_, DeliveryReceipt>;

    fn inbox_weights(&self) -> Option<Box<dyn ItemWeightLookup + '_>>;

    fn claim_inbox_item(
        &self,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        delivery: [u8; 16],
    ) -> StoreFuture<'_, StoreClaimSource>;

    fn hireling_lamp_definition(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> StoreFuture<'_, NonZeroU32>;
}

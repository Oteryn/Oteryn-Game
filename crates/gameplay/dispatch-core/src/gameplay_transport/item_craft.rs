//! The fishing try that a craft command retains.
pub mod dispenser;
pub mod enchanting;
pub mod harvest;
pub mod planting;
pub mod rope;
pub mod thornfire;

use super::AdmissionRetryBudget;
use super::connection::{AdmissionRefusal, UseCommand};
use super::item_ref_admission::pinned_index;
use super::item_view::ItemKey;
use crate::durability::DurabilityError;
use crate::durability::item_use::ItemUseError;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::AdmissionOwners;
use crate::map::view;
use crate::map::view::MapEntryKey;
use crate::map::view::MapFacts;
pub use harvest::OwedOpenings;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::MapUseTarget;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::UseIntent;
use sha2::Digest;
use sha2::Sha256;
use std::sync::atomic::AtomicBool;

pub struct FishingTry {
    pub at: u64,
    pub credited: AtomicBool,
}

pub async fn retry_item_use_holder<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<T, ItemUseError>,
) -> Result<T, ItemUseError> {
    retry_busy(retry, async || match step().await {
        Err(ItemUseError::Unavailable(error)) => Err(error),
        result => Ok(result),
    })
    .await
    .unwrap_or_else(|error| Err(ItemUseError::Unavailable(error)))
}

// These calls acquire the holder before issuing the transaction. Only retry an
// unavailable checkout here: a deadline on a live pass may interrupt COMMIT.
pub async fn retry_busy<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut operation: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        let result = operation().await;
        if !result
            .as_ref()
            .is_err_and(|error| super::checkout_outcome(error).is_some())
            || !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
        {
            return result;
        }
    }
}

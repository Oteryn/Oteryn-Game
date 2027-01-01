//! Store purchase retry evidence and Platform-owned delivery receipts.
//!
//! These journals are not a purchase or coin ledger. Platform owns both.
mod blessing_delivery;
mod browse_unlocks;
pub use browse_unlocks::StoreBrowseUnlocks;
mod character_services;
mod charm_expansion;
mod codec;
mod cosmetic_tokens;
mod death_redemption;
mod hireling_capacity;
mod hireling_delivery;
mod hireling_model;
mod hireling_reservation;
mod item_revocation;
pub(in crate::durability) mod main_character;
mod outbox;
pub use outbox::StoreClaimSource;
pub(in crate::durability) use outbox::claim_source_in_transaction;
mod prey_expansion;
mod prey_purchase;
mod purchase;
mod purchase_history;
pub(in crate::durability) mod reward_access;
pub(in crate::durability) mod service_blessings;
mod service_decision;
mod service_recovery;
pub(in crate::durability) mod services;
pub use service_decision::{
    StoreServiceDecision, StoreServiceEffect, StoreServiceOffer, StoreServiceOperation,
    StoreServicePresence, StoreServicePublication, StoreServiceWait,
};
pub use service_recovery::{
    OpenStoreServicePurchase, OpenStoreServiceState, StoreServiceOutcome, StoreServicePurchase,
    UnansweredStoreService,
};
pub use services::{StorePreyPack, StoreService, StoreServiceDelivery};
mod storage;
pub(in crate::durability) mod temple_teleport;
pub use blessing_delivery::{StoreBlessingDelivery, TwistOfFateCheckout};
pub use character_services::{CHARACTER_SEX_CHANGE_OFFER, StoreCharacterService, StoreCharacterServiceDelivery};
pub use codec::{
    DeliveryIdentity, DeliveryPlan, DeliveryReceipt, FURNITURE_KIT, PurchaseRequest,
    StoreValidationError,
};
pub use cosmetic_tokens::{PaidStoreCosmeticIntent, PendingStorePurchase};
pub use death_redemption::{ExperienceRedemption, RedemptionAward};
pub use hireling_model::{
    HirelingServiceDeliveryPlan, HirelingStoreAction, HirelingStorePurchase,
    canonical_hireling_name,
};
pub use hireling_reservation::HirelingStoreTargets;
pub use item_revocation::{StoreItemRevocation, StoreItemRevocationDecision};
pub(crate) use prey_expansion::write_prey_store_receipt;
pub use prey_purchase::PreyStoreProduct;
pub use purchase_history::{StorePurchaseHistoryEntry, StorePurchaseHistoryRow};
pub use storage::{PurchaseRequestState, StoreDurabilityError};
mod popularity;
#[cfg(test)]
mod tests;

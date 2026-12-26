//! The fishing try that a craft command retains.
pub mod enchanting;
pub mod harvest;
pub mod planting;
pub mod rope;

use super::item_ref_admission::pinned_index;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::AdmissionOwners;
pub use harvest::OwedOpenings;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::atomic::AtomicBool;

pub struct FishingTry {
    pub at: u64,
    pub credited: AtomicBool,
}

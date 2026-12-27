//! The fishing try that a craft command retains.
pub mod dispenser;
pub mod enchanting;
pub mod harvest;
pub mod planting;
pub mod rope;
pub mod thornfire;

use super::connection::UseCommand;
use super::item_ref_admission::pinned_index;
use super::item_view::ItemKey;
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

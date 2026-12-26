//! The fishing try that a craft command retains.
pub mod enchanting;
pub mod harvest;
pub mod rope;

use crate::foundation::CommandRef;
pub use harvest::OwedOpenings;
use std::sync::atomic::AtomicBool;

pub struct FishingTry {
    pub at: u64,
    pub credited: AtomicBool,
}

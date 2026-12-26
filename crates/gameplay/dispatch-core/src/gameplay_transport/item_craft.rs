//! The fishing try that a craft command retains.
pub mod enchanting;
pub mod rope;

use std::sync::atomic::AtomicBool;

pub struct FishingTry {
    pub at: u64,
    pub credited: AtomicBool,
}

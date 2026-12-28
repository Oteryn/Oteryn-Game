//! Core part of `gameplay_transport::soulpit::handoff`, moved unchanged from `oteryn-gameplay-dispatch`.

pub use super::handoff_owner::NativeSoulpitHandoff as BossActivityHandoff;
use std::sync::Arc;
use std::sync::OnceLock;

/// The native shared owner is installed lazily for every composed runtime. Its
/// qualified template and independently ready allocation remain the capacity gate.
#[derive(Default)]
pub struct BossActivityHandoffSlot(OnceLock<Arc<BossActivityHandoff>>);

impl Clone for BossActivityHandoffSlot {
    fn clone(&self) -> Self {
        // Activity views retain the exact installed canonical owner Arc.
        Self(OnceLock::from(
            self.0
                .get_or_init(|| Arc::new(super::handoff_owner::NativeSoulpitHandoff))
                .clone(),
        ))
    }
}

impl BossActivityHandoffSlot {
    pub fn install(&self, owner: Arc<BossActivityHandoff>) -> Result<(), Arc<BossActivityHandoff>> {
        self.0.set(owner)
    }

    pub fn get(&self) -> Option<Arc<BossActivityHandoff>> {
        Some(
            self.0
                .get_or_init(|| Arc::new(super::handoff_owner::NativeSoulpitHandoff))
                .clone(),
        )
    }
}

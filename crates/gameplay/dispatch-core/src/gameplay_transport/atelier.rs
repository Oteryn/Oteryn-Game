//! Core part of `gameplay_transport::atelier`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod checkout_probe;
pub mod v2;

use oteryn_gameplay_progression::atelier::{
    AtelierAction, AtelierCommit, AtelierRefusal, AtelierState,
};

/// Pure state-transition boundary; the wire path below adds the admitted Character fence,
/// ordinary item/fee custody and immutable durable receipts.
pub fn dispatch_atelier(
    state: &mut AtelierState,
    expected_revision: u64,
    action: AtelierAction,
) -> Result<AtelierCommit, AtelierRefusal> {
    state.commit(expected_revision, action)
}

//! State that product `cfg(test)` code shares with the PostgreSQL scenarios.
//!
//! The scenarios also build in a package of their own (`oteryn-gameplay-dispatch-scenarios`), which
//! product code cannot call. A hook that product code calls therefore lives here, once.
#![allow(clippy::expect_used)]

use std::cell::Cell;

thread_local! {
    pub(in crate::gameplay_transport) static HOST_NOW: Cell<Option<i64>> = const { Cell::new(None) };
    pub(in crate::gameplay_transport) static SAVES: Cell<usize> = const { Cell::new(0) };
    pub(in crate::gameplay_transport) static NOT_EXPIRED: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::gameplay_transport) fn host_now() -> Option<i64> {
    HOST_NOW.get()
}

pub(in crate::gameplay_transport) fn record_save_attempt() {
    SAVES.set(SAVES.get() + 1);
}

pub(in crate::gameplay_transport) fn record_not_expired() {
    NOT_EXPIRED.set(NOT_EXPIRED.get() + 1);
}

pub(in crate::gameplay_transport) async fn maintain_ready(
    root: &crate::durability::DurabilityRoot,
) -> Result<(), Box<dyn std::error::Error>> {
    // Direct test owners have no node maintenance loop to replace a retired holder.
    if root.has_ready_demand() {
        root.maintain_ready_once()
            .await
            .map_err(|error| format!("{error:?}"))?;
    }
    Ok(())
}

pub(in crate::gameplay_transport) async fn maintain_authority_ready<
    A: crate::gameplay_transport::connection::FreshAdmissionAuthority,
>(
    authority: &A,
) {
    if let Some(root) = authority.test_durability_root() {
        maintain_ready(root).await.expect("direct serve readiness");
    }
}

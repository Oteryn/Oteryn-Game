//! The socket hands unpublished commits to the loss owner before closing.
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::UnpublishedJoin;

pub(in  crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::JOIN_RECOVERY;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::{HouseJoinStage, JoinAction, JoinRecovery, PendingHouseJoin, clear_join, fresh_selection, join_name, require_join_recovery, retain_channel_entry_started, retain_committed_session, retain_entry_refusal, retain_holder_preference, retain_house_join, retain_house_stage, retain_join, retain_join_name, retain_primary_entry_refusal, retain_resume_operation};

pub(super) fn take_entry_refusal() -> Option<(&'static str, String)> {
    JOIN_RECOVERY
        .try_with(|join| std::mem::take(&mut *join.entry_refusal.lock().ok()?).cause)
        .ok()
        .flatten()
}

pub(super) fn retain_fresh_selection(selected: SelectedCapabilities) {
    let _ = JOIN_RECOVERY.try_with(|join| {
        if let Ok(mut selection) = join.fresh_selection.lock() {
            *selection = Some(selected);
        }
    });
}

pub(super) fn committed_join() -> Option<AdmittedSession> {
    JOIN_RECOVERY
        .try_with(|join| {
            let pending = join.pending.lock().ok()?;
            let pending = pending.as_ref()?;
            if let Some(PendingHouseJoin {
                stage: HouseJoinStage::Committed(known),
                ..
            }) = &pending.house
            {
                return Some(**known);
            }
            pending.committed.then_some(pending.source)
        })
        .ok()
        .flatten()
}

pub(super) fn join_published() {
    let _ = JOIN_RECOVERY.try_with(|join| {
        join.published
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut pending) = join.pending.lock() {
            *pending = None;
        }
        if let Ok(mut preference) = join.holder_preference.lock() {
            *preference = None;
        }
    });
}

pub(super) fn join_requires_recovery() -> bool {
    JOIN_RECOVERY
        .try_with(|join| join.failed.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(false)
}

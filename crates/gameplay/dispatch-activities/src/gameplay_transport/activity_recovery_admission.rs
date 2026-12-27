//! Reauthenticate a retained, unused activity successor without recreating its
//! actor or granting ordinary reconnect protection. The durable owner validates
//! S2 evidence; this adapter owns only the existing native state and socket gap.

use crate::durability::activity_handoff::ActivityTransferRecovery;
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_recovery_admission::{
    ABANDONED_ATTEMPT, FINISHED_ATTEMPT, NativeActivityRecovery, SERVING_ATTEMPT,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct RecoveryCommittedTestBarrier {
    pub entered: tokio::sync::Notify,
    pub proceed: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RECOVERY_COMMITTED_TEST_BARRIER: Arc<RecoveryCommittedTestBarrier>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RECOVERY_LOCK_TEST_BARRIER: Arc<RecoveryCommittedTestBarrier>;
}

pub struct RecoverySocketGuard(pub Arc<NativeActivityRecovery>);

impl Drop for RecoverySocketGuard {
    fn drop(&mut self) {
        let _ = self.0.phase.compare_exchange(
            SERVING_ATTEMPT,
            ABANDONED_ATTEMPT,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

impl<'a, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, '_, '_, H> {
    pub fn pending_activity_recovery(&self, session: crate::foundation::GameSessionId) -> bool {
        self.activity_runtimes
            .recoveries
            .lock()
            .map_or(true, |pending| {
                pending.values().any(|entry| entry.blocks_transfer(session))
            })
    }

    pub fn abandoned_activity_recoveries(&self) -> Vec<(Vec<u8>, Arc<NativeActivityRecovery>)> {
        self.activity_runtimes.recoveries.lock().map_or_else(
            |_| Vec::new(),
            |entries| {
                entries
                    .iter()
                    .filter(|(_, entry)| entry.abandoned())
                    .map(|(key, entry)| (key.clone(), Arc::clone(entry)))
                    .collect()
            },
        )
    }

    #[allow(clippy::result_unit_err)]
    pub fn finish_activity_recovery_record(
        &self,
        pending: &Arc<NativeActivityRecovery>,
    ) -> Result<(), ()> {
        pending.release_stream()?;
        let mut entries = self.activity_runtimes.recoveries.lock().map_err(|_| ())?;
        let key = pending.key();
        if entries
            .get(&key)
            .is_some_and(|entry| !Arc::ptr_eq(entry, pending))
        {
            return Err(());
        }
        pending.phase.store(FINISHED_ATTEMPT, Ordering::Release);
        entries.remove(&key);
        Ok(())
    }
}

pub fn matches_candidate(admitted: AdmittedSession, candidate: &ActivityTransferRecovery) -> bool {
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        return false;
    };
    admitted.game_session_id == candidate.current_session
        && fence.game_session_id == candidate.current_session
        && fence.character_id.as_bytes() == candidate.current.character_id.as_bytes()
        && fence.runtime_scope == candidate.runtime_scope
        && actor.runtime_scope() == candidate.runtime_scope
        && fence.scope_ownership_generation == candidate.scope_generation
        && actor.scope_generation() == candidate.scope_generation
        && fence.connection_generation.get() == candidate.connection_generation
        && admitted.continuity.connection_generation == candidate.connection_generation
        && fence.character_lease_generation == candidate.lease_generation
        && admitted
            .continuity
            .selected_capabilities
            .is_exactly(&candidate.selected_capabilities)
}

//! Live return half of ActivityHandoffOwner: reserve, retain, commit and rebind.
//! The retained source room supplies its exit; no client chooses a Channel/cell.
use super::activity_runtime::ScopeKey;
use super::connection::{
    AdmittedSession, ConnectionIdentifiers, ControllerBinding, FirstEntryOutcome,
};
use super::kill_reward::{DrainOutcome, ReleaseEnd};
use super::native_activity::{
    NativeActivityCommit, NativeActivityOutcome, activity_continuity, finish_activity_kills,
    seal_activity_kills,
};
use super::{AdmissionRetryBudget, ComposedFreshAdmission, SecureIdentifiers};
use crate::durability::activity_handoff::{
    ActivityHandoffOwner, ActivityRefusal, ActivityReturnOutcome, ActivityReturnReason,
    ActivityReturnRequest,
};
use crate::durability::character_last_position::LastVitals;
use crate::durability::fresh_admission::FreshAdmissionStore;
#[cfg(test)]
use crate::foundation::GameSessionId;
use crate::foundation::{
    ActivityTransferMember, CharacterLease, ControlLossMark, GameSessionState,
    MovementLocalPosition, RuntimeScopeRefV1,
};
use std::sync::Arc;

use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity_return::return_receipt_matches;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity_return::{
    ActivityReturnAttemptKey, NativeActivityReturnAttempt,
};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn prune_completed_activity_returns(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        self.activities()
            .prune_completed_activity_returns(scope, generation)
            .await
    }

    pub(super) async fn return_native_activity(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        reason: ActivityReturnReason,
    ) -> Result<NativeActivityOutcome, ()> {
        self.activities()
            .return_native_activity(admitted, command_id, reason)
            .await
    }

    pub(super) async fn return_due_activity(
        &self,
        admitted: AdmittedSession,
        reason: ActivityReturnReason,
    ) -> Result<NativeActivityOutcome, ()> {
        self.activities()
            .return_due_activity(admitted, reason)
            .await
    }

    #[cfg(test)]
    pub(super) async fn source_exit_movement_for_test(
        &self,
        session: GameSessionId,
    ) -> Option<
        oteryn_gameplay_entities::carrier::native_translation_events::CommittedMovementOccurrence,
    > {
        self.activities()
            .source_exit_movement_for_test(session)
            .await
    }

    pub(super) async fn return_source_boss_exit(
        &self,
        admitted: AdmittedSession,
        proof: super::source_boss_exit::SourceBossExitProof,
    ) -> Result<NativeActivityOutcome, ()> {
        self.activities()
            .return_source_boss_exit(admitted, proof)
            .await
    }

    pub(super) async fn settle_native_return_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        self.activities()
            .settle_native_return_connection(admitted)
            .await
    }

    pub(super) async fn drain_native_return_attempts(&self) -> Result<(), ()> {
        self.activities().drain_native_return_attempts().await
    }
}

include!("native_activity_return/prepare.rs");

include!("native_activity_return/finish.rs");

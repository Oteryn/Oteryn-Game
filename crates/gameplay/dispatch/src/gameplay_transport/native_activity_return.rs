//! Live return half of ActivityHandoffOwner: reserve, retain, commit and rebind.
//! The retained source room supplies its exit; no client chooses a Channel/cell.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::native_activity::NativeActivityOutcome;
use crate::durability::activity_handoff::ActivityReturnReason;
#[cfg(test)]
use crate::foundation::GameSessionId;

impl ComposedFreshAdmission<'_, '_, '_> {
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
}

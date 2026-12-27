//! Gives `oteryn-gameplay-dispatch-activities` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::durability::activity_handoff::ActivityReturnReason;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_activities::gameplay_transport::host::{
    ActivitiesHost, ActivitiesOwner,
};
use oteryn_gameplay_dispatch_activities::gameplay_transport::native_activity::NativeActivityError;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::RegisteredRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    NativeActivityAttempt, NativeActivityOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity_return::NativeActivityReturnAttempt;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;
use std::sync::Arc;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn activities(&self) -> ActivitiesOwner<'_, 'a, 'f, 's, Self> {
        ActivitiesOwner {
            hosted: Hosted {
                owners: self,
                host: self,
            },
            activity_runtimes: &self.activity_runtimes,
            evidence: self.evidence,
        }
    }
}

// A method that calls one of the same name calls the inherent one.
impl<'a> ActivitiesHost<'a> for ComposedFreshAdmission<'a, '_, '_> {
    fn runtime_view(&self, owner: &RegisteredRuntime<'a>) -> Self {
        ComposedFreshAdmission::runtime_view(self, owner)
    }

    async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        ComposedFreshAdmission::drain_kill_rewards(self, session).await
    }

    async fn finish_activity_daily_kills(&self) -> bool {
        ComposedFreshAdmission::finish_activity_daily_kills(self).await
    }

    async fn finish_native_activity(
        &self,
        pending: Arc<tokio::sync::Mutex<NativeActivityAttempt<'a>>>,
    ) -> Result<NativeActivityOutcome, NativeActivityError> {
        ComposedFreshAdmission::finish_native_activity(self, pending).await
    }

    async fn finish_native_activity_return(
        &self,
        pending: Arc<tokio::sync::Mutex<NativeActivityReturnAttempt<'a>>>,
    ) -> Result<NativeActivityOutcome, ()> {
        ComposedFreshAdmission::finish_native_activity_return(self, pending).await
    }

    async fn prepare_native_activity_return(
        &self,
        admitted: AdmittedSession,
        command: Option<u64>,
        reason: ActivityReturnReason,
        source_exit: Option<SourceBossExitProof>,
    ) -> Result<NativeActivityOutcome, ()> {
        ComposedFreshAdmission::prepare_native_activity_return(
            self,
            admitted,
            command,
            reason,
            source_exit,
        )
        .await
    }

    async fn settle_debts(&self) -> usize {
        ComposedFreshAdmission::settle_debts(self).await
    }

    async fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        ComposedFreshAdmission::special_movement_policy(self, permit, actor, session).await
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }
}

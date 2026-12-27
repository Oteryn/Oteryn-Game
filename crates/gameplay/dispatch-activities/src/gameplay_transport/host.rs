//! What the activity features use from the rest of the transport.

use crate::durability::activity_handoff::ActivityReturnReason;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::native_activity::NativeActivityError;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ActivityRuntimeRegistry;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::FreshEvidenceSource;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    NativeActivityAttempt, NativeActivityOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity_return::NativeActivityReturnAttempt;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;
use std::future::Future;
use std::sync::Arc;

/// The owners of one admission as the activity features use them.
pub struct ActivitiesOwner<'o, 'a, 'f, 's, H> {
    pub hosted: Hosted<'o, 'a, 'f, 's, H>,
    pub activity_runtimes: &'o Arc<ActivityRuntimeRegistry<'a>>,
    pub evidence: &'a FreshEvidenceSource,
}

impl<'o, 'a, 'f, 's, H> std::ops::Deref for ActivitiesOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.hosted
    }
}

/// What the activity features need from the composed admission. The dispatch implements it.
pub trait ActivitiesHost<'a>: ImbuementHost + Sync {
    fn finish_native_activity(
        &self,
        pending: Arc<tokio::sync::Mutex<NativeActivityAttempt<'a>>>,
    ) -> impl Future<Output = Result<NativeActivityOutcome, NativeActivityError>>;

    fn finish_native_activity_return(
        &self,
        pending: Arc<tokio::sync::Mutex<NativeActivityReturnAttempt<'a>>>,
    ) -> impl Future<Output = Result<NativeActivityOutcome, ()>>;

    fn prepare_native_activity_return(
        &self,
        admitted: AdmittedSession,
        command: Option<u64>,
        reason: ActivityReturnReason,
        source_exit: Option<SourceBossExitProof>,
    ) -> impl Future<Output = Result<NativeActivityOutcome, ()>>;

    fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<bool>, HolderBusy>>;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;
}

use oteryn_gameplay_dispatch_core::{
    ExactActorRef, GameSessionId, composedadm_seam::FirstEntryRetryBudget,
    connection::AdmissionRefusal,
};
use oteryn_gameplay_durability::durability::{
    DurabilityError, DurabilityRoot,
    fresh_admission::{FreshAdmissionStore, FreshReconciliation},
    runtime_scope_assignment::{AssignmentState, NodeIncarnationProof},
};
use oteryn_gameplay_entities::{
    AuthenticatedTransportRefV1, ChannelId, ChannelRuntimeV1, GameSessionAuthoritySnapshot,
    GameSessionState, PlayerActorReservation, RuntimeScopeRefV1, WorldId,
    fresh_admission_durability::FreshAdmissionCommitRequestV1,
};
use std::time::Duration;
use tokio::sync::Mutex;

/// The current assignment still names this node incarnation and matches
/// the exact committed assignment this runtime was composed from.
pub async fn reserve_precondition(
    root: &DurabilityRoot,
    holder: &NodeIncarnationProof,
    runtime: &Mutex<ChannelRuntimeV1>,
    world_id: WorldId,
    channel_id: ChannelId,
) -> Result<(), AdmissionRefusal> {
    use AdmissionRefusal::{Rejected, Unavailable};
    let scope = RuntimeScopeRefV1::channel(world_id, channel_id);
    let assignment = root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(|_| Unavailable)?
        .ok_or(Rejected)?;
    let fact = holder.fact();
    let binding = runtime.lock().await.binding();
    if assignment.state != AssignmentState::Assigned
        || assignment.holder != Some(fact)
        || !binding.matches_committed_assignment(
            world_id,
            channel_id,
            fact.node_id(),
            fact.registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
        )
    {
        return Err(Rejected);
    }
    Ok(())
}

/// Commit the reserved actor of a fresh admission. S15a: the commit starts Crystal's login
/// protection on the owner clock (`protocolgame.cpp:834` sets `lastLoad` on login), so
/// monsters skip the new player for `loginProtectionPeriod` (10 s, `config.lua.dist:61`).
pub async fn commit_runtime_player(
    runtime: &Mutex<ChannelRuntimeV1>,
    now: u64,
    reservation: PlayerActorReservation,
) -> Result<ExactActorRef, AdmissionRefusal> {
    runtime
        .lock()
        .await
        .commit_fresh_session_at(reservation, now)
        .map_err(|_| AdmissionRefusal::Unavailable)
}

pub async fn rollback_runtime_player(
    runtime: &Mutex<ChannelRuntimeV1>,
    reservation: PlayerActorReservation,
) -> Result<(), AdmissionRefusal> {
    runtime
        .lock()
        .await
        .rollback_definitely_uncommitted(reservation)
        .map_err(|_| AdmissionRefusal::Unavailable)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconciliationDisposition {
    Committed,
    /// Proven noncommit: the reservation may be rolled back.
    DefinitelyNotCurrent(AdmissionRefusal),
    /// Committed, but this socket no longer owns the session.
    DurableNotOwned,
    Unknown,
}

/// Committed proves the exact current session belongs to this socket.
/// Only absent/conflict prove noncommit and allow reservation rollback. A
/// committed receipt whose session this socket no longer owns is durable,
/// so its reservation is kept. Repeated read failures remain unknown.
pub async fn reconcile(
    store: &FreshAdmissionStore,
    budget: &impl FirstEntryRetryBudget,
    request: &FreshAdmissionCommitRequestV1,
    game_session_id: GameSessionId,
    transport: AuthenticatedTransportRefV1,
    attempts: u32,
    backoff: Duration,
) -> ReconciliationDisposition {
    let mut storage_failures = 0;
    loop {
        match store.reconcile(request.operation()).await {
            Ok(FreshReconciliation::Committed(snapshot)) => {
                return if owns_fresh_session(snapshot.current_session, game_session_id, transport) {
                    ReconciliationDisposition::Committed
                } else {
                    ReconciliationDisposition::DurableNotOwned
                };
            }
            Ok(FreshReconciliation::Absent) => {
                return ReconciliationDisposition::DefinitelyNotCurrent(
                    AdmissionRefusal::Unavailable,
                );
            }
            Ok(FreshReconciliation::Conflict) => {
                return ReconciliationDisposition::DefinitelyNotCurrent(AdmissionRefusal::Rejected);
            }
            // A busy holder has not read the receipt. In particular, a pass that
            // outlasts the old five-read/800 ms window cannot turn a committed
            // winner into Unknown (and a silent admission refusal). Wait for the
            // holder within the same bounded recovery window as fresh entry.
            Err(DurabilityError::RootUnavailable) => {
                if !budget.retry_unavailable().await {
                    return ReconciliationDisposition::Unknown;
                }
            }
            Err(_) => {
                storage_failures += 1;
                if storage_failures >= attempts {
                    return ReconciliationDisposition::Unknown;
                }
                tokio::time::sleep(backoff).await;
            }
        }
    }
}

pub fn owns_fresh_session<T: Copy + Eq>(
    current: GameSessionAuthoritySnapshot<T>,
    game_session_id: GameSessionId,
    transport: T,
) -> bool {
    let commit = current.commit();
    commit.game_session_id() == game_session_id
        && commit.initial_transport() == transport
        && current.current_game_session_id() == game_session_id
        && current.session_state() == GameSessionState::Active
        && current.current_connection_generation() == commit.connection_generation()
        && current.current_transport() == Some(transport)
        && current.current_control_loss_epoch().is_none()
}

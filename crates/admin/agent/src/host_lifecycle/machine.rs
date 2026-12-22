use super::{
    READ_BUDGET,
    delegation::{self, Authorization},
    process_effect::{StopOutcome, StopRefusal, stop_saved_invocation},
    readiness::{self, Launch, ReservationError, RuntimeTarget},
    store::NodeStore,
    systemd::{self, UnitCall, UnitState},
    transition::{self, AdvanceError, DrainEvidence},
};
use oteryn_admin_contracts::{HostError, HostHash, HostId};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

pub(super) trait Machine {
    async fn unit(&self, deadline: Instant) -> Result<UnitState, ()>;
    async fn launch(&self, deadline: Instant) -> Result<Launch, ()>;
    async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()>;
    async fn start(&self, attempt: Uuid, deadline: Instant) -> Result<UnitCall, ReservationError>;

    /// The binding `launch` and `start` currently address.
    fn binding(&self) -> String {
        String::new()
    }

    // A machine without the installed route for a transition refuses it.
    fn store(&self) -> Option<&NodeStore> {
        None
    }

    async fn successor(&self, _deadline: Instant) -> Result<Option<String>, ()> {
        Ok(None)
    }

    /// Whether registration of `next` accepts the staged authorization digest.
    async fn accepts(
        &self,
        _next: &str,
        _digest: &[u8; 32],
        _deadline: Instant,
    ) -> Result<bool, ()> {
        Ok(false)
    }

    /// The live ADM-01 authorization for the current assignment.
    async fn delegation(
        &self,
        _id: &HostId,
        _deadline: Instant,
    ) -> Result<Option<Authorization>, ()> {
        Ok(None)
    }

    async fn drain(
        &self,
        _digest: &HostHash,
        _deadline: Instant,
    ) -> Result<Option<DrainEvidence>, ()> {
        Ok(None)
    }

    /// Stop exactly `invocation` while `evidence` is fenced as current.
    async fn stop(
        &self,
        _invocation: &str,
        _evidence: &DrainEvidence,
        _deadline: Instant,
    ) -> StopOutcome {
        StopOutcome::NotIssued(StopRefusal::EvidenceChanged)
    }

    async fn advance(&self, _next: &str, _deadline: Instant) -> Result<(), AdvanceError> {
        Err(AdvanceError::NotIssued(HostError::PreconditionFailed))
    }
}

pub(super) struct LocalMachine {
    pub target: RuntimeTarget,
    pub read_pool: PgPool,
    pub use_sudo: bool,
    pub store: Option<NodeStore>,
}

impl LocalMachine {
    /// A transition moves the assignment. The database holds the current one.
    async fn refresh(&self, deadline: Instant) -> Result<(), ()> {
        if self.store.is_some() {
            let assigned = transition::assigned(&self.target, &self.read_pool, deadline)
                .await?
                .ok_or(())?;
            self.target.set_binding(assigned);
        }
        Ok(())
    }

    pub(super) async fn start_with(
        &self,
        attempt: Uuid,
        deadline: Instant,
        commit: impl AsyncFnOnce(Transaction<'static, Postgres>) -> Result<(), sqlx::Error>,
        enqueue: impl AsyncFnOnce(Instant) -> UnitCall,
    ) -> Result<UnitCall, ReservationError> {
        let reserve_deadline = deadline.min(Instant::now() + READ_BUDGET);
        readiness::reserve_launch(
            &self.target,
            &self.read_pool,
            attempt,
            reserve_deadline,
            commit,
        )
        .await?;
        let call = enqueue(deadline).await;
        // An unacknowledged StartUnit can still enqueue after systemctl exits.
        if matches!(call, UnitCall::IssuedUnknown)
            || !readiness::release_launch(
                &self.target,
                &self.read_pool,
                attempt,
                Instant::now() + READ_BUDGET,
            )
            .await
        {
            return Ok(UnitCall::IssuedUnknown);
        }
        Ok(call)
    }
}

impl Machine for LocalMachine {
    async fn unit(&self, deadline: Instant) -> Result<UnitState, ()> {
        systemd::observe(deadline).await
    }

    async fn launch(&self, deadline: Instant) -> Result<Launch, ()> {
        self.refresh(deadline).await?;
        readiness::observe(&self.target, &self.read_pool, deadline).await
    }

    async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()> {
        readiness::active_sessions(&self.target, &self.read_pool, deadline).await
    }

    async fn start(&self, attempt: Uuid, deadline: Instant) -> Result<UnitCall, ReservationError> {
        self.start_with(attempt, deadline, Transaction::commit, |deadline| {
            systemd::start(deadline, self.use_sudo)
        })
        .await
    }

    fn binding(&self) -> String {
        self.target.binding()
    }

    fn store(&self) -> Option<&NodeStore> {
        self.store.as_ref()
    }

    async fn successor(&self, deadline: Instant) -> Result<Option<String>, ()> {
        transition::successor(&self.target, &self.read_pool, deadline).await
    }

    async fn accepts(&self, next: &str, digest: &[u8; 32], deadline: Instant) -> Result<bool, ()> {
        transition::accepts(&self.target, &self.read_pool, next, digest, deadline).await
    }

    async fn delegation(
        &self,
        id: &HostId,
        deadline: Instant,
    ) -> Result<Option<Authorization>, ()> {
        self.refresh(deadline).await?;
        delegation::resolve(&self.target, &self.read_pool, id, deadline).await
    }

    async fn drain(
        &self,
        digest: &HostHash,
        deadline: Instant,
    ) -> Result<Option<DrainEvidence>, ()> {
        transition::drain(&self.target, &self.read_pool, digest, deadline).await
    }

    async fn stop(
        &self,
        invocation: &str,
        evidence: &DrainEvidence,
        deadline: Instant,
    ) -> StopOutcome {
        let fence_deadline = deadline.min(Instant::now() + READ_BUDGET);
        let fence =
            transition::fence(&self.target, &self.read_pool, evidence, fence_deadline).await;
        let tx = match fence {
            Ok(Some(tx)) => tx,
            Ok(None) => return StopOutcome::NotIssued(StopRefusal::EvidenceChanged),
            Err(()) => return StopOutcome::ReadFailed,
        };
        let outcome = stop_saved_invocation(invocation, deadline, self.use_sudo).await;
        // Release the only pool connection before a restart reserves its launch.
        let _ = timeout_at(Instant::now() + READ_BUDGET, tx.rollback()).await;
        outcome
    }

    async fn advance(&self, next: &str, deadline: Instant) -> Result<(), AdvanceError> {
        transition::advance(&self.target, &self.read_pool, next, deadline).await
    }
}

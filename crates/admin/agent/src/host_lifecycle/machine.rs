use super::{
    READ_BUDGET,
    readiness::{self, Launch, ReservationError, RuntimeTarget},
    systemd::{self, UnitCall, UnitState},
};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::time::Instant;
use uuid::Uuid;

pub(super) trait Machine {
    async fn unit(&self, deadline: Instant) -> Result<UnitState, ()>;
    async fn launch(&self, deadline: Instant) -> Result<Launch, ()>;
    async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()>;
    async fn start(&self, attempt: Uuid, deadline: Instant) -> Result<UnitCall, ReservationError>;
}

pub(super) struct LocalMachine {
    pub target: RuntimeTarget,
    pub read_pool: PgPool,
    pub use_sudo: bool,
}

impl LocalMachine {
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
}

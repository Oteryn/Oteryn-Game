use super::{
    READ_BUDGET,
    readiness::{self, Launch, RuntimeTarget},
    systemd::{self, UnitCall, UnitState},
};
use oteryn_admin_contracts::HostError;
use sqlx::PgPool;
use tokio::time::Instant;

pub(super) trait Machine {
    async fn unit(&self, deadline: Instant) -> Result<UnitState, ()>;
    async fn launch(&self, deadline: Instant) -> Result<Launch, ()>;
    async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()>;
    async fn start(&self, deadline: Instant) -> Result<UnitCall, HostError>;
}

pub(super) struct LocalMachine {
    pub target: RuntimeTarget,
    pub read_pool: PgPool,
    pub use_sudo: bool,
}

impl LocalMachine {
    pub(super) async fn start_with(
        &self,
        deadline: Instant,
        enqueue: impl AsyncFnOnce(Instant) -> UnitCall,
    ) -> Result<UnitCall, HostError> {
        let reserve_deadline = deadline.min(Instant::now() + READ_BUDGET);
        let attempt =
            readiness::reserve_launch(&self.target, &self.read_pool, reserve_deadline).await?;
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

    async fn start(&self, deadline: Instant) -> Result<UnitCall, HostError> {
        self.start_with(deadline, |deadline| systemd::start(deadline, self.use_sudo))
            .await
    }
}

use super::{
    readiness::{self, Launch, RuntimeTarget},
    systemd::{self, UnitCall, UnitState},
};
use sqlx::PgPool;
use tokio::time::Instant;

pub(super) trait Machine {
    async fn unit(&self, deadline: Instant) -> Result<UnitState, ()>;
    async fn launch(&self, deadline: Instant) -> Result<Launch, ()>;
    async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()>;
    async fn start(&self, deadline: Instant) -> UnitCall;
}

pub(super) struct LocalMachine {
    pub target: RuntimeTarget,
    pub read_pool: PgPool,
    pub use_sudo: bool,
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

    async fn start(&self, deadline: Instant) -> UnitCall {
        systemd::start(deadline, self.use_sudo).await
    }
}

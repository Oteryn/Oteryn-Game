use oteryn_admin_agent::{
    channel::{Agent, HttpsTransport, SystemClock},
    startup,
    store::PostgresStore,
};
use oteryn_admin_contracts::{ErrorCode, WireError};
use oteryn_error_codes::{FieldValue, Level, Line, emit};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::process::ExitCode;

const REFUSAL_STATUS: u8 = 3;

enum AgentFailure {
    Startup(WireError),
    DatabaseUnavailable,
    Channel(ErrorCode),
}

impl AgentFailure {
    fn startup(error: impl Into<WireError>) -> Self {
        Self::Startup(error.into())
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    exit_status(run().await)
}

fn exit_status(outcome: Result<(), AgentFailure>) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(AgentFailure::Startup(error)) => {
            emit(
                env!("CARGO_PKG_NAME"),
                &Line::new(Level::Error, "admin_agent", "startup_refused")
                    .detail(&format!("{error:?}")),
            );
            ExitCode::from(REFUSAL_STATUS)
        }
        Err(AgentFailure::DatabaseUnavailable) => {
            emit(
                env!("CARGO_PKG_NAME"),
                &Line::new(Level::Error, "admin_agent", "database_unavailable"),
            );
            ExitCode::FAILURE
        }
        Err(AgentFailure::Channel(code)) => {
            emit(
                env!("CARGO_PKG_NAME"),
                &Line::new(Level::Error, "admin_agent", "channel_stopped")
                    .field("adm_code", FieldValue::Owned(format!("{code:?}"))),
            );
            if code == ErrorCode::AdmAgentSuperseded {
                ExitCode::from(REFUSAL_STATUS)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

async fn run() -> Result<(), AgentFailure> {
    let (config, policy, signing_key) = startup::load_from_args().map_err(AgentFailure::startup)?;
    let transport = HttpsTransport::new(&config).map_err(AgentFailure::startup)?;
    let url = std::env::var(&config.db_url_env_name)
        .map_err(|_| AgentFailure::startup("configured DB URL environment variable missing"))?;
    let options = url
        .parse::<PgConnectOptions>()
        .map_err(|_| AgentFailure::startup("invalid DB connection configuration"))?;
    let read_pool = config
        .read_db_url_env_name
        .as_ref()
        .map(|name| {
            let url = std::env::var(name)
                .map_err(|_| "configured read DB URL environment variable missing")?;
            PgPoolOptions::new()
                .max_connections(2)
                .acquire_timeout(std::time::Duration::from_secs(5))
                .connect_lazy(&url)
                .map_err(|_| "invalid read DB connection configuration")
        })
        .transpose()
        .map_err(AgentFailure::startup)?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .map_err(|_| AgentFailure::DatabaseUnavailable)?;
    let mut agent = Agent {
        config,
        policy,
        transport,
        read_pool,
        store: PostgresStore { pool },
        clock: SystemClock,
        signing_key,
    };
    agent.run().await.map_err(AgentFailure::Channel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_exit_status_distinguishes_refusals_from_failures() {
        assert_eq!(exit_status(Ok(())), ExitCode::SUCCESS);
        assert_eq!(
            exit_status(Err(AgentFailure::startup("startup refused"))),
            ExitCode::from(3)
        );
        assert_eq!(
            exit_status(Err(AgentFailure::Channel(ErrorCode::AdmAgentSuperseded))),
            ExitCode::from(3)
        );
        assert_eq!(
            exit_status(Err(AgentFailure::DatabaseUnavailable)),
            ExitCode::FAILURE
        );
        assert_eq!(
            exit_status(Err(AgentFailure::Channel(ErrorCode::AdmTargetUnavailable))),
            ExitCode::FAILURE
        );
    }
}

use oteryn_admin_agent::{
    channel::{Agent, HttpsTransport, SystemClock},
    startup,
    store::PostgresStore,
};
use oteryn_admin_contracts::{ErrorCode, WireError};
use oteryn_error_codes::{FieldValue, Level, Line, emit};
use sqlx::postgres::PgPoolOptions;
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
    let mut args = std::env::args_os().skip(1);
    let path = args.next();
    let mode = args.next();
    let offline = if mode
        .as_deref()
        .is_some_and(|mode| mode == "register-offline")
    {
        match (args.next(), args.next(), args.next()) {
            (Some(request), Some(delivery), None) => Some((request, delivery)),
            _ => {
                return Err(AgentFailure::startup(
                    "usage: oteryn-admin-agent CONFIG.toml register-offline REQUEST.json DELIVERY.json",
                ));
            }
        }
    } else {
        None
    };
    let (config, policy, signing_key) = if offline.is_some() {
        let path = path
            .as_deref()
            .ok_or_else(|| AgentFailure::startup("missing agent configuration"))?;
        startup::load(std::path::Path::new(path), None)
    } else {
        startup::load_from_args()
    }
    .map_err(AgentFailure::startup)?;
    let transport = HttpsTransport::new(&config).map_err(AgentFailure::startup)?;
    let url = std::env::var(&config.db_url_env_name)
        .map_err(|_| AgentFailure::startup("configured DB URL environment variable missing"))?;
    let options = config
        .database_options(&url)
        .map_err(AgentFailure::startup)?;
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
    let mut agent = Agent::new(
        config,
        policy,
        transport,
        read_pool,
        PostgresStore { pool },
        SystemClock,
        signing_key,
    );
    if let Some((path, delivery)) = offline {
        return register_offline(&mut agent, path, delivery)
            .await
            .map_err(AgentFailure::startup);
    }
    agent.run().await.map_err(AgentFailure::Channel)
}

async fn register_offline(
    agent: &mut Agent<HttpsTransport, PostgresStore, SystemClock>,
    path: std::ffi::OsString,
    delivery: std::ffi::OsString,
) -> Result<(), WireError> {
    use oteryn_gameplay_node_files::secure_file::{
        create_exclusive, effective_uid, open_state_directory,
    };
    use std::{io::Read, path::Path};
    let output = Path::new(&delivery);
    let parent = output.parent().ok_or("missing delivery directory")?;
    let name = output
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid delivery filename")?;
    let directory = open_state_directory(parent, effective_uid())
        .map_err(|error| format!("delivery directory: {error:?}"))?;
    let mut input = Vec::new();
    std::fs::File::open(path)?
        .take(oteryn_admin_contracts::NODE_ADMIN_MAX_FRAME as u64 + 1)
        .read_to_end(&mut input)?;
    if input.len() > oteryn_admin_contracts::NODE_ADMIN_MAX_FRAME {
        return Err("offline delivery exceeds maximum frame".into());
    }
    let request = serde_json::from_value(oteryn_admin_contracts::parse_json(&input)?)?;
    let envelope = agent
        .register_offline_character(request)
        .await
        .map_err(|code| format!("offline delivery refused: {code:?}"))?;
    create_exclusive(&directory, name, None, &serde_json::to_vec(&envelope)?)
        .map_err(|error| format!("delivery file: {error:?}"))?;
    Ok(())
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

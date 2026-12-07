use oteryn_admin_agent::{
    channel::{Agent, HttpsTransport, SystemClock},
    startup,
    store::PostgresStore,
};
use oteryn_admin_contracts::WireError;
#[tokio::main]
async fn main() -> Result<(), WireError> {
    let (config, policy, signing_key) = startup::load_from_args()?;
    let transport = HttpsTransport::new(&config)?;
    let url = std::env::var(&config.db_url_env_name)
        .map_err(|_| "configured DB URL environment variable missing")?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .map_err(|_| "admin DB connection failed")?;
    let read_pool = config
        .read_db_url_env_name
        .as_ref()
        .map(|name| {
            let url = std::env::var(name)
                .map_err(|_| "configured read DB URL environment variable missing")?;
            sqlx::postgres::PgPoolOptions::new()
                .max_connections(2)
                .acquire_timeout(std::time::Duration::from_secs(5))
                .connect_lazy(&url)
                .map_err(|_| "invalid read DB connection configuration")
        })
        .transpose()?;
    let mut agent = Agent {
        config,
        policy,
        transport,
        read_pool,
        store: PostgresStore { pool },
        clock: SystemClock,
        signing_key,
    };
    agent
        .run()
        .await
        .map_err(|code| format!("admin agent stopped: {code:?}").into())
}

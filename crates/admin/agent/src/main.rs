use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_agent::{
    channel::{Agent, HttpsTransport, SystemClock},
    config::Config,
    policy::Policy,
    store::PostgresStore,
};
use oteryn_admin_contracts::WireError;
#[tokio::main]
async fn main() -> Result<(), WireError> {
    let mut args = std::env::args_os().skip(1);
    let usage =
        "usage: oteryn-admin-agent CONFIG.toml [register-offline REQUEST.json DELIVERY.json]";
    let path = args.next().ok_or(usage)?;
    let offline = match args.next() {
        None => None,
        Some(command) if command == "register-offline" => {
            let request = args.next().ok_or(usage)?;
            let delivery = args.next().ok_or(usage)?;
            if args.next().is_some() {
                return Err(usage.into());
            }
            Some((request, delivery))
        }
        Some(_) => return Err(usage.into()),
    };
    let config = Config::parse(&std::fs::read_to_string(path)?)?;
    let policy = Policy::parse(&std::fs::read_to_string(&config.policy_file_path)?)?;
    let secret = std::fs::read_to_string(&config.signing_key_path)?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(secret.trim())?
        .try_into()
        .map_err(|_| "agent signing seed must be 32 bytes")?;
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&bytes);
    let url = std::env::var(&config.db_url_env_name)
        .map_err(|_| "configured DB URL environment variable missing")?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect_with(config.database_options(&url)?)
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
    let transport = HttpsTransport::new(&config)?;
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
        return Ok(());
    }
    agent
        .run()
        .await
        .map_err(|code| format!("admin agent stopped: {code:?}").into())
}

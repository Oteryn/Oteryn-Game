use oteryn_analytics_worker::{Worker, WorkerError};
use sqlx::postgres::PgPoolOptions;
use std::{env, process::ExitCode, time::Duration};

fn setting(name: &str) -> Result<String, WorkerError> {
    env::var(name).map_err(|_| WorkerError::Configuration)
}

async fn run() -> Result<(), WorkerError> {
    let source = setting("OTERYN_ANALYTICS_GAME_URL")?;
    let target = setting("OTERYN_ANALYTICS_DATABASE_URL")?;
    let epoch = setting("OTERYN_ANALYTICS_EPOCH")?
        .parse()
        .map_err(|_| WorkerError::Configuration)?;
    let key = std::fs::read(setting("OTERYN_ANALYTICS_KEY_FILE")?)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(WorkerError::Configuration)?;
    let game = PgPoolOptions::new()
        .max_connections(2)
        .connect(&source)
        .await?;
    let analytics = PgPoolOptions::new()
        .max_connections(2)
        .connect(&target)
        .await?;
    let worker = Worker::new(game, analytics, key, epoch).await?;
    let mut after = None;
    loop {
        after = worker.poll(after).await?;
        if after.is_none() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("analytics worker stopped: {error:?}");
            ExitCode::FAILURE
        }
    }
}

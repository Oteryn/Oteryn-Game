use super::{
    CancellationToken, DurabilityError, DurabilityRoot, Duration, NodeConfig, event_traced,
};
use crate::native_admission_source::recovery_locator::{
    Delivery, Locator, OPERATION, RecoveryLocatorDescriptor,
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::time::Instant;

const POLL: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const STORE_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Assignment {
    world: String,
    channel: String,
    generation: i64,
    epoch: i64,
}

impl Assignment {
    pub(super) fn new(
        config: &NodeConfig,
        generation: u64,
        epoch: i64,
    ) -> Result<Self, DurabilityError> {
        Ok(Self {
            world: config.scope.world_id.clone(),
            channel: config.scope.channel_id.clone(),
            generation: i64::try_from(generation)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            epoch,
        })
    }

    fn log(&self, class: &str, started: Instant) {
        event_traced(
            &format!(
                "event={OPERATION} world_id={} channel_id={} result={} elapsed_ms={}",
                self.world,
                self.channel,
                class,
                started.elapsed().as_millis(),
            ),
            None,
        );
    }
}

#[derive(sqlx::FromRow)]
struct Pending {
    account: String,
    character: String,
    source: String,
    present: bool,
    revision: i64,
    committed: String,
}

/// The publisher has a separate one-connection pool and serial transport.
/// Dropping the serving guard stops both database work and network exchanges.
pub(super) struct Reporter(tokio::task::JoinHandle<()>);

impl Drop for Reporter {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) fn start(
    root: &DurabilityRoot,
    assignment: Assignment,
    descriptor: RecoveryLocatorDescriptor,
    stop: CancellationToken,
) -> Option<Reporter> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(STORE_TIMEOUT)
        .connect_lazy_with(root.chat_relay_connect_options()?);
    Some(Reporter(
        oteryn_task_supervisor::spawn_lifecycle_supervised(
            "recovery_locator_reporter",
            None,
            async move {
                tokio::select! {
                    () = stop.cancelled() => {}
                    () = run(pool, assignment, descriptor) => {}
                }
            },
        ),
    ))
}

async fn run(pool: PgPool, assignment: Assignment, mut descriptor: RecoveryLocatorDescriptor) {
    let mut after: Option<String> = None;
    let mut backoff = POLL;
    loop {
        let started = Instant::now();
        let pending = tokio::time::timeout(STORE_TIMEOUT, sqlx::query_as::<_, Pending>(
            r#"SELECT character_id::text AS character, account_id::text AS account,
                      source_authority AS source, present, locator_revision AS revision,
                      to_char(committed_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"') AS committed
               FROM game_recovery_locator_outbox
               WHERE world_id=$1::text::uuid AND channel_id=$2::text::uuid
                 AND scope_ownership_generation=$3 AND assignment_epoch=$4
                 AND locator_revision>delivered_revision AND locator_revision>conflicted_revision
                 AND committed_at<=clock_timestamp()
                 AND character_id>coalesce($5::text::uuid,'00000000-0000-0000-0000-000000000000'::uuid)
               ORDER BY character_id LIMIT 1"#,
        )
        .bind(&assignment.world)
        .bind(&assignment.channel)
        .bind(assignment.generation)
        .bind(assignment.epoch)
        .bind(after.as_deref())
        .fetch_optional(&pool)).await;
        let row = match pending {
            Ok(Ok(Some(row))) => row,
            Ok(Ok(None)) => {
                after = None;
                tokio::time::sleep(POLL).await;
                continue;
            }
            _ => {
                assignment.log("read_unavailable", started);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(MAX_BACKOFF);
                continue;
            }
        };
        let delivery = descriptor
            .send(&Locator {
                source_authority: &row.source,
                assignment_epoch: assignment.epoch,
                scope_ownership_generation: assignment.generation,
                world_id: &assignment.world,
                channel_id: &assignment.channel,
                account_id: &row.account,
                character_id: &row.character,
                present: row.present,
                locator_revision: row.revision,
                committed_at: &row.committed,
            })
            .await;
        let update = match delivery {
            Ok(Delivery::Acknowledged(_)) => Some(
                "UPDATE game_recovery_locator_outbox SET delivered_revision=locator_revision
                 WHERE character_id=$1::text::uuid AND locator_revision=$2 AND assignment_epoch=$3",
            ),
            Ok(Delivery::Conflict) => Some(
                "UPDATE game_recovery_locator_outbox SET conflicted_revision=locator_revision
                 WHERE character_id=$1::text::uuid AND locator_revision=$2 AND assignment_epoch=$3",
            ),
            _ => None,
        };
        let class = match delivery {
            Ok(Delivery::Acknowledged(_)) => "acknowledged",
            Ok(Delivery::Conflict) => "conflict",
            Ok(Delivery::Malformed) => "malformed",
            Ok(Delivery::Unauthorized) => "unauthorized",
            Ok(Delivery::RateLimited) => "rate_limited",
            Ok(Delivery::Unavailable) => "unavailable",
            Ok(Delivery::InvalidResponse) => "invalid_response",
            Err(_) => "exchange_failed",
        };
        after = Some(row.character);
        if let Some(update) = update {
            let stored = tokio::time::timeout(
                STORE_TIMEOUT,
                sqlx::query(update)
                    .bind(after.as_deref())
                    .bind(row.revision)
                    .bind(assignment.epoch)
                    .execute(&pool),
            )
            .await;
            if matches!(stored, Ok(Ok(_))) {
                assignment.log(class, started);
                backoff = POLL;
                continue;
            }
            assignment.log("write_unavailable", started);
        } else {
            assignment.log(class, started);
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

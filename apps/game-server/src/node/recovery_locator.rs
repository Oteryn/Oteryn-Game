use super::{CancellationToken, DurabilityRoot, Duration, event_traced, uuid_text};
use crate::durability::runtime_scope_assignment::{NodeRegistrationFact, RuntimeScopeAssignment};
use crate::foundation::RuntimeScopeRefV1;
use crate::native_admission_source::recovery_locator::{
    Delivery, Locator, OPERATION, RecoveryLocatorDescriptor,
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::time::Instant;

const POLL: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const STORE_TIMEOUT: Duration = Duration::from_secs(3);

struct Assignment {
    world: String,
    channel: String,
    generation: u64,
    epoch: i64,
}

impl Assignment {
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
    current: RuntimeScopeAssignment,
    node: NodeRegistrationFact,
    epoch: i64,
    source: String,
    descriptor: RecoveryLocatorDescriptor,
    stop: CancellationToken,
) -> Option<Reporter> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = current.scope
    else {
        return None;
    };
    let assignment = Assignment {
        world: uuid_text(world_id.as_bytes()),
        channel: uuid_text(channel_id.as_bytes()),
        generation: current.ownership_generation,
        epoch,
    };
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
                    () = async {
                        let mut backoff = POLL;
                        loop {
                            let started = Instant::now();
                            let bound = tokio::time::timeout(
                                STORE_TIMEOUT,
                                DurabilityRoot::bind_recovery_locator_assignment(
                                    &pool, &current, node, epoch, &source,
                                ),
                            ).await;
                            if matches!(bound, Ok(Ok(()))) {
                                break;
                            }
                            assignment.log("binding_unavailable", started);
                            tokio::time::sleep(backoff).await;
                            backoff = (backoff * 2).min(MAX_BACKOFF);
                        }
                        run(pool, assignment, descriptor).await;
                    } => {}
                }
            },
        ),
    ))
}

async fn run(pool: PgPool, assignment: Assignment, mut descriptor: RecoveryLocatorDescriptor) {
    // The current binding may deliver an unbound or retired owner's latest
    // placement. Keep its committed revision and timestamp across that handover.
    let generation = assignment.generation.to_string();
    let mut after: Option<String> = None;
    let mut backoff = POLL;
    loop {
        let started = Instant::now();
        let pending = tokio::time::timeout(STORE_TIMEOUT, sqlx::query_as::<_, Pending>(
            r#"SELECT o.character_id::text AS character, o.account_id::text AS account,
                      a.source_authority AS source, o.present, o.locator_revision AS revision,
                      to_char(o.committed_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"') AS committed
               FROM game_recovery_locator_outbox o
               JOIN game_runtime_scope_assignments c
                 ON c.scope_key='\x01'::bytea || uuid_send(o.world_id) || uuid_send(o.channel_id)
                AND c.state=1 AND c.ownership_generation=$3::text::numeric
               JOIN game_recovery_locator_assignments a
                 ON a.world_id=o.world_id AND a.channel_id=o.channel_id
                AND a.scope_ownership_generation=c.ownership_generation AND a.assignment_epoch=$4
               WHERE o.world_id=$1::text::uuid AND o.channel_id=$2::text::uuid
                 AND o.locator_revision>o.delivered_revision
                 AND (o.assignment_epoch IS NULL OR o.assignment_epoch<=$4)
                 AND (o.scope_ownership_generation IS NULL OR o.scope_ownership_generation<=c.ownership_generation)
                 AND o.committed_at<=clock_timestamp()
                 AND o.character_id>coalesce($5::text::uuid,'00000000-0000-0000-0000-000000000000'::uuid)
               ORDER BY o.character_id LIMIT 1"#,
        )
        .bind(&assignment.world)
        .bind(&assignment.channel)
        .bind(&generation)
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
        if matches!(delivery, Ok(Delivery::Acknowledged(_))) {
            let stored = tokio::time::timeout(
                STORE_TIMEOUT,
                sqlx::query(
                    "UPDATE game_recovery_locator_outbox SET delivered_revision=locator_revision
                     WHERE character_id=$1::text::uuid AND locator_revision=$2",
                )
                .bind(after.as_deref())
                .bind(row.revision)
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

use super::{CancellationToken, DurabilityRoot, Duration, event_traced, uuid_text};
use crate::durability::runtime_scope_assignment::{NodeRegistrationFact, RuntimeScopeAssignment};
use crate::foundation::RuntimeScopeRefV1;
use crate::native_admission_source::recovery_locator::{
    Delivery, Locator, MAX_COUNTER, OPERATION, RecoveryLocatorDescriptor,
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
    descriptor: std::sync::Arc<tokio::sync::Mutex<RecoveryLocatorDescriptor>>,
    stop: CancellationToken,
) -> Option<Reporter> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = current.scope
    else {
        return None;
    };
    if current.ownership_generation > MAX_COUNTER as u64 {
        return None;
    }
    let assignment = Assignment {
        world: uuid_text(world_id.as_bytes()),
        channel: uuid_text(channel_id.as_bytes()),
        generation: current.ownership_generation,
        epoch,
    };
    let pool = root.slot_member().pool(
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(STORE_TIMEOUT),
        root.chat_relay_connect_options()?,
    );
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

async fn run(
    pool: PgPool,
    assignment: Assignment,
    descriptor: std::sync::Arc<tokio::sync::Mutex<RecoveryLocatorDescriptor>>,
) {
    // Commit the binding and revision before sending. Retries by this owner
    // use the same payload, even if the previous acknowledgement was lost.
    let generation = assignment.generation.to_string();
    let mut after: Option<String> = None;
    let mut backoff = POLL;
    loop {
        let started = Instant::now();
        let pending = tokio::time::timeout(STORE_TIMEOUT, sqlx::query_as::<_, Pending>(
            r#"WITH holder AS MATERIALIZED (
                   SELECT c.world_id, c.channel_id, c.holder_node_id, c.holder_registration_revision
                   FROM game_runtime_scope_assignments c
                   WHERE c.scope_key='\x01'::bytea || uuid_send($1::text::uuid) || uuid_send($2::text::uuid)
                     AND c.state=1 AND c.ownership_generation=$3::text::numeric
                   FOR SHARE OF c SKIP LOCKED
               ), current_holder AS MATERIALIZED (
                   SELECT world_id, channel_id FROM holder
                   WHERE game_node_lock_current_registration(holder_node_id, holder_registration_revision)
               ), binding AS MATERIALIZED (
                   SELECT a.world_id, a.channel_id, a.source_authority
                   FROM current_holder h
                   JOIN game_recovery_locator_assignments a USING (world_id, channel_id)
                   WHERE a.scope_ownership_generation=$3::text::numeric AND a.assignment_epoch=$4
                   FOR SHARE OF a SKIP LOCKED
               ), pending AS MATERIALIZED (
                   SELECT o.*, b.source_authority AS bound_source
                   FROM binding b
                   JOIN game_recovery_locator_outbox o USING (world_id, channel_id)
                   WHERE o.locator_revision>o.delivered_revision
                     AND (o.assignment_epoch IS NULL OR o.assignment_epoch<=$4)
                     AND (o.scope_ownership_generation IS NULL OR o.scope_ownership_generation<=$3::text::numeric)
                     AND o.committed_at<=clock_timestamp()
                     AND o.character_id>coalesce($5::text::uuid,'00000000-0000-0000-0000-000000000000'::uuid)
                   ORDER BY o.character_id LIMIT 1 FOR UPDATE OF o SKIP LOCKED
               )
               SELECT character_id::text AS character, account_id::text AS account,
                      bound_source AS source, present,
                      CASE WHEN (assignment_epoch, scope_ownership_generation, source_authority)
                                IS DISTINCT FROM ($4, $3::text::numeric, bound_source)
                           THEN game_write_recovery_locator(
                               character_id, account_id, world_id, channel_id, present,
                               $4, $3::text::numeric, bound_source, committed_at)
                           ELSE locator_revision END AS revision,
                      to_char(committed_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"') AS committed
               FROM pending"#,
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
            .lock()
            .await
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
                    r#"WITH holder AS MATERIALIZED (
                   SELECT c.world_id, c.channel_id, c.holder_node_id, c.holder_registration_revision
                   FROM game_runtime_scope_assignments c
                   WHERE c.scope_key='\x01'::bytea || uuid_send($1::text::uuid) || uuid_send($2::text::uuid)
                     AND c.state=1 AND c.ownership_generation=$3::text::numeric
                   FOR SHARE OF c
               ), current_holder AS MATERIALIZED (
                   SELECT world_id, channel_id FROM holder
                   WHERE game_node_lock_current_registration(holder_node_id, holder_registration_revision)
               ), binding AS MATERIALIZED (
                   SELECT a.world_id, a.channel_id, a.source_authority
                   FROM current_holder h
                   JOIN game_recovery_locator_assignments a USING (world_id, channel_id)
                   WHERE a.scope_ownership_generation=$3::text::numeric AND a.assignment_epoch=$4
                   FOR SHARE OF a
               )
                       UPDATE game_recovery_locator_outbox o SET delivered_revision=o.locator_revision
                       FROM binding b
                       WHERE o.world_id=b.world_id AND o.channel_id=b.channel_id
                         AND o.character_id=$5::text::uuid AND o.locator_revision=$6
                         AND o.assignment_epoch=$4 AND o.scope_ownership_generation=$3::text::numeric
                         AND o.source_authority=b.source_authority AND b.source_authority=$7"#,
                )
                .bind(&assignment.world)
                .bind(&assignment.channel)
                .bind(&generation)
                .bind(assignment.epoch)
                .bind(after.as_deref())
                .bind(row.revision)
                .bind(&row.source)
                .execute(&pool),
            )
            .await;
            if let Ok(Ok(result)) = stored {
                let class = if result.rows_affected() == 1 {
                    class
                } else {
                    "stale_ack"
                };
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

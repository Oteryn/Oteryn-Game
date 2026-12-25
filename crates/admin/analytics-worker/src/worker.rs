use crate::{
    event::{Event, Fact, MinuteCount, Observation, Rejection},
    identity::Identity,
};
use sqlx::{PgPool, postgres::PgTransaction};
use uuid::Uuid;

const BATCH: i64 = 1_000;
const DAY_MS: i64 = 86_400_000;

/// Public errors contain no connection string, raw event or actor identifiers.
#[derive(Debug)]
pub enum WorkerError {
    Configuration,
    Database(Option<String>),
    EpochMismatch,
    ScopeMismatch,
    SourceGap,
}

impl From<sqlx::Error> for WorkerError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(
            error
                .as_database_error()
                .and_then(sqlx::error::DatabaseError::code)
                .map(|code| code.into_owned()),
        )
    }
}

#[derive(sqlx::FromRow)]
struct Stream {
    stream_id: Uuid,
    node_id: Uuid,
    world_id: Uuid,
    channel_id: Uuid,
    head: i64,
    acknowledged: i64,
    queue_full: i64,
    spool_full: i64,
    publish_failed: i64,
    observed_through_ms: Option<i64>,
    heartbeat_ms: i64,
    registered_ms: i64,
    closed: bool,
}

#[derive(sqlx::FromRow)]
struct Checkpoint {
    sequence: i64,
    node_id: Uuid,
    world_id: Uuid,
    channel_id: Uuid,
    epoch: i64,
}

#[derive(sqlx::FromRow)]
struct Record {
    sequence: i64,
    event_id: Uuid,
    envelope: String,
    digest: Vec<u8>,
}

pub struct Worker {
    game: PgPool,
    analytics: PgPool,
    identity: Identity,
}

impl Worker {
    pub async fn new(
        game: PgPool,
        analytics: PgPool,
        key: [u8; 32],
        epoch: i64,
    ) -> Result<Self, WorkerError> {
        let identity = Identity::new(key, epoch).ok_or(WorkerError::Configuration)?;
        let game_name: String = sqlx::query_scalar("SELECT current_database()::text")
            .fetch_one(&game)
            .await?;
        let analytics_name: String = sqlx::query_scalar("SELECT current_database()::text")
            .fetch_one(&analytics)
            .await?;
        if game_name == analytics_name {
            return Err(WorkerError::Configuration);
        }
        let key_check = identity.key_check();
        sqlx::query(
            "INSERT INTO analytics_internal.key_epochs VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(epoch)
        .bind(key_check.as_slice())
        .execute(&analytics)
        .await?;
        let matches: bool = sqlx::query_scalar(
            "SELECT key_check = $2 FROM analytics_internal.key_epochs WHERE epoch = $1",
        )
        .bind(epoch)
        .bind(key_check.as_slice())
        .fetch_one(&analytics)
        .await?;
        if !matches {
            return Err(WorkerError::EpochMismatch);
        }
        Ok(Self {
            game,
            analytics,
            identity,
        })
    }

    /// A bounded page of streams and one ordered batch per stream. Call with
    /// the returned cursor until None, then begin the next sweep from None.
    pub async fn poll(&self, after: Option<Uuid>) -> Result<Option<Uuid>, WorkerError> {
        let streams = sqlx::query_as::<_, Stream>(
            "SELECT stream_id, node_id, world_id, channel_id, head, acknowledged, queue_full,
                    spool_full, publish_failed, observed_through_ms, closed,
                    floor(extract(epoch FROM heartbeat_at) * 1000)::bigint AS heartbeat_ms,
                    floor(extract(epoch FROM registered_at) * 1000)::bigint AS registered_ms
             FROM game_analytics_spool.streams
             WHERE stream_id > coalesce($1, '00000000-0000-0000-0000-000000000000'::uuid)
             ORDER BY stream_id LIMIT 64",
        )
        .bind(after)
        .fetch_all(&self.game)
        .await?;
        for stream in &streams {
            self.consume(stream).await?;
        }
        if streams.is_empty() {
            crate::economy::poll(&self.game, &self.analytics).await?;
            sqlx::query("SELECT analytics_internal.refresh_economy()")
                .execute(&self.analytics)
                .await?;
            sqlx::query("SELECT analytics_internal.refresh_activity()")
                .execute(&self.analytics)
                .await?;
            sqlx::query("SELECT analytics_internal.run_retention()")
                .execute(&self.analytics)
                .await?;
        }
        Ok(streams.last().map(|s| s.stream_id))
    }

    async fn consume(&self, stream: &Stream) -> Result<(), WorkerError> {
        const CHECKPOINT: &str = "SELECT sequence, node_id, world_id, channel_id, epoch
             FROM analytics_internal.spool_checkpoint WHERE stream_id = $1";
        let initial = sqlx::query_as::<_, Checkpoint>(sqlx::AssertSqlSafe(CHECKPOINT))
            .bind(stream.stream_id)
            .fetch_optional(&self.analytics)
            .await?;
        let after = initial.as_ref().map_or(0, |c| c.sequence);

        // Distinguish a stale read under concurrent progress from a Game
        // restore behind the analytics checkpoint.
        if after > stream.head {
            let current: Option<i64> = sqlx::query_scalar(
                "SELECT head FROM game_analytics_spool.streams WHERE stream_id = $1",
            )
            .bind(stream.stream_id)
            .fetch_optional(&self.game)
            .await?;
            return if current.is_some_and(|head| head >= after) {
                Ok(())
            } else {
                Err(WorkerError::SourceGap)
            };
        }
        if initial
            .as_ref()
            .is_some_and(|c| c.epoch != self.identity.epoch)
        {
            if stream.closed && after == stream.head {
                return self.acknowledge(stream, after).await;
            }
            return Err(WorkerError::EpochMismatch);
        }
        let records = sqlx::query_as::<_, Record>(
            "SELECT sequence, event_id, envelope::text AS envelope,
                    sha256(convert_to(envelope::text, 'UTF8')) AS digest
             FROM game_analytics_spool.events
             WHERE stream_id = $1 AND sequence > $2 AND sequence <= $3
             ORDER BY sequence LIMIT $4",
        )
        .bind(stream.stream_id)
        .bind(after)
        .bind(stream.head)
        .bind(BATCH)
        .fetch_all(&self.game)
        .await?;

        let mut tx = self.analytics.begin().await?;
        sqlx::query(
            "INSERT INTO analytics_internal.spool_checkpoint
                (stream_id, node_id, world_id, channel_id, epoch, registered_ms)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(stream.stream_id)
        .bind(stream.node_id)
        .bind(stream.world_id)
        .bind(stream.channel_id)
        .bind(self.identity.epoch)
        .bind(stream.registered_ms)
        .execute(&mut *tx)
        .await?;
        let checkpoint = sqlx::query_as::<_, Checkpoint>(
            "SELECT sequence, node_id, world_id, channel_id, epoch
             FROM analytics_internal.spool_checkpoint WHERE stream_id = $1 FOR UPDATE",
        )
        .bind(stream.stream_id)
        .fetch_one(&mut *tx)
        .await?;
        if checkpoint.epoch != self.identity.epoch {
            return Err(WorkerError::EpochMismatch);
        }
        if checkpoint.node_id != stream.node_id
            || checkpoint.world_id != stream.world_id
            || checkpoint.channel_id != stream.channel_id
        {
            return Err(WorkerError::ScopeMismatch);
        }
        if checkpoint.sequence != after {
            // A concurrent batch has superseded the records read above.
            return Ok(());
        }

        check_prefix(after, stream.head, stream.acknowledged, &records)?;
        let mut invalid = 0_i64;
        let mut unsupported = 0_i64;
        let mut through = after;
        for record in records {
            through = record.sequence;
            match self.ingest(&mut tx, stream.stream_id, record).await? {
                Ok(()) => {}
                Err(Rejection::Invalid) => invalid += 1,
                Err(Rejection::Unsupported) => unsupported += 1,
            }
        }

        // The watermark and loss counters describe this snapshot's full
        // prefix. Never publish that frontier while some events are pending.
        let at_head = through == stream.head;
        sqlx::query(
            "UPDATE analytics_internal.spool_checkpoint
             SET sequence = $2, invalid = invalid + $3, unsupported = unsupported + $4,
                 queue_full = greatest(queue_full, $5), spool_full = greatest(spool_full, $6),
                 publish_failed = greatest(publish_failed, $7),
                 observed_through_ms = greatest(observed_through_ms, $8),
                 heartbeat_ms = greatest(heartbeat_ms, $9), closed = closed OR $10,
                 registered_ms = coalesce(registered_ms, $11)
             WHERE stream_id = $1",
        )
        .bind(stream.stream_id)
        .bind(through)
        .bind(invalid)
        .bind(unsupported)
        .bind(at_head.then_some(stream.queue_full))
        .bind(at_head.then_some(stream.spool_full))
        .bind(at_head.then_some(stream.publish_failed))
        .bind(stream.observed_through_ms.filter(|_| at_head))
        .bind(at_head.then_some(stream.heartbeat_ms))
        .bind(at_head && stream.closed)
        .bind(stream.registered_ms)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.acknowledge(stream, through).await
    }

    async fn acknowledge(&self, stream: &Stream, through: i64) -> Result<(), WorkerError> {
        if through > stream.acknowledged {
            sqlx::query("SELECT game_analytics_spool.acknowledge($1, $2)")
                .bind(stream.stream_id)
                .bind(through)
                .execute(&self.game)
                .await?;
        }
        Ok(())
    }

    async fn ingest(
        &self,
        tx: &mut PgTransaction<'_>,
        stream: Uuid,
        record: Record,
    ) -> Result<Result<(), Rejection>, WorkerError> {
        let distinct = sqlx::query(
            "INSERT INTO analytics_internal.spool_receipt (stream_id, event_id, digest)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(stream)
        .bind(record.event_id)
        .bind(&record.digest)
        .execute(&mut **tx)
        .await?
        .rows_affected()
            != 0;
        if !distinct {
            let identical: bool = sqlx::query_scalar(
                "SELECT digest = $3 FROM analytics_internal.spool_receipt
                 WHERE stream_id = $1 AND event_id = $2",
            )
            .bind(stream)
            .bind(record.event_id)
            .bind(&record.digest)
            .fetch_one(&mut **tx)
            .await?;
            return Ok(if identical {
                Ok(())
            } else {
                Err(Rejection::Invalid)
            });
        }

        let decoded = serde_json::from_str(&record.envelope)
            .map_err(|_| Rejection::Invalid)
            .and_then(|value| Observation::decode(record.event_id, value));
        let observation = match decoded {
            Ok(observation) => observation,
            Err(rejection) => return Ok(Err(rejection)),
        };
        let at_ms = match &observation {
            Observation::Individual(event) => event.at_ms,
            Observation::Minute(count) => count.at_ms,
        };
        let valid_date: bool =
            sqlx::query_scalar("SELECT analytics_internal.ensure_telemetry_day($1, $2)")
                .bind(stream)
                .bind(at_ms)
                .fetch_one(&mut **tx)
                .await?;
        if !valid_date {
            return Ok(Err(Rejection::Invalid));
        }
        let event = match observation {
            Observation::Individual(event) => event,
            Observation::Minute(count) => {
                add_minute_count(tx, stream, &count).await?;
                return Ok(Ok(()));
            }
        };
        let character = self
            .pseudonym(tx, "character", event.actor.character_id)
            .await?;

        match &event.fact {
            Fact::Death { level, cause } => {
                sqlx::query(
                    "INSERT INTO analytics_internal.fact_death
                        (stream_id, event_id, occurred_at_ms, character_actor_id, level, cause)
                     VALUES ($1, $2, $3, $4, $5, $6)",
                )
                .bind(stream)
                .bind(record.event_id)
                .bind(event.at_ms)
                .bind(character)
                .bind(level)
                .bind(cause)
                .execute(&mut **tx)
                .await?;
            }
            Fact::Level {
                previous_level,
                level,
            } => {
                sqlx::query(
                    "INSERT INTO analytics_internal.fact_level
                        (stream_id, event_id, occurred_at_ms, character_actor_id, previous_level, level)
                     VALUES ($1, $2, $3, $4, $5, $6)",
                )
                .bind(stream)
                .bind(record.event_id)
                .bind(event.at_ms)
                .bind(character)
                .bind(previous_level)
                .bind(level)
                .execute(&mut **tx)
                .await?;
            }
            Fact::SessionStarted(_) | Fact::SessionEnded { .. } => {
                return self.session(tx, stream, event, character).await;
            }
        }
        Ok(Ok(()))
    }

    async fn pseudonym(
        &self,
        tx: &mut PgTransaction<'_>,
        kind: &str,
        id: Uuid,
    ) -> Result<Uuid, WorkerError> {
        let binding = self.identity.actor(kind, id);
        Ok(
            sqlx::query_scalar("SELECT analytics_private.issue_actor($1, $2, $3, $4)")
                .bind(self.identity.epoch)
                .bind(kind)
                .bind(binding.as_slice())
                .bind(id)
                .fetch_one(&mut **tx)
                .await?,
        )
    }

    async fn session(
        &self,
        tx: &mut PgTransaction<'_>,
        stream: Uuid,
        event: Event,
        character: Uuid,
    ) -> Result<Result<(), Rejection>, WorkerError> {
        let key = self.identity.session(
            stream,
            event.session_id,
            event.generation,
            event.actor.character_id,
        );
        sqlx::query(
            "INSERT INTO analytics_internal.fact_session_key (stream_id, session_key, first_day_ms)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(stream)
        .bind(key.as_slice())
        .bind(event.at_ms / DAY_MS * DAY_MS)
        .execute(&mut **tx)
        .await?;
        let first_day: i64 = sqlx::query_scalar(
            "SELECT first_day_ms FROM analytics_internal.fact_session_key
             WHERE stream_id = $1 AND session_key = $2",
        )
        .bind(stream)
        .bind(key.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        let account = self
            .pseudonym(tx, "account", event.actor.account_id)
            .await?;
        let (start, end, client, duration, reason) = match event.fact {
            Fact::SessionStarted(client) => (Some(event.at_ms), None, client, None, None),
            Fact::SessionEnded {
                duration_ms,
                reason,
            } => (
                None,
                Some(event.at_ms),
                None,
                Some(duration_ms),
                Some(reason),
            ),
            _ => return Ok(Err(Rejection::Invalid)),
        };
        let updated = sqlx::query(
            "INSERT INTO analytics_internal.fact_session AS f
                (stream_id, session_key, account_actor_id, character_actor_id, started_at_ms,
                 ended_at_ms, client_version, duration_ms, end_reason, first_day_ms)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (first_day_ms, stream_id, session_key) DO UPDATE SET
                started_at_ms = coalesce(f.started_at_ms, excluded.started_at_ms),
                ended_at_ms = coalesce(f.ended_at_ms, excluded.ended_at_ms),
                client_version = coalesce(f.client_version, excluded.client_version),
                duration_ms = coalesce(f.duration_ms, excluded.duration_ms),
                end_reason = coalesce(f.end_reason, excluded.end_reason)
             WHERE f.account_actor_id = excluded.account_actor_id
                AND f.character_actor_id = excluded.character_actor_id
                AND (f.started_at_ms IS NULL OR excluded.started_at_ms IS NULL)
                AND (f.ended_at_ms IS NULL OR excluded.ended_at_ms IS NULL)
                AND (f.started_at_ms <= excluded.ended_at_ms
                     OR f.ended_at_ms >= excluded.started_at_ms)",
        )
        .bind(stream)
        .bind(key.as_slice())
        .bind(account)
        .bind(character)
        .bind(start)
        .bind(end)
        .bind(client)
        .bind(duration)
        .bind(reason)
        .bind(first_day)
        .execute(&mut **tx)
        .await?
        .rows_affected();
        Ok(if updated == 1 {
            Ok(())
        } else {
            Err(Rejection::Invalid)
        })
    }
}

/// Add the count to its day. The receipt of the event is in the same transaction.
async fn add_minute_count(
    tx: &mut PgTransaction<'_>,
    stream: Uuid,
    count: &MinuteCount,
) -> Result<(), WorkerError> {
    sqlx::query("SELECT analytics_internal.add_minute_count($1, $2, $3, $4, $5)")
        .bind(stream)
        .bind(count.at_ms)
        .bind(&count.creature_key)
        .bind(&count.item_key)
        .bind(count.count)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

fn check_prefix(
    after: i64,
    head: i64,
    acknowledged: i64,
    records: &[Record],
) -> Result<(), WorkerError> {
    if acknowledged > after || (head - after).min(BATCH) != records.len() as i64 {
        return Err(WorkerError::SourceGap);
    }
    let mut expected = after;
    for record in records {
        expected += 1;
        if record.sequence != expected {
            return Err(WorkerError::SourceGap);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pruned_pending_and_gapped_prefixes() {
        let record = |sequence| Record {
            sequence,
            event_id: Uuid::from_u128(sequence as u128),
            envelope: String::from("null"),
            digest: Vec::new(),
        };
        assert!(check_prefix(2, 4, 2, &[record(3), record(4)]).is_ok());
        assert!(matches!(
            check_prefix(2, 4, 3, &[record(3), record(4)]),
            Err(WorkerError::SourceGap)
        ));
        assert!(matches!(
            check_prefix(2, 4, 2, &[record(4), record(4)]),
            Err(WorkerError::SourceGap)
        ));
        assert!(matches!(
            check_prefix(2, 4, 2, &[record(3)]),
            Err(WorkerError::SourceGap)
        ));
    }
}

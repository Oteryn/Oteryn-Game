use crate::WorkerError;
use sqlx::{PgPool, postgres::PgTransaction};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Fact {
    sequence: i64,
    event_id: Uuid,
    kind: String,
    world_id: Uuid,
    occurred_at_ms: i64,
    item_key: Option<String>,
    units: i64,
    unit_price: Option<i64>,
    source: Option<String>,
    direction: Option<String>,
}

impl Fact {
    async fn write(&self, tx: &mut PgTransaction<'_>) -> Result<(), WorkerError> {
        let claimed = sqlx::query(
            "INSERT INTO analytics_internal.economy_receipt VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(&self.kind)
        .bind(self.event_id)
        .execute(&mut **tx)
        .await?
        .rows_affected();
        if claimed == 0 {
            return Ok(());
        }

        let eligible: bool =
            sqlx::query_scalar("SELECT analytics_internal.ensure_economy_day($1, $2)")
                .bind(self.world_id)
                .bind(self.occurred_at_ms)
                .fetch_one(&mut **tx)
                .await?;
        if !eligible {
            // Expired rows must never be resurrected. A future timestamp
            // instead keeps the batch pending so it can be investigated.
            let expired: bool = sqlx::query_scalar(
                "SELECT $1::bigint < floor(extract(epoch FROM statement_timestamp()) * 1000)
                    - 34560000000",
            )
            .bind(self.occurred_at_ms)
            .fetch_one(&mut **tx)
            .await?;
            return if expired {
                Ok(())
            } else {
                Err(WorkerError::SourceGap)
            };
        }

        match self.kind.as_str() {
            "item" => {
                sqlx::query("INSERT INTO analytics_internal.fact_item_flow VALUES ($1,$2,$3,$4,$5)")
                    .bind(self.occurred_at_ms)
                    .bind(self.event_id)
                    .bind(self.world_id)
                    .bind(&self.item_key)
                    .bind(self.units)
                    .execute(&mut **tx)
                    .await?
            }
            "currency" => {
                sqlx::query(
                    "INSERT INTO analytics_internal.fact_currency_flow VALUES ($1,$2,$3,$4,$5,$6)",
                )
                .bind(self.occurred_at_ms)
                .bind(self.event_id)
                .bind(self.world_id)
                .bind(&self.source)
                .bind(&self.direction)
                .bind(self.units)
                .execute(&mut **tx)
                .await?
            }
            "market" => {
                sqlx::query(
                    "INSERT INTO analytics_internal.fact_market_trade VALUES ($1,$2,$3,$4,$5,$6)",
                )
                .bind(self.occurred_at_ms)
                .bind(self.event_id)
                .bind(self.world_id)
                .bind(&self.item_key)
                .bind(self.units)
                .bind(self.unit_price)
                .execute(&mut **tx)
                .await?
            }
            _ => return Err(WorkerError::SourceGap),
        };
        Ok(())
    }
}

pub(crate) async fn poll(game: &PgPool, analytics: &PgPool) -> Result<(), WorkerError> {
    let facts = sqlx::query_as::<_, Fact>(
        "SELECT sequence, event_id, kind, world_id, occurred_at_ms, item_key, units,
                unit_price, source, direction
         FROM game_analytics_spool.economy_events ORDER BY sequence LIMIT 1000",
    )
    .fetch_all(game)
    .await?;
    if facts.is_empty() {
        return Ok(());
    }
    let mut tx = analytics.begin().await?;
    let mut sequences = Vec::with_capacity(facts.len());
    for fact in facts {
        fact.write(&mut tx).await?;
        sequences.push(fact.sequence);
    }
    tx.commit().await?;
    sqlx::query("SELECT game_analytics_spool.acknowledge_economy($1)")
        .bind(sequences)
        .execute(game)
        .await?;
    Ok(())
}

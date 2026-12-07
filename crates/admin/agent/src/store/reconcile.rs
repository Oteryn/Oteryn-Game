use super::*;
use oteryn_admin_contracts::NodeReceipt;
use serde_json::Value;
use sqlx::types::Json;

#[derive(Clone)]
pub struct PendingResult {
    pub owner_epoch: i64,
    pub request: Request,
    pub binding: String,
    pub body: Option<Value>,
}

impl PostgresStore {
    pub(super) async fn journal(
        &self,
        agent: &str,
        epoch: i64,
        request: &Request,
        binding: &str,
    ) -> Result<(), E> {
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        let conflict = if request.kind == oteryn_admin_contracts::Kind::Command {
            let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
            let intent = oteryn_admin_contracts::effect_command_digest(request)
                .map_err(|_| E::AdmInvalidParams)?;
            oteryn_gameplay_durability::admin_effects::register_effect_attempt(
                &mut tx, &envelope, &intent, agent, epoch,
            )
            .await
            .map_err(attempt_error)?
                == Attempt::ConflictRecorded
        } else {
            false
        };
        let journaled: Option<String> = sqlx::query_scalar(
            "INSERT INTO admin_result_delivery AS d(agent_id,owner_epoch,request_id,request,binding)
             VALUES ($1,$2,$3::uuid,$4,$5)
             ON CONFLICT (agent_id,request_id) DO UPDATE SET binding=d.binding
             WHERE d.owner_epoch=excluded.owner_epoch AND d.binding=excluded.binding
               AND d.request=excluded.request
             RETURNING request_id::text",
        )
        .bind(agent)
        .bind(epoch)
        .bind(&request.request_id)
        .bind(Json(request))
        .bind(binding)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?;
        journaled.ok_or(E::AdmIdempotencyConflict)?;
        tx.commit().await.map_err(ack_error)?;
        if conflict {
            return Err(E::AdmIdempotencyConflict);
        }
        Ok(())
    }

    pub(super) async fn due(
        &self,
        agent: &str,
        epoch: i64,
        now: i64,
    ) -> Result<Option<PendingResult>, E> {
        // Claim one at a time so a pass that runs out of time leaves the other
        // rows ready. Retirement closes the journal only. Evidence is retained
        // under its original receipt, idempotency and ledger identities.
        let row: Option<(i64, Json<Request>, String, Option<Value>)> = sqlx::query_as(
            "WITH retire AS (
                SELECT request_id FROM admin_result_delivery
                WHERE agent_id=$1 AND (owner_epoch<$2 OR (owner_epoch=$2 AND
                    (request->>'expires_at')::timestamptz <= to_timestamp($3)))
                ORDER BY owner_epoch,retry_at,request_id LIMIT 32 FOR UPDATE SKIP LOCKED
             ), retired AS (
                DELETE FROM admin_result_delivery d USING retire
                WHERE d.agent_id=$1 AND d.request_id=retire.request_id
             ), due AS (
                SELECT request_id FROM admin_result_delivery
                WHERE agent_id=$1 AND owner_epoch=$2 AND retry_at<=clock_timestamp()
                  AND (request->>'expires_at')::timestamptz > to_timestamp($3)
                ORDER BY retry_at,request_id LIMIT 1 FOR UPDATE SKIP LOCKED
             )
             UPDATE admin_result_delivery d SET retry_at=clock_timestamp()+interval '10 seconds'
             FROM due WHERE d.agent_id=$1 AND d.request_id=due.request_id
             RETURNING d.owner_epoch,d.request,d.binding,d.body",
        )
        .bind(agent)
        .bind(epoch)
        .bind(now.saturating_sub(JOURNAL_LATE_GRACE_SECONDS) as f64)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(row.map(
            |(owner_epoch, Json(request), binding, body)| PendingResult {
                owner_epoch,
                request,
                binding,
                body,
            },
        ))
    }

    pub(super) async fn save_delivery(
        &self,
        agent: &str,
        epoch: i64,
        request_id: &str,
        body: &Value,
    ) -> Result<Value, E> {
        let stored = sqlx::query_scalar(
            "UPDATE admin_result_delivery SET body=COALESCE(body,$4),
                retry_at=GREATEST(retry_at,clock_timestamp()+interval '10 seconds')
             WHERE agent_id=$1 AND owner_epoch=$2 AND request_id=$3::uuid RETURNING body",
        )
        .bind(agent)
        .bind(epoch)
        .bind(request_id)
        .bind(body)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(stored.unwrap_or_else(|| body.clone()))
    }

    pub(super) async fn close_delivery(
        &self,
        agent: &str,
        epoch: i64,
        request_id: &str,
    ) -> Result<(), E> {
        sqlx::query("DELETE FROM admin_result_delivery WHERE agent_id=$1 AND owner_epoch=$2 AND request_id=$3::uuid")
            .bind(agent)
            .bind(epoch)
            .bind(request_id)
            .execute(&self.pool)
            .await
            .map_err(ack_error)?;
        Ok(())
    }

    pub(super) async fn node_receipt(
        &self,
        request: &Request,
        binding: &str,
    ) -> Result<Option<NodeReceipt>, E> {
        let receipt: Option<Json<NodeReceipt>> = sqlx::query_scalar(
            "SELECT receipt FROM admin_node_receipts
             WHERE operation_id=$1::uuid AND request_id=$2::uuid AND binding=$3",
        )
        .bind(&request.admin_operation_id)
        .bind(&request.request_id)
        .bind(binding)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(receipt.map(|Json(receipt)| receipt))
    }
}

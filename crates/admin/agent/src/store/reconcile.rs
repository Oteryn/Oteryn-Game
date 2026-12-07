use super::*;
use oteryn_admin_contracts::NodeReceipt;
use serde_json::Value;
use sqlx::types::Json;

#[derive(Clone)]
pub struct PendingResult {
    pub request: Request,
    pub binding: String,
    pub body: Option<Value>,
}

impl PostgresStore {
    pub(super) async fn journal(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<(), E> {
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        let conflict = if request.kind == oteryn_admin_contracts::Kind::Command {
            let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
            let intent = oteryn_admin_contracts::effect_command_digest(request)
                .map_err(|_| E::AdmInvalidParams)?;
            oteryn_gameplay_durability::admin_effects::register_effect_attempt(
                &mut tx,
                &envelope,
                &intent,
                agent,
                i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?,
            )
            .await
            .map_err(attempt_error)?
                == Attempt::ConflictRecorded
        } else {
            false
        };
        let journaled: Option<String> = sqlx::query_scalar(
            "INSERT INTO admin_result_delivery AS d(agent_id,request_id,request,binding)
             VALUES ($1,$2::uuid,$3,$4)
             ON CONFLICT (agent_id,request_id) DO UPDATE SET binding=d.binding
             WHERE d.binding=excluded.binding
               AND d.request=excluded.request
             RETURNING request_id::text",
        )
        .bind(agent)
        .bind(&request.request_id)
        .bind(Json(request))
        .bind(binding)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?;
        journaled.ok_or(E::AdmIdempotencyConflict)?;
        if conflict {
            // Registration may itself create a terminal conflicting attempt.
            // Persist its ledger evidence before making the journal visible.
            let resolution = resolve_attempt(&mut tx, request, agent, owner_epoch, None).await?;
            if !matches!(resolution, StoredEffect::Evidence(proof)
                if matches!(proof.receipt, Some(EffectLedgerReceipt::NoEffect(_))))
            {
                return Err(E::AdmInternal);
            }
        }
        tx.commit().await.map_err(ack_error)?;
        if conflict {
            Err(E::AdmIdempotencyConflict)
        } else {
            Ok(())
        }
    }

    pub(super) async fn due(&self, agent: &str) -> Result<Vec<PendingResult>, E> {
        // Advance the retry time before probing so an unresolved row cannot starve the queue.
        let rows: Vec<(Json<Request>, String, Option<Value>)> = sqlx::query_as(
            "WITH due AS (
                SELECT request_id FROM admin_result_delivery
                WHERE agent_id=$1 AND retry_at<=clock_timestamp()
                ORDER BY retry_at,request_id LIMIT 8 FOR UPDATE SKIP LOCKED
             )
             UPDATE admin_result_delivery d SET retry_at=clock_timestamp()+interval '10 seconds'
             FROM due WHERE d.agent_id=$1 AND d.request_id=due.request_id
             RETURNING d.request,d.binding,d.body",
        )
        .bind(agent)
        .fetch_all(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(rows
            .into_iter()
            .map(|(Json(request), binding, body)| PendingResult {
                request,
                binding,
                body,
            })
            .collect())
    }

    pub(super) async fn save_delivery(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        body: &Value,
    ) -> Result<Value, E> {
        // Never pin a response while the command is still pending. The
        // publication path separately rechecks the owner just before the POST.
        let stored = sqlx::query_scalar(
            "UPDATE admin_result_delivery SET body=COALESCE(body,$3)
             WHERE agent_id=$1 AND request_id=$2::uuid AND request=$4
               AND ($4::jsonb->>'kind' <> 'command' OR game_admin_can_publish_attempt($4,$1,$5))
             RETURNING body",
        )
        .bind(agent)
        .bind(&request.request_id)
        .bind(body)
        .bind(Json(request))
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(stored.unwrap_or_else(|| body.clone()))
    }

    pub(super) async fn acknowledge(&self, agent: &str, request: &Request) -> Result<(), E> {
        sqlx::query("DELETE FROM admin_result_delivery WHERE agent_id=$1 AND request_id=$2::uuid AND request=$3")
            .bind(agent)
            .bind(&request.request_id)
            .bind(Json(request))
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

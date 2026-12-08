use super::*;
use oteryn_admin_contracts::{Kind, NodeReceipt, Operation};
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
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<bool, E> {
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        let attempt = if request.kind == oteryn_admin_contracts::Kind::Command {
            let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
            let intent = oteryn_admin_contracts::effect_command_digest(request)
                .map_err(|_| E::AdmInvalidParams)?;
            Some(
                oteryn_gameplay_durability::admin_effects::register_effect_attempt(
                    &mut tx,
                    &envelope,
                    &intent,
                    agent,
                    i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?,
                )
                .await
                .map_err(attempt_error)?,
            )
        } else {
            None
        };
        let conflict = attempt == Some(Attempt::ConflictRecorded);
        let journaled: Option<String> = sqlx::query_scalar(
            "INSERT INTO admin_result_delivery AS d(agent_id,owner_epoch,request_id,request,binding)
             VALUES ($1,$2,$3::uuid,$4,$5)
             ON CONFLICT (agent_id,request_id) DO UPDATE SET binding=d.binding
             WHERE d.owner_epoch=excluded.owner_epoch AND d.binding=excluded.binding
               AND d.request=excluded.request
             RETURNING request_id::text",
        )
        .bind(agent)
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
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
            Ok(attempt == Some(Attempt::Legacy))
        }
    }

    pub(super) async fn due(
        &self,
        agent: &str,
        epoch: i64,
        now: i64,
    ) -> Result<Option<PendingResult>, E> {
        // Claim one at a time so a pass that runs out of time leaves the other
        // rows ready. Closed rows retain their binding through the late window,
        // including across owner replacement, and are never due for publication.
        let row: Option<(i64, Json<Request>, String, Option<Value>)> = sqlx::query_as(
            "WITH retire AS (
                SELECT request_id FROM admin_result_delivery
                WHERE agent_id=$1 AND ((owner_epoch<$2 AND retry_at <> 'infinity') OR (owner_epoch<=$2 AND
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
        owner_epoch: u64,
        request: &Request,
        body: &Value,
    ) -> Result<DeliverySave, E> {
        // Classify the slot and pin the result under the same row lock.
        // Commands can pin a body only when the attempt is publishable.
        let stored: Option<(bool, bool, Option<Value>)> = sqlx::query_as(
            "WITH delivery AS (
                SELECT request=$4 AND owner_epoch=$5 AS exact, retry_at='infinity' AS closed
                FROM admin_result_delivery WHERE agent_id=$1 AND request_id=$2::uuid
                FOR UPDATE
             ), saved AS (
                UPDATE admin_result_delivery d SET body=CASE
                    WHEN d.body->>'request_id' = $4::jsonb->>'request_id'
                     AND d.body->>'admin_operation_id' = $4::jsonb->>'admin_operation_id'
                    THEN d.body ELSE $3 END,
                    retry_at=GREATEST(d.retry_at,clock_timestamp()+interval '10 seconds')
                FROM delivery
                WHERE d.agent_id=$1 AND d.request_id=$2::uuid AND delivery.exact AND NOT delivery.closed
                  AND ($4::jsonb->>'kind' <> 'command' OR game_admin_can_publish_attempt($4,$1,$5))
                RETURNING d.body
             )
             SELECT delivery.exact,delivery.closed,saved.body FROM delivery LEFT JOIN saved ON true",
        )
        .bind(agent)
        .bind(&request.request_id)
        .bind(body)
        .bind(Json(request))
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        match stored {
            None => Ok(DeliverySave::Absent),
            Some((false, _, _)) => Ok(DeliverySave::Occupied),
            Some((true, true, _)) => Ok(DeliverySave::Closed),
            Some((true, false, Some(body))) => Ok(DeliverySave::Exact(body)),
            Some((true, false, None)) => Ok(DeliverySave::Pending),
        }
    }

    pub(super) async fn close_delivery(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
    ) -> Result<(), E> {
        sqlx::query("UPDATE admin_result_delivery SET retry_at='infinity' WHERE agent_id=$1 AND request_id=$2::uuid AND request=$3 AND owner_epoch=$4")
            .bind(agent)
            .bind(&request.request_id)
            .bind(Json(request))
            .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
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

    pub(crate) async fn rollback_preview(
        pool: &PgPool,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<Option<Value>, E> {
        sqlx::query_scalar(
            "SELECT rollback_preview FROM public.admin_result_delivery
             WHERE agent_id=$1 AND owner_epoch=$2 AND request_id=$3::uuid
               AND request=$4 AND binding=$5 AND retry_at <> 'infinity'
               AND rollback_preview IS NOT NULL",
        )
        .bind(agent)
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
        .bind(&request.request_id)
        .bind(Json(request))
        .bind(binding)
        .fetch_optional(pool)
        .await
        .map_err(ack_error)
    }

    pub(super) async fn disconnect_preview(
        &self,
        agent: &str,
        owner_epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<Option<DisconnectPreviewEvidence>, E> {
        let operation = Operation::CharacterSessionDisconnect;
        if request.kind != Kind::Command
            || !request.dry_run
            || request.operation != operation.name()
            || !operation.supports_version(request.operation_version)
        {
            return Ok(None);
        }
        // Migration 3639 sets token expiry to the decision time plus five
        // minutes. Token validity and consumption do not govern delivery.
        let evidence: Option<(Json<Preview>, String)> = sqlx::query_as(
            r#"SELECT p.preview,
                      to_char((p.expires_at - interval '5 minutes') AT TIME ZONE 'UTC',
                              'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
               FROM game_admin_disconnect_previews p
               JOIN admin_result_delivery d USING (request_id, binding)
               WHERE p.operation_id=$1::uuid AND p.request_id=$2::uuid AND p.binding=$3
                 AND d.request=$4 AND d.agent_id=$5 AND d.owner_epoch=$6"#,
        )
        .bind(&request.admin_operation_id)
        .bind(&request.request_id)
        .bind(binding)
        .bind(Json(request))
        .bind(agent)
        .bind(i64::try_from(owner_epoch).map_err(|_| E::AdmInvalidParams)?)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(
            evidence.map(|(Json(preview), completed_at)| DisconnectPreviewEvidence {
                preview,
                completed_at,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn disconnect_preview_recovery_reads_committed_projection() {
        let source = include_str!("reconcile.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or_default();
        assert!(
            production.contains("FROM game_admin_disconnect_previews"),
            "bodyless disconnect previews cannot be recovered from node receipts alone"
        );
    }
}

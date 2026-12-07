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
        request: &Request,
        binding: &str,
    ) -> Result<(), E> {
        let journaled: Option<String> = sqlx::query_scalar(
            "INSERT INTO admin_result_delivery AS d(agent_id,request_id,request,binding)
             VALUES ($1,$2::uuid,$3,$4)
             ON CONFLICT (agent_id,request_id) DO UPDATE SET binding=d.binding
             WHERE d.binding=excluded.binding
               AND d.request->>'admin_operation_id'=excluded.request->>'admin_operation_id'
             RETURNING request_id::text",
        )
        .bind(agent)
        .bind(&request.request_id)
        .bind(Json(request))
        .bind(binding)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        journaled.map(|_| ()).ok_or(E::AdmIdempotencyConflict)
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
        request_id: &str,
        body: &Value,
    ) -> Result<Value, E> {
        let stored = sqlx::query_scalar(
            "UPDATE admin_result_delivery SET body=COALESCE(body,$3)
             WHERE agent_id=$1 AND request_id=$2::uuid RETURNING body",
        )
        .bind(agent)
        .bind(request_id)
        .bind(body)
        .fetch_optional(&self.pool)
        .await
        .map_err(ack_error)?;
        Ok(stored.unwrap_or_else(|| body.clone()))
    }

    pub(super) async fn acknowledge(&self, agent: &str, request_id: &str) -> Result<(), E> {
        sqlx::query("DELETE FROM admin_result_delivery WHERE agent_id=$1 AND request_id=$2::uuid")
            .bind(agent)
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

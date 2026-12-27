//! The answer to a Platform request to take back an item that was not delivered.
use super::storage::StoreDurabilityError;
use crate::durability::DurabilityRoot;
use crate::durability::db::{begin_semantic_transaction, commit_semantic_transaction};

/// One Platform request to take back the unit of a delivery operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreItemRevocation {
    pub operation_id: [u8; 16],
    pub delivery_operation_id: [u8; 16],
    pub account_id: [u8; 16],
    pub fulfilment_unit_id: String,
    pub binding_digest: String,
    /// The count of the unit that the delivery operation names.
    pub quantity: u16,
}

/// The stored decision; every replay returns the same one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreItemRevocationDecision {
    /// `None`: the item was delivered before and stays with the buyer.
    pub revoked_quantity: Option<u16>,
    pub recovery_generation: String,
    pub decided_at: i64,
}

impl DurabilityRoot {
    /// Close an operation that was not delivered, or record that its item was delivered.
    /// `None`: no generation is active, or the request contradicts a stored decision.
    pub async fn revoke_store_item(
        &self,
        request: StoreItemRevocation,
    ) -> Result<Option<StoreItemRevocationDecision>, StoreDurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let decision: Option<(Option<i32>, String, i64)> = sqlx::query_as(
                        "SELECT revoked,generation,decided FROM game_store_revoke_item(
                             encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
                             $4,decode($5,'hex'),$6)",
                    )
                    .bind(request.operation_id.as_slice())
                    .bind(request.delivery_operation_id.as_slice())
                    .bind(request.account_id.as_slice())
                    .bind(&request.fulfilment_unit_id)
                    .bind(&request.binding_digest)
                    .bind(i32::from(request.quantity))
                    .fetch_optional(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(decision.map(|(revoked, generation, decided_at)| {
                        StoreItemRevocationDecision {
                            revoked_quantity: revoked.and_then(|count| u16::try_from(count).ok()),
                            recovery_generation: generation,
                            decided_at,
                        }
                    })))
                })
            })
            .await?
    }
}

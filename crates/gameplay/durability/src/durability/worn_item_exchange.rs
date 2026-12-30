//! A worn item becomes another one in its slot: the instance stays and its definition changes.
//! One transaction with a receipt for each command, and one audit event.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_equipment::{EquipmentError, assert_current_equipment_in_transaction};
use super::db::begin_type2_transaction;
use super::item_craft::audit;
use super::item_mint_audit::AUDIT_RETENTION_P90D_MS;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use sqlx::Row;

pub const HOMECOMING_READY: &str = "oteryn:item.tibia.i22773";
pub const HOMECOMING_SPENT: &str = "oteryn:item.tibia.i22774";

pub struct WornItemExchange {
    /// Of the player's own session. The same command never exchanges twice.
    pub command: CommandRef,
    pub from: String,
    pub to: String,
    /// The places on the body that both items may take.
    pub slots: Vec<i16>,
    pub source: Option<[u8; 16]>,
    pub content_digest: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WornItemExchanged {
    /// Now, or by an earlier try of this command.
    Exchanged,
    /// The Character does not wear a plain item of this kind.
    NotWorn,
    /// The session, the Channel or the Content is not the current one.
    Refused,
}

impl DurabilityRoot {
    pub async fn exchange_worn_item(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: WornItemExchange,
    ) -> Result<WornItemExchanged, DurabilityError> {
        if request.command.game_session_id() != fence.game_session_id {
            return Ok(WornItemExchanged::Refused);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    match assert_current_equipment_in_transaction(
                        &mut tx,
                        &recovery,
                        &node,
                        &fence,
                        Some(request.command),
                        request.content_digest,
                    )
                    .await
                    {
                        Ok(_) => {}
                        Err(EquipmentError::Rejected(_)) => return Ok(WornItemExchanged::Refused),
                        Err(EquipmentError::Database(error)) => return Err(error.into()),
                        Err(EquipmentError::Durability(error)) => return Err(error),
                    }
                    if let Some(source) = request.source {
                        let exact: bool = sqlx::query_scalar(
                            "SELECT COALESCE((
                                SELECT item_instance_id=encode($1,'hex')::uuid
                                FROM game_worn_item_exchanges
                                WHERE game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric
                            ), EXISTS (
                                SELECT 1 FROM game_character_equipment_slots
                                WHERE character_id=encode($4,'hex')::uuid AND slot=ANY($5)
                                  AND item_instance_id=encode($1,'hex')::uuid
                            ))",
                        )
                        .bind(source.as_slice())
                        .bind(fence.game_session_id.as_bytes().as_slice())
                        .bind(request.command.command_id().get().to_string())
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(&request.slots)
                        .fetch_one(&mut **tx)
                        .await?;
                        if !exact {
                            return Ok(WornItemExchanged::NotWorn);
                        }
                    }
                    let row = sqlx::query(
                        "SELECT outcome,transaction_ref::text AS transaction_ref,\
                                item::text AS item,occurred,game_character_uuid_v7()::text AS event \
                           FROM game_worn_item_exchange(encode($1,'hex')::uuid,$2::text::numeric,\
                                $3::text::numeric,$4::text::numeric,$5,$6,$7)",
                    )
                    .bind(fence.game_session_id.as_bytes().as_slice())
                    .bind(request.command.command_id().get().to_string())
                    .bind(fence.scope_ownership_generation.get().to_string())
                    .bind(fence.connection_generation.get().to_string())
                    .bind(&request.from)
                    .bind(&request.to)
                    .bind(&request.slots)
                    .fetch_one(&mut **tx)
                    .await?;
                    match row.try_get::<i16, _>("outcome")? {
                        1 => {}
                        2 => return Ok(WornItemExchanged::Exchanged),
                        3 => return Ok(WornItemExchanged::NotWorn),
                        4 => return Ok(WornItemExchanged::Refused),
                        _ => return Err(DurabilityError::InvalidStoredState),
                    }
                    let transaction: String = row.try_get("transaction_ref")?;
                    let item: String = row.try_get("item")?;
                    let occurred: i64 = row.try_get("occurred")?;
                    let event: String = row.try_get("event")?;
                    let tuple = tx.tuple();
                    let proof = serde_json::to_vec(&serde_json::json!({
                        "worn_exchange": {"item": item, "from": request.from, "to": request.to},
                        "content_digest": request.content_digest,
                    }))
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let envelope = audit::encode_proof(
                        fence,
                        request.command,
                        proof,
                        &transaction,
                        &event,
                        occurred,
                        tuple.tuple(),
                    )?;
                    sqlx::query("INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state)
                        VALUES($1::uuid,$2::uuid,1,1,2,$3,$4,$5::uuid,$6,$6+$7,$8,sha256($8),1)")
                        .bind(&event)
                        .bind(&transaction)
                        .bind(i64::from(tuple.schema_revision()))
                        .bind(tuple.retention_profile_id())
                        .bind(&item)
                        .bind(occurred)
                        .bind(AUDIT_RETENTION_P90D_MS)
                        .bind(&envelope)
                        .execute(&mut **tx)
                        .await?;
                    tx.commit(deadline).await?;
                    Ok(WornItemExchanged::Exchanged)
                })
            })
            .await
    }
}

//! Read the latest immutable death outcome under the current admitted session fence.
use super::*;
use crate::durability::db::commit_semantic_read;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::player_death_items::audit;
use oteryn_protocol_oteryn::death_protection::{
    DeathItemLoss, FinalBlowKind, MAX_DEATH_ITEM_LOSSES,
};

pub struct LatestCharacterDeath {
    pub receipt: CommittedCharacterDeath,
    pub pvp: Option<bool>,
    pub final_blow: FinalBlowKind,
    pub lost_items: Vec<DeathItemLoss>,
}

impl DurabilityRoot {
    /// The unique (Character, committed revision) index bounds this to one receipt.
    /// Reconnect reads the same occurrence even after pending respawn was consumed.
    pub async fn read_latest_character_death(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        include_item_losses: bool,
    ) -> Result<Option<LatestCharacterDeath>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if super::super::character_progression::assert_session_fence(
                        &mut tx, &fence, &node,
                    )
                    .await?
                    .is_err()
                    {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let occurrence: Option<(String, Option<bool>, i16, bool)> = sqlx::query_as(
                "SELECT d.death_occurrence_id::text, c.pvp, COALESCE(c.final_blow_kind, 0::smallint),
                        p.death_occurrence_id IS NOT NULL
                 FROM game_character_death_receipts d
                 LEFT JOIN game_public_death_classifications c USING (death_occurrence_id)
                 LEFT JOIN game_character_pending_respawns p USING (death_occurrence_id)
                 WHERE d.character_id=encode($1,'hex')::uuid
                 ORDER BY d.committed_character_revision DESC LIMIT 1"
            )
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                    let death = match occurrence {
                        Some((occurrence, pvp, kind, respawn_pending)) => {
                            let occurrence =
                                PlayerDeathOccurrence::from_bytes(uuid_text(&occurrence)?)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                            let kind = u8::try_from(kind)
                                .ok()
                                .and_then(FinalBlowKind::decode)
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            match load_receipt(&mut tx, occurrence)
                                .await?
                                .as_ref()
                                .map(decode_receipt)
                                .transpose()?
                            {
                                Some(receipt) => {
                                    let lost_items = if include_item_losses {
                                        // The receipt creates this respawn in the same transaction.
                                        // Its deletion proves settlement and cannot be undone by
                                        // later changes to the retained inventory.
                                        if respawn_pending {
                                            return Ok(Err(
                                                CharacterProgressionError::RespawnPending,
                                            ));
                                        }
                                        read_lost_items(&mut tx, occurrence).await?
                                    } else {
                                        Vec::new()
                                    };
                                    Some(LatestCharacterDeath {
                                        receipt,
                                        pvp,
                                        final_blow: kind,
                                        lost_items,
                                    })
                                }
                                None => None,
                            }
                        }
                        None => None,
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(death))
                })
            })
            .await?
    }
}

/// The item definition in the audit envelope is the type at settlement. The
/// live instance may have been picked up, split, changed type, or retired.
async fn read_lost_items(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: PlayerDeathOccurrence,
) -> std::result::Result<Vec<DeathItemLoss>, DurabilityError> {
    let envelopes: Vec<Option<Vec<u8>>> = sqlx::query_scalar(
        "SELECT a.envelope FROM game_player_death_item_records r
         LEFT JOIN game_item_audit_outbox a
           ON a.event_id = r.event_id AND a.envelope_sha256 = r.envelope_sha256
         WHERE r.death_occurrence_id = encode($1,'hex')::uuid
         ORDER BY r.item_instance_id LIMIT $2",
    )
    .bind(occurrence.as_bytes().as_slice())
    .bind(i64::try_from(MAX_DEATH_ITEM_LOSSES).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    envelopes
        .into_iter()
        .map(|envelope| {
            let envelope = envelope.ok_or(DurabilityError::InvalidStoredState)?;
            let (_, _, loss) =
                audit::decode(&envelope).map_err(|_| DurabilityError::InvalidStoredState)?;
            if loss.death_occurrence != occurrence.as_bytes().as_slice() {
                return Err(DurabilityError::InvalidStoredState);
            }
            let item = loss.before.ok_or(DurabilityError::InvalidStoredState)?;
            let definition = item.definition.ok_or(DurabilityError::InvalidStoredState)?;
            Ok(DeathItemLoss {
                instance: loss
                    .item_instance
                    .try_into()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                item_type: definition.production_key,
                count: u8::try_from(item.quantity)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                backpack: loss.source_slot == 9,
            })
        })
        .collect()
}

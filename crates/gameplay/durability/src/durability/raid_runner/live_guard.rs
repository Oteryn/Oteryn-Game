//! Independently current read at the physical spawn/publication boundary.
//! A caller that holds the runtime retains the transaction through the live effect.
//! [`DurabilityRoot::prove_raid_effect`] reads the same rows with no guard held; its
//! answer is no ownership token, and the acknowledgement proves every fact again.
use super::{
    ClaustrophobicRaidCue, CommittedRaidAction, CommittedRaidStep, DurabilityError, DurabilityRoot,
    NodeIncarnationProof, begin_semantic_transaction, claustrophobic_cue_pending_in_transaction,
    effects,
};
use crate::foundation::WorldId;
use sqlx::{Postgres, Row, Transaction};

/// Lock the same reset, assignment, firing, run and effect rows as the durable
/// writer before applying a pending announcement/wave to current live owners.
/// False means the identical effect is already acknowledged and must not be
/// published or spawned again. A changed pin, body, generation or lost effect
/// authorizes no live action. Existing lock order is reset -> assignment ->
/// firing -> run -> effect.
pub async fn raid_effect_pending_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    step: &CommittedRaidStep,
    world: WorldId,
    reset_epoch: u64,
    bundle_digest: [u8; 32],
) -> Result<bool, DurabilityError> {
    let id = step.identity;
    if bundle_digest == [0; 32]
        || !matches!(
            step.action,
            CommittedRaidAction::Announcement { .. } | CommittedRaidAction::Wave { .. }
        )
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    if !effects::world_current(tx, id.firing_id).await?
        || !effects::current(tx, node, id.firing_id, id.channel, id.generation).await?
    {
        return Err(DurabilityError::Unavailable);
    }
    let firing = sqlx::query("SELECT uuid_send(world_id) AS world_id,reset_epoch::text,bundle_digest,state FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(id.firing_id.as_slice()).fetch_optional(&mut **tx).await?
        .ok_or(DurabilityError::Unavailable)?;
    if firing.try_get::<Vec<u8>, _>("world_id")?.as_slice() != world.as_bytes().as_slice()
        || firing.try_get::<String, _>("reset_epoch")? != reset_epoch.to_string()
        || firing.try_get::<Vec<u8>, _>("bundle_digest")?.as_slice() != bundle_digest.as_slice()
    {
        return Err(DurabilityError::Unavailable);
    }
    let run = sqlx::query("SELECT owner_generation::text,state FROM game_world_raid_channel_runs WHERE firing_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid FOR UPDATE")
        .bind(id.firing_id.as_slice()).bind(id.channel.as_bytes().as_slice())
        .fetch_optional(&mut **tx).await?.ok_or(DurabilityError::Unavailable)?;
    let owner = id.generation.get().to_string();
    if run.try_get::<String, _>("owner_generation")? != owner {
        return Err(DurabilityError::Unavailable);
    }
    let row = sqlx::query("SELECT *,owner_generation::text AS retained_owner FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND step_ordinal=$3 FOR UPDATE")
        .bind(id.firing_id.as_slice()).bind(id.channel.as_bytes().as_slice())
        .bind(i32::try_from(id.ordinal).map_err(|_| DurabilityError::InvalidStoredState)?)
        .fetch_optional(&mut **tx).await?.ok_or(DurabilityError::Unavailable)?;
    // Numeric owner_generation is decoded explicitly to text. Avoid trusting
    // the proposed body's replay bit; equality concerns the committed action.
    let effect_owner: String = row.try_get("retained_owner")?;
    let stored = effects::decode(tx, id, &row).await?;
    if effect_owner != owner || stored.identity != id || stored.action != step.action {
        return Err(DurabilityError::Unavailable);
    }
    match row.try_get::<i16, _>("state")? {
        2 => Ok(false),
        1 if firing.try_get::<i16, _>("state")? == 1 && run.try_get::<i16, _>("state")? == 1 => {
            Ok(true)
        }
        _ => Err(DurabilityError::Unavailable),
    }
}

/// A raid effect that was still pending when it was read, with no guard held.
/// The acknowledgement proves the owner, the reset and the step again: an effect
/// applied for a lost owner is never settled, and its cleanup removes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenRaidEffect {
    pub raid_key: String,
    /// False only when the world event that opens this raid's portal is over.
    pub portal_permitted: bool,
}

impl DurabilityRoot {
    /// `None`: the identical effect is already acknowledged.
    pub async fn prove_raid_effect(
        &self,
        node: &NodeIncarnationProof,
        step: &CommittedRaidStep,
        world: WorldId,
        reset_epoch: u64,
        bundle_digest: [u8; 32],
    ) -> Result<Option<ProvenRaidEffect>, DurabilityError> {
        let deadline = tokio::time::Instant::now() + crate::durability::db::DB_PASS_DEADLINE;
        let pool = self.retained_receipt_publisher_pool()?;
        let mut reader = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let proof = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_semantic_transaction(&mut reader, deadline).await?;
            if !raid_effect_pending_in_transaction(
                &mut tx,
                node,
                step,
                world,
                reset_epoch,
                bundle_digest,
            )
            .await?
            {
                tx.rollback().await?;
                return Ok(None);
            }
            let raid_key: String = sqlx::query_scalar(
                "SELECT raid_key FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid",
            )
            .bind(step.identity.firing_id.as_slice())
            .fetch_one(&mut *tx)
            .await?;
            let portal_permitted = raid_key != "raid:edron.feroxa"
                || crate::durability::world_event::changes::callbacks::require(
                    &mut tx,
                    world,
                    reset_epoch,
                    "oteryn:quest-callback/grimvale-full-moon-entry",
                )
                .await?;
            tx.rollback().await?;
            Ok(Some(ProvenRaidEffect {
                raid_key,
                portal_permitted,
            }))
        })
        .await;
        proof.unwrap_or_else(|_| {
            reader.close_on_drop();
            Err(DurabilityError::RootPassDeadlineExceeded)
        })
    }

    /// Whether this source cue is still pending under its current owner.
    pub async fn prove_claustrophobic_cue(
        &self,
        node: &NodeIncarnationProof,
        cue: &ClaustrophobicRaidCue,
        world: WorldId,
        reset_epoch: u64,
        bundle_digest: [u8; 32],
    ) -> Result<bool, DurabilityError> {
        let deadline = tokio::time::Instant::now() + crate::durability::db::DB_PASS_DEADLINE;
        let pool = self.retained_receipt_publisher_pool()?;
        let mut reader = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let pending = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_semantic_transaction(&mut reader, deadline).await?;
            let pending = claustrophobic_cue_pending_in_transaction(
                &mut tx,
                node,
                cue,
                world,
                reset_epoch,
                bundle_digest,
            )
            .await?;
            tx.rollback().await?;
            Ok(pending)
        })
        .await;
        pending.unwrap_or_else(|_| {
            reader.close_on_drop();
            Err(DurabilityError::RootPassDeadlineExceeded)
        })
    }
}

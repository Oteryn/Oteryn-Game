//! Personal grants and World progress share the same fenced transaction.
use super::*;

impl Scope {
    pub(super) async fn grant_entry(
        self,
        tx: &mut Transaction<'_, Postgres>,
        character: crate::domain::CharacterId,
    ) -> Result<(), DurabilityError> {
        sqlx::query(
            "INSERT INTO game_world_change_entry_credits(character_id,world_id,change_key,credits)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4)
             ON CONFLICT(character_id,world_id,change_key) DO UPDATE
             SET credits=game_world_change_entry_credits.credits+EXCLUDED.credits",
        )
        .bind(character.as_bytes().as_slice())
        .bind(self.world.as_bytes().as_slice())
        .bind(self.event.key)
        .bind(i64::from(self.event.entry_credits))
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}

use crate::durability::character_last_position::LastPositionCell;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::npc_travel::{PendingArrival, TravelOccurrence};

impl DurabilityRoot {
    /// The movement owner proves the source tile and landing. Only the durable
    /// World owner may exchange a credit for a recoverable arrival.
    pub async fn commit_world_change_entry(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        epoch: u64,
        from: (u16, u16, i8),
        occurrence: TravelOccurrence,
    ) -> Result<Option<PendingArrival>, DurabilityError> {
        let Some(route) = mummy::entry_route(from) else {
            return Ok(None);
        };
        let Some(scope) = Scope::channel(fence.runtime_scope, epoch, mummy_event()) else {
            return Ok(None);
        };
        let (x, y, z) = route.to;
        let destination = LastPositionCell {
            x: x.into(),
            y: y.into(),
            floor: -i16::from(z),
        };
        let arrival = PendingArrival {
            occurrence,
            world_id: scope.world,
            destination,
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                // The day comes first: its read takes the World lock that every later row needs.
                if super::super::super::load(&mut tx,scope.world,epoch).await?.is_none_or(|day| !day.world_counters)
                    || assert_item_only_fence(&mut tx,&fence.item_fence(),&node).await?.is_err()
                    || scope.lock(&mut tx).await?.opened_ms.is_none() {
                    return Ok(None);
                }
                let character = fence.character_id.as_bytes().as_slice();
                let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_arrivals WHERE character_id=encode($1,'hex')::uuid)
                    OR EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
                    .bind(character).fetch_one(&mut *tx).await?;
                if pending {return Ok(None)}
                if sqlx::query("UPDATE game_world_change_entry_credits SET credits=credits-1
                    WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND change_key=$3 AND credits>0")
                    .bind(character).bind(scope.world.as_bytes().as_slice()).bind(scope.event.key).execute(&mut *tx).await?.rows_affected()!=1 {
                    return Ok(None)
                }
                if sqlx::query("INSERT INTO game_world_change_entry_receipts(character_id,occurrence_id)
                    VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
                    .bind(character).bind(occurrence.as_bytes().as_slice()).execute(&mut *tx).await?.rows_affected()!=1 {
                    return Ok(None)
                }
                sqlx::query("INSERT INTO game_character_pending_arrivals(character_id,occurrence_id,world_id,tile_x,tile_y,tile_floor)
                    VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6)")
                    .bind(character).bind(occurrence.as_bytes().as_slice()).bind(scope.world.as_bytes().as_slice())
                    .bind(destination.x).bind(destination.y).bind(destination.floor).execute(&mut *tx).await?;
                commit_semantic_transaction(tx,deadline).await?;
                Ok(Some(arrival))
            })
        }).await
    }
}

//! The map may display a portal only after all of its inputs are live.
//! This read is advisory. The STEP transaction locks and spends them again.
use super::*;
use crate::durability::{
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    db::begin_type2_transaction,
    field_removal::GROUND_FIELDS,
    map_item_mint_audit::map_item_spatial_position,
};

impl crate::durability::DurabilityRoot {
    pub async fn elemental_gate_ready(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: crate::foundation::RuntimeScopeRefV1,
        digest: [u8; 32],
        callback: &Callback,
    ) -> Result<bool, DurabilityError> {
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = scope
        else {
            return Ok(false);
        };
        let Some(gate) = callback.effects.elemental_gate.clone() else {
            return Ok(false);
        };
        let offerings = callback.offerings.clone();
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline| {
            Box::pin(async move {
                let mut tx=begin_type2_transaction(holder,deadline).await?;
                assert_recovery_fence(&mut tx,&recovery).await?;
                let mut ready=true;
                for input in offerings {
                    let Position{x,y,floor}=input.position;
                    let at=map_item_spatial_position(x,y,ground_floor(floor, input.item==gate.field));
                    let present:bool=sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_item_ground_locations g
                         JOIN game_item_instances i USING(world_id,item_instance_id)
                         WHERE g.world_id=encode($1,'hex')::uuid AND g.channel_id=encode($2,'hex')::uuid
                           AND g.spatial_position=$3 AND i.definition_production_key=$4 AND i.lifecycle=1 AND i.quantity=1
                           AND CASE WHEN $5 THEN game_quest_live_field(i) ELSE game_item_loop_drop_ref(g.corpse_ref) END)"
                    ).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
                     .bind(at).bind(&input.item).bind(input.item==gate.field).fetch_one(&mut **tx).await?;
                    ready &= present;
                }
                let Position{x,y,floor}=gate.splash;
                let mut prefix=digest.to_vec();
                let cell=u64::from(x)<<32 | u64::from(y)<<16 | u64::from(floor.unsigned_abs())<<8;
                prefix.extend_from_slice(&cell.to_be_bytes()[..7]);
                let poured:bool=sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_item_fluid_splashes
                     WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
                       AND substring(placement FROM 1 FOR 39)=$3 AND splash_item_id=$4 AND fluid_subtype=$5
                       AND expires_at>clock_timestamp())"
                ).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
                    .bind(prefix).bind(i64::from(GROUND_FIELDS.splash_id)).bind(i16::from(gate.fluid))
                    .fetch_one(&mut **tx).await?;
                tx.commit(deadline).await?;
                Ok(ready && poured)
            })
        }).await
    }
}

pub(super) async fn consume_splash(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: &[u8; 16],
    channel: &[u8; 16],
    digest: &str,
    position: Position,
    subtype: u8,
    allow_decay: bool,
) -> Result<bool, DurabilityError> {
    let Position { x, y, floor } = position;
    // The gate opened on a fresh splash. Its later stages retain the
    // same fluid and custody while the caster waits for PZ access.
    // The splash belongs to the exact current map tile, irrespective
    // of which base entry the player targeted when pouring.
    let tile_key = u64::from(x) << 32 | u64::from(y) << 16 | u64::from(floor.unsigned_abs()) << 8;
    let consumed = sqlx::query(
        "DELETE FROM game_item_fluid_splashes WHERE transaction_id=( \
                     SELECT transaction_id FROM game_item_fluid_splashes \
                     WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid \
                     AND substring(placement FROM 1 FOR 39)=decode($3,'hex') \
                     AND octet_length(placement)=40 AND ($6 OR splash_item_id=$5) AND fluid_subtype=$4 \
                     AND expires_at>clock_timestamp() ORDER BY transaction_id LIMIT 1 FOR UPDATE) \
                     AND expires_at>clock_timestamp()",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(format!("{digest}{:014x}", tile_key >> 8))
    .bind(i16::from(subtype))
    .bind(i64::from(GROUND_FIELDS.splash_id))
    .bind(allow_decay)
    .execute(&mut **tx)
    .await?;
    Ok(consumed.rows_affected() == 1)
}

// Spell fields retain the physical runtime z. MOVE drops retain the Bundle floor.
pub(super) fn ground_floor(floor: i8, spell_field: bool) -> i8 {
    if spell_field { -floor } else { floor }
}

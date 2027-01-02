//! Cake's annual world phase. Existing world/reset owners call these helpers
//! inside their already fenced physical transaction; no new identity registry.
use super::DurabilityError;
use crate::durability::raid_runner::cake::{CAKE_ACTIONS, CakeErrandStep};
use crate::foundation::WorldId;
use sqlx::{Postgres, Transaction};

/// Crystal globalevents_cake_eating_window.lua:29-80. The normal current world
/// cadence settles at most the single current annual eating window. The phase
/// lock serializes concurrent Channel owners, so one layer cannot settle twice.
pub(super) async fn settle_current_world(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<(), DurabilityError> {
    sqlx::query("SELECT game_cake_settle_window(p.world_id,p.event_year,$2::text::numeric) FROM game_cake_phases p WHERE p.world_id=encode($1,'hex')::uuid AND p.stage=2 AND p.window_opened_at IS NOT NULL ORDER BY p.event_year DESC LIMIT 1")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut **tx).await?;
    Ok(())
}

/// Settle the old occurrence BEFORE reset activation advances the active epoch.
/// This retains a completed round's next-save debt when nobody observes the isle.
pub(super) async fn before_reset(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<(), DurabilityError> {
    let epoch: Option<String> = sqlx::query_scalar("SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    if let Some(epoch) = epoch {
        let epoch = epoch
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        settle_current_world(tx, world, epoch).await?;
    }
    Ok(())
}

/// Crystal globalevents_cake_server_save.lua:8-10 and config.lua:456-470.
/// This runs only after the reset owner activates its immutable successor epoch.
pub(super) async fn after_reset(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<(), DurabilityError> {
    let _ = super::raid_runner::cake::phase_one_in_transaction(tx, world, epoch).await?;
    sqlx::query("SELECT game_cake_reset_continuation(encode($1,'hex')::uuid,$2::text::numeric)")
        .bind(world.as_bytes().as_slice())
        .bind(epoch.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

use super::DurabilityRoot;
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_equipment::assert_current_equipment_in_transaction;
use super::db::{
    begin_semantic_transaction, begin_type2_transaction, commit_semantic_transaction,
    lock_admission_relations,
};
use super::item_decay_retire::{CorpseDecayFence, fence_is_live};
use super::item_transfer::{CurrentCharacterItemFence, scope_of};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_owner_commit::SpellLanePermit;
use super::terrain_tool::{MapMutation, TerrainScope, TerrainState};
use crate::foundation::CommandRef;
use oteryn_gameplay_world_change::cake_news::{CakePhase, CakeView};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use serde::Serialize;
use sqlx::Row;

#[derive(Clone, Debug, Serialize)]
pub struct CakeMapSource {
    pub placement: String,
    pub spatial: String,
    pub source_item: u16,
    pub bridge_item: u16,
    pub x: u16,
    pub y: u16,
    pub z: u8,
}
pub struct CakeProjection {
    pub states: Vec<TerrainState>,
    pub restore: bool,
}

#[derive(Clone, Debug)]
pub struct CakeBite {
    pub command: CommandRef,
    pub intent: Vec<u8>,
    pub scope: TerrainScope,
    pub mutation: MapMutation,
    pub floor: u8,
}

fn cake_view(row: &sqlx::postgres::PgRow) -> Result<CakeView, DurabilityError> {
    let count = |name: &str| {
        u16::try_from(row.try_get::<i16, _>(name)?).map_err(|_| DurabilityError::InvalidStoredState)
    };
    let phase = match row.try_get::<Option<i16>, _>("stage")? {
        None => None,
        Some(stage) => {
            let layer = u8::try_from(row.try_get::<i16, _>("layer")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            Some(CakePhase {
                // The third stage starts once the last layer is gone.
                eaten: if stage == 3 {
                    layer
                } else {
                    layer.saturating_sub(1)
                },
                window: row
                    .try_get::<String, _>("opened")?
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                eating: row.try_get("eating")?,
                bites: count("layer_progress")?,
                bonus: row.try_get("bonus")?,
                ended: row.try_get("event_end_cleaned_up")?,
            })
        }
    };
    Ok(CakeView {
        year: row.try_get("event_year")?,
        open: row.try_get("open")?,
        substances: count("substances")?,
        golems: count("golems")?,
        phase,
    })
}

async fn latest_year(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<Option<i32>, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT event_year FROM game_cake_world_progress WHERE world_id=encode($1,'hex')::uuid ORDER BY event_year DESC LIMIT 1")
       .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?)
}

async fn read_cake_bite_receipt(
    tx: &mut sqlx::PgConnection,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<Option<(bool, sqlx::postgres::PgRow)>, DurabilityError> {
    super::db::read_command_receipt(
        tx,
        "SELECT uuid_send(character_id) AS character, uuid_send(world_id) AS world, intent,
                placement, before_revision, source_item,
                original_fence::text[] AS original_fence, uuid_send(original_channel_id) AS original_channel
         FROM game_cake_bite_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        command,
        fence.character_id,
    )
    .await
    .map_err(super::command_replay::receipt_read_error)
}

fn cake_receipt_matches(
    matches_character: bool,
    row: &sqlx::postgres::PgRow,
    fence: &CurrentCharacterItemFence,
    intent: &[u8],
) -> Result<bool, DurabilityError> {
    let Ok((world, channel)) = scope_of(fence) else {
        return Ok(false);
    };
    let original: Option<Vec<String>> = row.try_get("original_fence")?;
    Ok(matches_character
        && row.try_get::<Vec<u8>, _>("world")? == world.as_bytes()
        && row.try_get::<Vec<u8>, _>("intent")? == intent
        && match original {
            Some(generations) => {
                generations
                    == [
                        fence.connection_generation.get().to_string(),
                        fence.character_lease_generation.to_string(),
                        fence.scope_ownership_generation.get().to_string(),
                    ]
                    && row
                        .try_get::<Option<Vec<u8>>, _>("original_channel")?
                        .as_deref()
                        == Some(channel.as_bytes())
            }
            None => false,
        })
}

fn cake_bite_matches(
    matches_character: bool,
    receipt: &sqlx::postgres::PgRow,
    fence: &CurrentCharacterItemFence,
    request: &CakeBite,
) -> Result<bool, DurabilityError> {
    Ok(
        cake_receipt_matches(matches_character, receipt, fence, &request.intent)?
            && receipt.try_get::<Vec<u8>, _>("placement")? == request.mutation.placement
            && receipt.try_get::<i64, _>("before_revision")? == request.mutation.expected_revision
            && u32::try_from(receipt.try_get::<i16, _>("source_item")?).ok()
                == Some(request.mutation.before),
    )
}

impl DurabilityRoot {
    /// Fixed native source, world contribution and existing map CAS share one
    /// current Character/Channel Type2 transaction. A refused CAS rolls all back.
    #[allow(clippy::too_many_arguments)]
    pub async fn bite_world_cake(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: CakeBite,
    ) -> Result<(UseDisposition, Option<CakeWorldBonus>), DurabilityError> {
        if request.command.game_session_id() != fence.game_session_id
            || request.intent.is_empty()
            || request.intent.len() > 529
            || !CAKE_ACTIONS
                .bite
                .map(u32::from)
                .contains(&request.mutation.before)
            || request.mutation.after != 0
            || !request.mutation.decay.is_empty()
            || request.mutation.placement.len() != 40
        {
            return Ok((UseDisposition::Rejected, None));
        }
        let (world, channel) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut permit = permit;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut permit, move|holder,deadline,permit|Box::pin(async move {
            let mut tx=begin_type2_transaction(holder,deadline).await?;
            if let Some((matches_character, receipt)) = read_cake_bite_receipt(&mut tx, fence, request.command).await? {
                if !cake_bite_matches(matches_character, &receipt, &fence, &request).map_err(super::command_replay::receipt_read_error)?
                {
                    return Ok((UseDisposition::StaleState, None));
                }
                let bonus = active_world_bonus_in_transaction(&mut tx, world).await.map_err(super::command_replay::receipt_read_error)?;
                super::command_replay::finish_receipt_read(tx.into_inner(), deadline).await?;
                return Ok((UseDisposition::Committed, bonus));
            }
            permit.check_scope(fence.runtime_scope)?;
            if assert_current_equipment_in_transaction(&mut tx,&recovery,&node,&fence,Some(request.command),request.scope.content_generation).await.is_err(){
                return Ok((UseDisposition::StaleState, None))
            }
            let current:bool=sqlx::query_scalar("SELECT game_world_reset_map_epoch_current(encode($1,'hex')::uuid,$2::text::numeric) AND EXISTS(SELECT 1 FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid AND a.reset_epoch=$2::text::numeric AND e.target_digest=$3)")
                .bind(world.as_bytes().as_slice()).bind(request.scope.reset_epoch.to_string()).bind(&request.mutation.placement[..32]).fetch_one(&mut **tx).await?;
            if !current{return Ok((UseDisposition::StaleState, None))}
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:cake-command:'||encode($1,'hex')||':'||$2,0))")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string()).execute(&mut **tx).await?;
            if let Some((matches_character, receipt)) = read_cake_bite_receipt(&mut tx, fence, request.command).await? {
                if !cake_bite_matches(matches_character, &receipt, &fence, &request).map_err(super::command_replay::receipt_read_error)? {
                    return Ok((UseDisposition::StaleState, None));
                }
                let bonus = active_world_bonus_in_transaction(&mut tx, world).await.map_err(super::command_replay::receipt_read_error)?;
                super::command_replay::finish_receipt_read(tx.into_inner(), deadline).await?;
                return Ok((UseDisposition::Committed, bonus));
            }
            let year=latest_year(&mut tx,world).await?;
            let Some(year)=year else{return Ok((UseDisposition::NotPossible, None))};
            let prepared:String=sqlx::query_scalar("SELECT game_cake_bite_prepare(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4::text::numeric,encode($5,'hex')::uuid,$6,$7,$8,$9,$10)")
                .bind(world.as_bytes().as_slice()).bind(year).bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string())
                .bind(fence.character_id.as_bytes().as_slice()).bind(&request.mutation.placement).bind(request.mutation.expected_revision)
                .bind(i32::try_from(request.mutation.before).map_err(|_|DurabilityError::InvalidStoredState)?).bind(i16::from(request.floor)).bind(&request.intent)
                .fetch_one(&mut **tx).await?;
            if prepared=="replay" {
                let Some((matches_character, receipt)) = read_cake_bite_receipt(&mut tx, fence, request.command).await? else {
                    return Err(DurabilityError::Unavailable);
                };
                if !cake_bite_matches(matches_character, &receipt, &fence, &request).map_err(super::command_replay::receipt_read_error)? {
                    return Ok((UseDisposition::StaleState, None));
                }
                let bonus = active_world_bonus_in_transaction(&mut tx, world).await.map_err(super::command_replay::receipt_read_error)?;
                super::command_replay::finish_receipt_read(tx.into_inner(), deadline).await?;
                return Ok((UseDisposition::Committed, bonus));
            }
            if prepared!="prepared" {
                // Opening a window precedes donor eligibility checks and is
                // intentionally retained even for an ineligible first bite.
                let bonus = active_world_bonus_in_transaction(&mut tx, world).await?;
                tx.commit(deadline).await?;
                let disposition = match prepared.as_str() {
                    "stale" => UseDisposition::StaleState,
                    "exhausted" => UseDisposition::Exhausted,
                    _ => UseDisposition::NotPossible,
                };
                return Ok((disposition, bonus));

            }
            if !super::terrain_tool::apply_map_in_transaction(&mut tx,fence,request.command,&request.intent,&request.scope,&request.mutation).await?{
                return Ok((UseDisposition::StaleState, None))
            }
            sqlx::query("UPDATE game_terrain_tool_transforms SET cake_event_year=$5,cake_source_item=$6 WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND placement=$3 AND reset_epoch=$4")
                .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(request.mutation.placement).bind(request.scope.reset_epoch).bind(year)
                .bind(i32::try_from(request.mutation.before).map_err(|_|DurabilityError::InvalidStoredState)?).execute(&mut **tx).await?;
            let bonus = active_world_bonus_in_transaction(&mut tx, world).await?;
            tx.commit(deadline).await?;
            Ok((UseDisposition::Committed, bonus))
        })).await
    }

    /// Recover the shared world phase into the already owned fixed-map rows of
    /// one exact current Channel. Another Channel gets no mutation authority.
    #[allow(clippy::too_many_arguments)]
    pub async fn project_world_cake(
        &self,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        bundle: [u8; 32],
        scope: TerrainScope,
        sources: Vec<CakeMapSource>,
    ) -> Result<CakeProjection, DurabilityError> {
        if sources.len() > 8192 {
            return Err(DurabilityError::InvalidStoredState);
        }
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Err(DurabilityError::Unavailable);
        };
        let sources =
            serde_json::to_value(sources).map_err(|_| DurabilityError::InvalidStoredState)?;
        // Without an event year there is nothing to settle, project or return.
        let year = self
            .run_unfenced_look(move |tx| Box::pin(latest_year(tx, world_id)))
            .await?;
        if year.is_none() {
            return Ok(CakeProjection {
                states: Vec::new(),
                restore: false,
            });
        }
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move|holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            lock_admission_relations(&mut tx).await?;
            if !fence_is_live(&mut tx,&fence,&node).await?{return Err(DurabilityError::Unavailable)}
            let ready:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g USING(scope_key) WHERE a.world_id=encode($1,'hex')::uuid AND a.channel_id=encode($2,'hex')::uuid AND a.scope_kind=1 AND a.state=1 AND a.ownership_generation=$3::text::numeric AND g.ready AND g.ownership_generation=a.ownership_generation)")
                .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string()).fetch_one(&mut *tx).await?;
            if !ready{return Err(DurabilityError::Unavailable)}
            let Some(year)=latest_year(&mut tx,world_id).await? else{commit_semantic_transaction(tx,deadline).await?;return Ok(CakeProjection {states:Vec::new(), restore:false})};
            settle_current_world(&mut tx, world_id, u64::try_from(scope.reset_epoch).map_err(|_| DurabilityError::InvalidStoredState)?).await?;
            sqlx::query("SELECT game_cake_reset_continuation(encode($1,'hex')::uuid,$2::text::numeric)")
                .bind(world_id.as_bytes().as_slice()).bind(scope.reset_epoch.to_string()).execute(&mut *tx).await?;
            let projected:bool=sqlx::query_scalar("SELECT game_cake_project_channel(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6,$7,$8)")
                .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).bind(bundle.as_slice()).bind(&scope.map_revision)
                .bind(scope.content_generation.as_slice()).bind(scope.reset_epoch).bind(year).bind(sources).fetch_one(&mut *tx).await?;
            if !projected{return Err(DurabilityError::InvalidStoredState)}
            let rows=sqlx::query("SELECT placement,object_revision,state_item_id FROM game_terrain_tool_transforms WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND reset_epoch=$3 AND map_revision=$4 AND content_generation=$5 AND cake_event_year=$6 ORDER BY placement LIMIT 8193")
                .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).bind(scope.reset_epoch).bind(scope.map_revision).bind(scope.content_generation.as_slice()).bind(year).fetch_all(&mut *tx).await?;
            if rows.len()>8192{return Err(DurabilityError::InvalidStoredState)}
            let result=rows.into_iter().map(|row|Ok(TerrainState{placement:row.try_get("placement")?,revision:row.try_get("object_revision")?,item:u32::try_from(row.try_get::<i64,_>("state_item_id")?).map_err(|_|DurabilityError::InvalidStoredState)?})).collect::<Result<Vec<_>,DurabilityError>>()?;
            let restore: bool = sqlx::query_scalar("SELECT coalesce((SELECT event_end_cleaned_up FROM game_cake_phases WHERE world_id=encode($1,'hex')::uuid AND event_year=$2),false)")
                .bind(world_id.as_bytes().as_slice()).bind(year).fetch_one(&mut *tx).await?;
            commit_semantic_transaction(tx,deadline).await?;Ok(CakeProjection {states:result,restore})
        })).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CakeWorldBonus {
    pub remaining_ms: u64,
}
pub(super) async fn world_bonus_at_kill_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    died_at_unix_ms: u64,
) -> Result<bool, DurabilityError> {
    let Ok(death_ms) = i64::try_from(died_at_unix_ms) else {
        return Err(DurabilityError::InvalidStoredState);
    };
    // Zero means the source could not capture wall time.
    if death_ms == 0 {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM game_cake_phases
             WHERE world_id=encode($1,'hex')::uuid
               AND bonus_activated_at<=to_timestamp($2::bigint::double precision / 1000)
               AND to_timestamp($2::bigint::double precision / 1000)<bonus_until
         )",
    )
    .bind(world.as_bytes().as_slice())
    .bind(death_ms)
    .fetch_one(&mut **tx)
    .await?)
}

async fn active_world_bonus_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<Option<CakeWorldBonus>, DurabilityError> {
    let remaining: Option<i64> = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM (bonus_until-statement_timestamp()))*1000)::bigint
         FROM game_cake_phases WHERE world_id=encode($1,'hex')::uuid
         AND bonus_activated_at<=statement_timestamp() AND statement_timestamp()<bonus_until
         ORDER BY event_year DESC LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(remaining) = remaining.filter(|ms| *ms > 0) else {
        return Ok(None);
    };
    let remaining_ms = u64::try_from(remaining).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(Some(CakeWorldBonus { remaining_ms }))
}

impl DurabilityRoot {
    /// NPC spawning reads the latest annual occurrence, including the period
    /// after the seasonal catalogue key ends. Only the reset owner changes it.
    pub async fn cake_brutus_present(&self, world: WorldId) -> Result<bool, DurabilityError> {
        self.run_unfenced_look(move |tx|Box::pin(async move {
            let present:bool=sqlx::query_scalar("SELECT coalesce((SELECT p.brutus_present FROM game_cake_world_progress w LEFT JOIN game_cake_phases p USING(world_id,event_year) WHERE w.world_id=encode($1,'hex')::uuid ORDER BY w.event_year DESC LIMIT 1),false)")
                .bind(world.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
            Ok(present)
        })).await
    }
    /// Expiry uses the same database clock that opens the seven-day bonus. The
    /// caller installs the remaining duration on the normal condition clock.
    pub async fn cake_world_bonus(
        &self,
        world: WorldId,
    ) -> Result<Option<CakeWorldBonus>, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let bonus = active_world_bonus_in_transaction(tx, world).await?;
                Ok(bonus)
            })
        })
        .await
    }
}

impl DurabilityRoot {
    pub async fn world_cake_receipt_exists(
        &self,
        command: CommandRef,
        deadline: tokio::time::Instant,
    ) -> Result<bool, DurabilityError> {
        self.retained_receipt_exists(
            "SELECT EXISTS(SELECT 1 FROM game_cake_bite_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            command,
            deadline,
        ).await
    }

    /// Only the committed movement dispatcher supplies this source-qualified step.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_cake_errand_step(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: super::character_progression::CurrentCharacterGameplayFence,
        actor: [u8; 16],
        movement_revision: u64,
        epoch: u64,
        position: crate::foundation::MovementLocalPosition,
        source: u16,
    ) -> Result<CakeErrandStep, DurabilityError> {
        let item_fence = fence.item_fence();
        permit.check_scope(item_fence.runtime_scope)?;
        let isle = (CAKE_ACTIONS.isle[0]..=CAKE_ACTIONS.isle[1]).contains(&source);
        if !isle && source != CAKE_ACTIONS.machine {
            return Err(DurabilityError::InvalidStoredState);
        }
        let (world, _) = scope_of(&item_fence).map_err(|_| DurabilityError::InvalidStoredState)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let position: Vec<_> = position
            .x
            .to_be_bytes()
            .into_iter()
            .chain(position.y.to_be_bytes())
            .chain(i32::from(position.floor).to_be_bytes())
            .collect();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if super::character_progression::assert_gameplay_fence(&mut tx, &fence, &node).await?.is_err() {
                return Err(DurabilityError::Unavailable);
            }
            let event = [actor.as_slice(), &movement_revision.to_be_bytes(), &epoch.to_be_bytes()].concat();
            let (outcome, was_armed, over): (String, bool, bool) = if let Some(year) = latest_year(&mut tx, world).await? {
                let was_armed = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_cake_errands WHERE world_id=encode($1,'hex')::uuid AND event_year=$2 AND character_id=encode($3,'hex')::uuid AND armed)")
                    .bind(world.as_bytes().as_slice()).bind(year).bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&mut *tx).await?;
                // The reset after the event takes the bridge away and leaves the stage.
                let over = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_cake_phases WHERE world_id=encode($1,'hex')::uuid AND event_year=$2 AND event_end_cleaned_up)")
                    .bind(world.as_bytes().as_slice()).bind(year)
                    .fetch_one(&mut *tx).await?;
                let outcome = sqlx::query_scalar("SELECT game_cake_errand_step(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,$6::text::numeric,$7,$8)")
                    .bind(world.as_bytes().as_slice()).bind(year).bind(fence.character_id.as_bytes().as_slice())
                    .bind(actor.as_slice()).bind(movement_revision.to_string()).bind(epoch.to_string())
                    .bind(position).bind(i32::from(source)).fetch_one(&mut *tx).await?;
                (outcome, was_armed, over)
            } else {
                ("inactive".into(), false, false)
            };
            // Crystal movements_cake_base_isle.lua:11-13 grants before it looks at the stage.
            if isle && let Some(achievement) = CAKE_ACTIONS.isle_achievement {
                super::account_achievement::grant_missing(
                    &mut tx,
                    fence.character_id,
                    &[achievement],
                    "oteryn:cake-isle-entry",
                    &event,
                )
                .await?;
            }
            // Crystal movements_cake_base_isle.lua:15-23 grants on stage-three
            // Cake Base entry, even when the Brutus errand is armed or complete.
            if isle && matches!(outcome.as_str(), "armed" | "complete") {
                super::account_achievement::grant_missing(
                    &mut tx,
                    fence.character_id,
                    &[CAKE_ACTIONS.achievement],
                    "oteryn:cake-isle",
                    &event,
                )
                .await?;
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(if over {
                CakeErrandStep::Quiet
            } else {
                CakeErrandStep::of(&outcome, was_armed)
            })
        })).await
    }
}

impl DurabilityRoot {
    /// The newest event year of the World, for its news.
    pub async fn read_cake_view(
        &self,
        world: WorldId,
    ) -> Result<Option<CakeView>, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let row = sqlx::query(
                    "SELECT w.event_year,w.substances,w.golems,p.stage,p.layer,
                            p.window_generation::text AS opened,
                            p.window_opened_at IS NOT NULL AS eating,p.layer_progress,
                            p.bonus_activated_at IS NOT NULL AS bonus,p.event_end_cleaned_up,
                            EXISTS(SELECT 1 FROM game_world_reset_active a
                              JOIN game_world_event_epochs e USING(world_id,reset_epoch)
                              WHERE a.world_id=w.world_id
                                AND 'piece_of_cake'=ANY(e.seasonal_event_keys)) AS open
                     FROM game_cake_world_progress w LEFT JOIN game_cake_phases p
                       ON p.world_id=w.world_id AND p.event_year=w.event_year
                     WHERE w.world_id=encode($1,'hex')::uuid
                     ORDER BY w.event_year DESC LIMIT 1",
                )
                .bind(world.as_bytes().as_slice())
                .fetch_optional(&mut **tx)
                .await?;
                row.as_ref().map(cake_view).transpose()
            })
        })
        .await
    }

    pub async fn current_cake_year(&self, world: WorldId) -> Result<Option<i32>, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let year = latest_year(tx, world).await?;
                Ok(year)
            })
        })
        .await
    }
}

//! Shared World credit joins the ordinary carried-craft and terrain transaction.
use super::*;
use crate::durability::account_achievement::EARNED_AWARDS;
use oteryn_gameplay_world_change::phase;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/thornfire-craft.json"),
    refill: Key,
    extinguish: Key,
    release: Key,
    live_item: Key,
    decay_item: Key,
    decay_ms: u32,
);

pub(super) const DECAY_ITEM: &str = PROFILE.decay_item;
pub(super) const DECAY_MS: u32 = PROFILE.decay_ms;
pub(super) const REFILL: &str = PROFILE.refill;
pub(super) const EXTINGUISH: &str = PROFILE.extinguish;
pub(super) const RELEASE: &str = PROFILE.release;

pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ItemCraftRequest,
    material: u16,
    native: &NativeGameplayState,
) -> Result<Option<CookingConversion>, DurabilityError> {
    let Some(gathering) = request.gathering.as_ref() else {
        return Ok(None);
    };
    let mutation = &gathering.mutation;
    let (world, _) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
    let epoch = u64::try_from(gathering.scope.reset_epoch)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let Some((position, appearance)) = phase::placement(&mutation.placement, mutation.before)
    else {
        return Ok(None);
    };
    if mutation.tool != request.source
        || request.tool.is_some()
        || request.ingredient.is_some()
        || gathering.scope.content_generation != native.source_digest()
        || gathering
            .scope
            .map_revision
            .strip_prefix("sha256:")
            .is_none_or(|digest| {
                digest
                    != mutation.placement[..32]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
            })
        || !phase::membership().is_some_and(|data| data.station(position, appearance))
        || !mutation.decay.is_empty()
    {
        return Ok(None);
    }
    let Some(day) = super::super::world_event::changes::load(tx, world, epoch).await? else {
        return Ok(None);
    };
    let Some(output) = phase::station_output(day.thornfire_stage, material, appearance) else {
        return Ok(None);
    };
    let Some(outputs) = gathering_outputs(native, Some(output)) else {
        return Ok(None);
    };
    if gathering.attempt.yield_item != Some(output)
        || !gathering.attempt.consumes_bait
        || gathering.attempt.after != (appearance == phase::BOG).then_some(appearance)
        || mutation.after != gathering.attempt.after.map_or(0, u32::from)
    {
        return Ok(None);
    }
    let recipe = if appearance == phase::BOG {
        REFILL
    } else {
        let live: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules p WHERE p.item_instance_id=encode($1,'hex')::uuid AND p.definition_production_key=$3 AND p.content_digest=$2 AND p.expires_at_unix_ms>floor(extract(epoch FROM clock_timestamp())*1000)::bigint AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts r WHERE r.item_instance_id=p.item_instance_id))")
            .bind(request.source.as_slice()).bind(native.source_digest().as_slice()).bind(PROFILE.live_item).fetch_one(&mut ***tx).await?;
        if !live {
            return Ok(None);
        }
        let draw = reward_bag_draw(
            *request.command.game_session_id().as_bytes(),
            request.command.command_id().get(),
            request.source,
        );
        if (u128::from(draw) * 10) >> 64 == 0 {
            RELEASE
        } else {
            EXTINGUISH
        }
    };
    Ok(Some(CookingConversion {
        recipe: recipe.into(),
        outputs,
    }))
}

pub(super) async fn record_extinction(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    gathering: &GatheringCraft,
    occurred: i64,
    release: bool,
    event: &str,
) -> Result<(), DurabilityError> {
    let (world, channel) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
    let epoch = u64::try_from(gathering.scope.reset_epoch)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let save: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM activated_at)*1000)::bigint FROM game_world_reset_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut ***tx).await?;
    if let Some(delay) = phase::reignition_delay(save, occurred) {
        sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=$1,decay_states=ARRAY[$2]::bigint[],decay_delays=ARRAY[$3]::bigint[] WHERE world_id=encode($4,'hex')::uuid AND channel_id=encode($5,'hex')::uuid AND placement=$6 AND reset_epoch=$7::text::numeric")
            .bind(occurred + delay).bind(i64::from(gathering.mutation.before)).bind(delay)
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .bind(&gathering.mutation.placement).bind(epoch.to_string()).execute(&mut ***tx).await?;
    }
    super::super::world_event::changes::counters::record_extinction(tx, world, epoch).await?;
    let progress: i64 = sqlx::query_scalar(
        "INSERT INTO game_character_achievement_progress AS p (character_id,achievement_key,progress)
         VALUES (encode($1,'hex')::uuid,'oteryn:achievement/firefighter',1)
         ON CONFLICT(character_id,achievement_key) DO UPDATE SET progress=LEAST(p.progress+1,$2)
         RETURNING progress",
    )
    .bind(fence.character_id.as_bytes().as_slice()).bind(i64::from(phase::FIREFIGHTER_GOAL))
    .fetch_one(&mut ***tx).await?;
    if release && progress >= i64::from(phase::FIREFIGHTER_GOAL) {
        super::super::account_achievement::grant_missing(
            tx,
            fence.character_id,
            &[EARNED_AWARDS.thornfire],
            "thornfire_extinguish",
            &super::super::item_mint::uuid_text(event)?,
        )
        .await?;
    }
    Ok(())
}

impl DurabilityRoot {
    /// An acknowledged craft and a valid retry resolve the same release on the same owner.
    pub async fn thornfire_release(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        intent: Vec<u8>,
        epoch: u64,
    ) -> Result<Option<[u8; 16]>, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let (world, channel) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            super::super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
            let event: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(c.event_id) FROM game_item_craft_records c
                 JOIN game_terrain_tool_receipts r USING(game_session_id,command_id)
                 JOIN game_world_reset_active a ON a.world_id=r.world_id AND a.reset_epoch=r.reset_epoch
                 WHERE c.game_session_id=encode($1,'hex')::uuid AND c.command_id=$2::text::numeric
                   AND c.character_id=encode($3,'hex')::uuid AND c.intent=$4 AND c.recipe=$5
                   AND r.world_id=encode($6,'hex')::uuid AND r.channel_id=encode($7,'hex')::uuid
                   AND r.reset_epoch=$8::text::numeric AND c.outputs->0->>'scope_generation'=$9",
            ).bind(command.game_session_id().as_bytes().as_slice())
             .bind(command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice())
             .bind(intent).bind(RELEASE).bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
             .bind(epoch.to_string()).bind(fence.scope_ownership_generation.get().to_string())
             .fetch_optional(&mut **tx).await?;
            tx.commit_read(deadline).await?;
            event.map(|bytes| bytes.try_into().map_err(|_| DurabilityError::InvalidStoredState)).transpose()
        })).await
    }
}

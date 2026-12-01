//! Atomic reward claim for plain USE of an adjacent creature corpse.
use super::*;
use crate::foundation::MovementLocalPosition;

pub struct CorpseUseSource<'a> {
    pub item: [u8; 16],
    pub definition: &'a TypedDefinitionRef,
    pub creature: &'a str,
    pub actor_position: MovementLocalPosition,
}

pub fn corpse_use_receipt_binding(
    request: &RewardClaimMintRequest,
    character: CharacterId,
) -> Result<[u8; 33]> {
    intent_binding(request, character)
}

impl DurabilityRoot {
    pub async fn reconcile_corpse_use_reward(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        command: CommandRef,
        binding: [u8; 33],
    ) -> Result<Option<CommittedRewardClaimMint>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimMintError::AuthorityRejected)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_cause(&mut tx, command).await?;
                    let receipt = if let Some(row) = load_receipt(&mut tx, command).await? {
                        if row.try_get::<Vec<u8>, _>("intent_binding")? != binding {
                            return Ok(Err(RewardClaimMintError::ConflictingCause));
                        }
                        Some(decode_receipt(&row)?)
                    } else {
                        None
                    };
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(receipt))
                })
            })
            .await?
    }

    pub async fn read_plain_corpse_use_source(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> std::result::Result<Option<(TypedDefinitionRef, MovementLocalPosition)>, DurabilityError>
    {
        let Ok((world, channel)) = scope_of(&fence) else {
            return Ok(None);
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let row: Option<(String, String, String, Vec<u8>)> = sqlx::query_as(
                "SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,g.spatial_position
                 FROM game_item_instances i JOIN game_item_ground_locations g USING (item_instance_id,world_id)
                 WHERE i.item_instance_id=encode($1,'hex')::uuid
                   AND i.world_id=encode($2,'hex')::uuid AND g.channel_id=encode($3,'hex')::uuid
                   AND g.runtime_scope_ownership_generation=$4::text::numeric
                   AND game_item_plain_corpse_source(i.item_instance_id)",
            ).bind(item.as_slice()).bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
                .bind(fence.scope_ownership_generation.get().to_string()).fetch_optional(&mut *tx).await?;
            super::super::db::commit_semantic_read(tx, deadline).await?;
            row.map(|(family, production_key, revision_ref, spatial)| {
                let cell = super::super::spell_items_abi::decode_ground_cell(&spatial)
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                // Corpses may carry either signed bundle floors or native depth.
                let floor = i16::try_from(cell.z).ok().and_then(i16::checked_abs)
                    .ok_or(DurabilityError::InvalidStoredState)?;
                Ok((TypedDefinitionRef { family, production_key, revision_ref },
                    MovementLocalPosition { x: cell.x, y: cell.y, floor }))
            }).transpose()
        })).await
    }

    pub async fn claim_corpse_use_reward(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        source: CorpseUseSource<'_>,
        request: RewardClaimMintRequest,
        weights: &dyn super::super::item_transfer::ItemWeightLookup,
    ) -> Result<RewardClaimMintOutcome> {
        validate_request(&request)?;
        if !contents::weight_pin_matches(&request, weights)
            || request.claim.family != "RewardClaim"
            || request.quantity != 1
            || !request.contents.is_empty()
            || !request.additional_items.is_empty()
            || request.achievement.is_some()
            || request.quest_transition.is_some()
        {
            return Err(RewardClaimMintError::InvalidInput);
        }
        let binding = intent_binding(&request, fence.character_id)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimMintError::AuthorityRejected)?;
        let node = node.clone();
        let definition = source.definition.clone();
        let creature = source.creature.to_owned();
        let mut context = weights;
        self.try_issue_semantic_pass()?.run_with_context(&mut context, move |holder, deadline, weights| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            lock_cause(&mut tx, request.command).await?;
            let (world, channel) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
            if let Some(row) = load_receipt(&mut tx, request.command).await? {
                if row.try_get::<Vec<u8>,_>("intent_binding")? != binding {
                    return Ok(Err(RewardClaimMintError::ConflictingCause));
                }
                let committed = decode_receipt(&row)?;
                tx.commit(deadline).await?;
                return Ok(Ok(RewardClaimMintOutcome::AlreadyCommitted(committed)));
            }
            if load_reservation(&mut tx, request.command).await?.is_some() {
                return Ok(Err(RewardClaimMintError::ConflictingCause));
            }
            let position: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT g.spatial_position FROM game_item_instances i
                 JOIN game_item_ground_locations g USING (item_instance_id,world_id)
                 JOIN game_corpse_source_races r USING (item_instance_id)
                 WHERE i.item_instance_id=encode($1,'hex')::uuid
                   AND i.world_id=encode($2,'hex')::uuid AND g.channel_id=encode($3,'hex')::uuid
                   AND g.runtime_scope_ownership_generation=$4::text::numeric
                   AND i.lifecycle=1 AND i.quantity=1 AND octet_length(g.corpse_ref)>0
                   AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=($5,$6,$7)
                   AND r.race_key=$8 AND r.mint_transaction_id=i.minted_transaction_id
                   AND COALESCE(game_corpse_retirement_deadline(i.item_instance_id),
                       9223372036854775807) > floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                   AND NOT EXISTS (
                       SELECT 1 FROM game_spell_field_temporal_schedules t
                       WHERE t.item_instance_id=i.item_instance_id AND t.source_ordinal=0
                         AND t.source_stage=1 AND t.target_production_key IS NOT NULL
                         AND t.expires_at_unix_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                   )
                 FOR UPDATE OF i,g"
            )
            .bind(source.item.as_slice())
            .bind(world.as_bytes().as_slice())
            .bind(channel.as_bytes().as_slice())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(&definition.family)
            .bind(&definition.production_key)
            .bind(&definition.revision_ref)
            .bind(&creature)
            .fetch_optional(&mut **tx).await?;
            let Some(position) = position else {
                return Ok(Err(RewardClaimMintError::AuthorityRejected));
            };
            let cell = super::super::spell_items_abi::decode_ground_cell(&position)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let actor = source.actor_position;
            if actor.x.abs_diff(cell.x) > 1
                || actor.y.abs_diff(cell.y) > 1
                || Some(i32::from(actor.floor)) != cell.z.checked_abs()
            {
                return Ok(Err(RewardClaimMintError::AuthorityRejected));
            }
            let row = sqlx::query("SELECT game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id,game_character_uuid_v7()::text AS item_instance_id,floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS occurred_at")
                .fetch_one(&mut **tx).await?;
            let reservation = Reservation { character_id: fence.character_id,
                world_id: *world.as_bytes(), channel_id: *channel.as_bytes(),
                transaction_id: uuid_text(row.try_get("transaction_id")?)?,
                event_id: uuid_text(row.try_get("event_id")?)?, item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                occurred_at_unix_ms: row.try_get("occurred_at")?, work_units_used: 0 };
            let (destination, _) = match admit(&mut tx, &node, &fence, &request, &reservation).await? {
                Ok(admitted) => admitted, Err(error) => return Ok(Err(error)),
            };
            if let Err(error) = contents::check_capacity(
                &mut tx, fence.character_id, reservation.world_id, &request, *weights,
            ).await? {
                return Ok(Err(error));
            }
            insert_reservation(&mut tx, &request, &binding, &reservation).await?;
            sqlx::query("UPDATE game_reward_claim_mint_reservations SET work_units_used=work_units_used+1 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0)")
                .bind(request.command.game_session_id().as_bytes().as_slice())
                .bind(request.command.command_id().get().to_string()).execute(&mut **tx).await?;
            let frozen = FrozenClaim { request, character_id: fence.character_id,
                transaction_id: reservation.transaction_id, event_id: reservation.event_id,
                item_instance_id: reservation.item_instance_id, occurred_at_unix_ms: reservation.occurred_at_unix_ms,
                intent_binding: binding };
            let tuple = tx.tuple();
            let message = claim_message(&frozen, &reservation, &fence, destination);
            let envelope = match audit::encode_reward_claim_mint_event(RewardClaimMintEventIdentity {
                event_id: frozen.event_id, transaction_id: frozen.transaction_id,
                occurred_at_unix_ms: frozen.occurred_at_unix_ms, channel_id: reservation.channel_id,
                server_build_id: SERVER_BUILD_ID,
            }, message, tuple.tuple()) {
                Ok(envelope) => envelope, Err(error) => return Ok(Err(error.into())),
            };
            let committed = apply_claim(&mut tx, &frozen, &reservation, destination, &envelope, tuple).await?;
            tx.commit(deadline).await?;
            Ok(Ok(RewardClaimMintOutcome::Committed(committed)))
        })).await?
    }
}

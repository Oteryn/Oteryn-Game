//! Apply one admitted Ground AddItem consequence with the ordinary move receipt.
use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    world_callbacks::{Position, ground_add},
};

pub struct GroundAddTarget<'a> {
    pub anchor: Position,
    pub placement: Vec<u8>,
    pub reset_epoch: i64,
    pub recipient_unavailable: bool,
    pub recipient: Option<(CurrentCharacterGameplayFence, &'a QuestStateCatalogue)>,
}

pub struct GroundAddReceipt {
    pub moved: LoopMoveReceipt,
    pub deliver: bool,
}

impl DurabilityRoot {
    /// Resolve a retained arrival before the move result can be replayed.
    pub async fn read_item_loop_ground_add_recipient(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        mover: CharacterId,
        command: CommandRef,
        recipient: CharacterId,
    ) -> Result<bool, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_loop_command(&mut tx, command).await?;
                    let matched = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1
                   FROM game_item_loop_move_receipts m
                   JOIN game_quest_ground_add_receipts a ON a.move_transaction_id=m.transaction_id
                  WHERE m.quick_loot_ordinal=0 AND m.game_session_id=$1
                    AND m.command_id=$2::text::numeric AND m.character_id=$3 AND a.recipient=$4)",
                    )
                    .bind(sqlx::types::Uuid::from_bytes(
                        *command.game_session_id().as_bytes(),
                    ))
                    .bind(command.command_id().get().to_string())
                    .bind(sqlx::types::Uuid::from_bytes(*mover.as_bytes()))
                    .bind(sqlx::types::Uuid::from_bytes(*recipient.as_bytes()))
                    .fetch_one(&mut *tx)
                    .await?;
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(matched)
                })
            })
            .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "inherits the fenced item move inputs"
    )]
    pub async fn commit_item_loop_ground_add<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        target: GroundAddTarget<'_>,
        current: &GroundMoveCommitCheck<'_>,
    ) -> Result<Result<GroundAddReceipt, LoopMoveRefusal>, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (permit, content, target.recipient, current);
        let GroundAddTarget {
            anchor,
            placement,
            reset_epoch,
            recipient_unavailable,
            ..
        } = target;
        self.try_issue_semantic_pass()?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (permit, content, recipient, current) = *context;
            let mut tx = crate::durability::db::begin_type2_transaction(holder, deadline).await?;
            let attempt: LoopResult<GroundAddReceipt> = async {
                assert_recovery_fence(&mut tx, &record).await?;
                let intent = intent_bytes(fence.character_id, &request)?;
                lock_loop_command(&mut tx, command).await?;
                if let Some(replay) = committed_loop_move(&mut tx, command, fence.character_id, &intent).await? {
                    return replay.map(|moved| GroundAddReceipt { moved, deliver: false }).map_err(LoopError::Refused);
                }
                let rule = ground_add::at(anchor).ok_or(LoopError::Refused(LoopMoveRefusal::Rejected))?;
                let LoopDestination::Ground(ground) = &request.destination else {
                    return refuse(LoopMoveRefusal::Rejected);
                };
                let cell = [i32::from(anchor.x), i32::from(anchor.y)].into_iter().flat_map(i32::to_be_bytes)
                    .chain(i16::from(anchor.floor).to_be_bytes()).collect::<Vec<_>>();
                if ground.spatial_position != cell || placement.len() != 40 || reset_epoch < 0 {
                    return refuse(LoopMoveRefusal::Rejected);
                }

                let mut moved = apply_loop_move(&mut tx, permit, &record, &node, &fence, command,
                    content, &request, &intent, None, None, None, None).await?;
                let Some(input) = sqlx::query_scalar::<_, serde_json::Value>(
                    "SELECT jsonb_build_object('item',to_jsonb(i),'ground',to_jsonb(g))
                     FROM game_item_loop_move_lines l JOIN game_item_instances i USING(item_instance_id)
                     JOIN game_item_ground_locations g USING(item_instance_id)
                     WHERE l.transaction_id=encode($1,'hex')::uuid AND l.to_kind=3
                       AND l.definition_production_key=$2 AND g.spatial_position=$3
                     ORDER BY l.line_ordinal LIMIT 1 FOR UPDATE OF i",
                ).bind(moved.transaction_id.as_slice()).bind(&rule.item).bind(&cell)
                 .fetch_optional(&mut **tx).await? else {
                    moved.floor_effect = Some(rule.mismatch_effect);
                    return Ok(GroundAddReceipt { moved, deliver: false });
                };

                if recipient_unavailable {
                    return refuse(LoopMoveRefusal::Rejected);
                }
                let (transaction, transaction_bytes, event, occurred): (String, Vec<u8>, String, i64) =
                    sqlx::query_as("SELECT t::text,uuid_send(t),game_character_uuid_v7()::text,floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM (SELECT game_character_uuid_v7() AS t OFFSET 0) q")
                        .fetch_one(&mut **tx).await?;
                let occurrence = transaction_bytes.try_into().map_err(|_| DurabilityError::InvalidStoredState)?;
                let item = input["item"]["item_instance_id"].as_str().ok_or(DurabilityError::InvalidStoredState)?;
                let recipient_id = recipient.map(|(fence, _)| *fence.character_id.as_bytes());
                let recipient_bytes = recipient_id.as_ref().map(|id| id.as_slice());
                let proof = json!({"rule": rule.key, "move_transaction": moved.transaction_id,
                    "input": input, "placement": placement, "reset_epoch": reset_epoch,
                    "content_digest": content.loop_content_digest(), "recipient": recipient_id});
                let tuple = tx.tuple();
                let envelope = crate::durability::item_craft::audit::encode_map_harvest(
                    fence, command, proof, &transaction, &event, occurred, tuple.tuple(),
                )?;
                sqlx::query("SET CONSTRAINTS ALL DEFERRED").execute(&mut **tx).await?;
                sqlx::query(
                    "INSERT INTO game_quest_ground_add_receipts(transaction_id,event_id,move_transaction_id,transition_key,
                        item_instance_id,input_before,placement,reset_epoch,recipient,occurred_at,envelope_sha256)
                     VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,$4,$5::uuid,$6,$7,$8,encode($9,'hex')::uuid,$10,sha256($11))",
                )
                .bind(&transaction).bind(&event).bind(moved.transaction_id.as_slice()).bind(&rule.key)
                .bind(item).bind(&input).bind(&placement).bind(reset_epoch).bind(recipient_bytes)
                .bind(occurred).bind(&envelope).execute(&mut **tx).await?;
                sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=$2::uuid WHERE item_instance_id=$1::uuid")
                    .bind(item).bind(&transaction).execute(&mut **tx).await?;
                sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=$1::uuid")
                    .bind(item).execute(&mut **tx).await?;
                sqlx::query(
                    "INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,
                        event_type_id,schema_revision,retention_profile_id,item_instance_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state)
                     VALUES($1::uuid,$2::uuid,1,1,2,$3,$4,$5::uuid,$6,$6+$7,$8,sha256($8),1)",
                )
                .bind(&event).bind(&transaction).bind(i64::from(tuple.schema_revision())).bind(tuple.retention_profile_id())
                .bind(item).bind(occurred).bind(crate::durability::item_mint_audit::AUDIT_RETENTION_P90D_MS)
                .bind(&envelope).execute(&mut **tx).await?;

                let deliver = if let Some((recipient, catalogue)) = recipient {
                    if recipient.runtime_scope != fence.runtime_scope
                        || recipient.scope_ownership_generation != fence.scope_ownership_generation
                        || !super::super::quest_state::ground_add::apply(&mut tx, &node, recipient, catalogue, rule, occurrence).await?
                    {
                        return refuse(LoopMoveRefusal::Stale);
                    }
                    true
                } else {
                    false
                };
                moved.floor_effect = Some(rule.burn_effect);
                Ok(GroundAddReceipt { moved, deliver })
            }.await;
            match attempt {
                Ok(receipt) => {
                    if receipt.deliver && !current().await {
                        return Ok(Err(LoopMoveRefusal::Stale));
                    }
                    tx.commit(deadline).await?;
                    Ok(Ok(receipt))
                }
                Err(error) => loop_error(error).map(Err),
            }
        })).await
    }
}

//! Apply one admitted Ground AddItem consequence with the ordinary move receipt.
use super::*;
use crate::durability::character_last_position::{
    FinalLastPosition, LastPositionKey, LastPositionWrite, upsert_last_position,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::GameSessionId;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    world_callbacks::{Position, ground_add},
};

pub struct GroundAddTarget<'a> {
    pub anchor: Position,
    pub placement: Vec<u8>,
    pub reset_epoch: i64,
    pub frame: [u8; 32],
    pub arrival: Option<FinalLastPosition>,
    pub recipient_unavailable: bool,
    pub recipient: Option<GroundAddRecipient<'a>>,
}

#[derive(Clone)]
pub struct GroundAddRecipient<'a> {
    pub fence: CurrentCharacterGameplayFence,
    pub catalogue: &'a QuestStateCatalogue,
    pub actor: [u8; 16],
    pub movement_revision: u64,
}

pub struct GroundAddReceipt {
    pub moved: LoopMoveReceipt,
    pub deliver: bool,
    /// The notice of the rule is due. A replay does not say it again.
    pub notice: bool,
    /// This command gave its item to the place, now or in the replayed transaction.
    pub taken: bool,
}

pub struct GroundAddDelivery {
    pub placement: Vec<u8>,
    pub transition: String,
    pub epoch: u64,
    pub character: CharacterId,
    pub session: GameSessionId,
    pub lease: u64,
    pub actor: [u8; 16],
    pub movement_revision: u64,
    pub frame: [u8; 32],
}

/// Effect 0 is no effect.
fn shown(effect: u16) -> Option<u16> {
    (effect != 0).then_some(effect)
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    placement: Vec<u8>,
    transition_key: String,
    reset_epoch: i64,
    recipient: sqlx::types::Uuid,
    recipient_session: sqlx::types::Uuid,
    lease: String,
    recipient_actor: Vec<u8>,
    movement_revision: String,
    frame_digest: Vec<u8>,
}

impl DurabilityRoot {
    /// Read the original delivery before the route handles a committed move replay.
    pub async fn read_ground_add_delivery(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
    ) -> Result<Option<GroundAddDelivery>, DurabilityError> {
        let Some(channel) = fence.runtime_scope.channel_id() else {
            return Ok(None);
        };
        if command.game_session_id() != fence.game_session_id {
            return Ok(None);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    let row: Option<DeliveryRow> = sqlx::query_as(
                "SELECT r.placement,r.transition_key,r.reset_epoch,r.recipient,r.recipient_session,
                        r.recipient_lease_generation::text AS lease,r.recipient_actor,
                        r.recipient_movement_revision::text AS movement_revision,r.frame_digest
                   FROM game_item_loop_move_receipts m
                   JOIN game_quest_ground_add_receipts r ON r.move_transaction_id=m.transaction_id
                  WHERE m.quick_loot_ordinal=0 AND m.game_session_id=encode($1,'hex')::uuid
                    AND m.command_id=$2::text::numeric AND m.character_id=encode($3,'hex')::uuid
                    AND m.lease_generation=$4::text::numeric AND m.world_id=encode($5,'hex')::uuid
                    AND m.channel_id=encode($6,'hex')::uuid AND m.scope_generation=$7::text::numeric
                    AND r.recipient IS NOT NULL AND r.frame_digest IS NOT NULL",
            ).bind(command.game_session_id().as_bytes().as_slice())
             .bind(command.command_id().get().to_string())
             .bind(fence.character_id.as_bytes().as_slice())
             .bind(fence.character_lease_generation.to_string())
             .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
             .bind(channel.as_bytes().as_slice())
             .bind(fence.scope_ownership_generation.get().to_string())
             .fetch_optional(&mut *tx).await?;
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    let bad = |_| DurabilityError::InvalidStoredState;
                    row.map(|row| {
                        Ok(GroundAddDelivery {
                            placement: row.placement,
                            transition: row.transition_key,
                            epoch: row
                                .reset_epoch
                                .try_into()
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            character: CharacterId::from_bytes(*row.recipient.as_bytes())
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            session: GameSessionId::decode(row.recipient_session.as_bytes())
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            lease: row
                                .lease
                                .parse()
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            actor: row.recipient_actor.try_into().map_err(bad)?,
                            movement_revision: row
                                .movement_revision
                                .parse()
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            frame: row.frame_digest.try_into().map_err(bad)?,
                        })
                    })
                    .transpose()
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
    ) -> Result<Result<GroundAddReceipt, LoopMoveRefusal>, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (permit, content, target.recipient.as_ref());
        let GroundAddTarget {
            anchor,
            placement,
            reset_epoch,
            frame,
            arrival,
            recipient_unavailable,
            ..
        } = target;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (permit, content, recipient) = *context;
            let mut tx = crate::durability::db::begin_type2_transaction(holder, deadline).await?;
            let attempt: LoopResult<GroundAddReceipt> = async {
                assert_recovery_fence(&mut tx, &record).await?;
                let intent = intent_bytes(fence.character_id, &request)?;
                lock_loop_command(&mut tx, command).await?;
                if let Some(replay) = committed_loop_move(&mut tx, command, fence.character_id, &intent).await? {
                    let mut moved = replay.map_err(LoopError::Refused)?;
                    let taken = sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT 1 FROM game_quest_ground_add_receipts
                          WHERE move_transaction_id=encode($1,'hex')::uuid)",
                    )
                    .bind(moved.transaction_id.as_slice())
                    .fetch_one(&mut **tx).await?;
                    let deliver = if let Some(recipient) = recipient.filter(|_| arrival.is_some()) {
                        sqlx::query_scalar::<_, bool>(
                            "SELECT EXISTS(SELECT 1 FROM game_quest_ground_add_receipts r
                             WHERE r.move_transaction_id=encode($1,'hex')::uuid
                               AND r.placement=$2 AND r.reset_epoch=$3 AND r.frame_digest=$9
                               AND r.recipient=encode($4,'hex')::uuid
                               AND r.recipient_session=encode($5,'hex')::uuid
                               AND r.recipient_lease_generation=$6::text::numeric
                               AND r.recipient_actor=$7
                               AND r.recipient_movement_revision=$8::text::numeric)",
                        )
                        .bind(moved.transaction_id.as_slice())
                        .bind(&placement)
                        .bind(reset_epoch)
                        .bind(recipient.fence.character_id.as_bytes().as_slice())
                        .bind(recipient.fence.game_session_id.as_bytes().as_slice())
                        .bind(recipient.fence.character_lease_generation.to_string())
                        .bind(recipient.actor.as_slice())
                        .bind(recipient.movement_revision.to_string())
                        .bind(frame.as_slice())
                        .fetch_one(&mut **tx).await?
                    } else {
                        false
                    };
                    if deliver {
                        moved.floor_effect = ground_add::at(anchor).and_then(|rule| shown(rule.burn_effect));
                    }
                    return Ok(GroundAddReceipt { moved, deliver, notice: false, taken });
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
                       AND l.definition_production_key=ANY($2::text[]) AND g.spatial_position=$3
                     ORDER BY l.line_ordinal LIMIT 1 FOR UPDATE OF i",
                ).bind(moved.transaction_id.as_slice()).bind(rule.accepted()).bind(&cell)
                 .fetch_optional(&mut **tx).await? else {
                    moved.floor_effect = shown(rule.mismatch_effect);
                    return Ok(GroundAddReceipt { moved, deliver: false, notice: false, taken: false });
                };

                if recipient_unavailable {
                    return Err(DurabilityError::Unavailable.into());
                }
                let distinct = ground_add::distinct_keys(rule);
                if let Some(recipient) = recipient.filter(|_| !distinct.is_empty())
                    && sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT 1 FROM game_quest_ground_add_receipts
                          WHERE recipient=encode($1,'hex')::uuid AND transition_key=ANY($2::text[])
                            AND input_before->'item'->>'definition_production_key'=$3)",
                    )
                    .bind(recipient.fence.character_id.as_bytes().as_slice())
                    .bind(&distinct)
                    .bind(input["item"]["definition_production_key"].as_str())
                    .fetch_one(&mut **tx).await?
                {
                    // He gave this item before. It lies there as on any other tile.
                    moved.floor_effect = shown(rule.mismatch_effect);
                    return Ok(GroundAddReceipt { moved, deliver: false, notice: false, taken: false });
                }
                let (transaction, transaction_bytes, event, occurred): (String, Vec<u8>, String, i64) =
                    sqlx::query_as("SELECT t::text,uuid_send(t),game_character_uuid_v7()::text,floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM (SELECT game_character_uuid_v7() AS t OFFSET 0) q")
                        .fetch_one(&mut **tx).await?;
                let occurrence = transaction_bytes.try_into().map_err(|_| DurabilityError::InvalidStoredState)?;
                let item = input["item"]["item_instance_id"].as_str().ok_or(DurabilityError::InvalidStoredState)?;
                let recipient_id = recipient.map(|recipient| *recipient.fence.character_id.as_bytes());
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
                        item_instance_id,input_before,placement,reset_epoch,recipient,occurred_at,envelope_sha256,
                       recipient_session,recipient_lease_generation,recipient_actor,recipient_movement_revision,frame_digest)
                     VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,$4,$5::uuid,$6,$7,$8,encode($9,'hex')::uuid,$10,sha256($11),
                       encode($12,'hex')::uuid,$13::text::numeric,$14,$15::text::numeric,$16)",
                )
                .bind(&transaction).bind(&event).bind(moved.transaction_id.as_slice()).bind(&rule.key)
                .bind(item).bind(&input).bind(&placement).bind(reset_epoch).bind(recipient_bytes)
                .bind(occurred).bind(&envelope)
                .bind(recipient.map(|r| r.fence.game_session_id.as_bytes().as_slice()))
                .bind(recipient.map(|r| r.fence.character_lease_generation.to_string()))
                .bind(recipient.map(|r| r.actor.as_slice()))
                .bind(recipient.map(|r| r.movement_revision.to_string()))
                .bind(frame.as_slice())
                .execute(&mut **tx).await?;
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

                let (deliver, notice) = if let Some(recipient) = recipient {
                    let catalogue = recipient.catalogue;
                    let recipient = recipient.fence;
                    // A place without a destination leaves its recipient where he stands.
                    if arrival.is_some() != rule.destination.is_some() {
                        return refuse(LoopMoveRefusal::Blocked);
                    }
                    if recipient.runtime_scope != fence.runtime_scope
                        || recipient.scope_ownership_generation != fence.scope_ownership_generation
                        || arrival.is_some_and(|arrival| !rule.destination.is_some_and(|to| {
                            let at = arrival.record.cell;
                            (at.x,at.y,at.floor) == (i32::from(to.x),i32::from(to.y),-i16::from(to.floor))
                                && arrival.record.world_id == fence.runtime_scope.world_id()
                                && arrival.record.server_artifact_digest == content.loop_content_digest()
                        }))
                    {
                        return refuse(LoopMoveRefusal::Stale);
                    }
                    let Some(notice) = super::super::quest_state::ground_add::apply(
                        &mut tx, &node, recipient, catalogue, rule, occurrence,
                    ).await? else {
                        return refuse(LoopMoveRefusal::Stale);
                    };
                    if let Some(arrival) = arrival {
                        let key = LastPositionKey {
                            character_lease_generation: recipient.character_lease_generation,
                            write_sequence: arrival.write_sequence,
                        };
                        if upsert_last_position(&mut tx,recipient.character_id.as_bytes(),key,&arrival.record).await? != LastPositionWrite::Written {
                            return refuse(LoopMoveRefusal::Stale);
                        }
                    }
                    (true, notice)
                } else {
                    (false, false)
                };
                moved.floor_effect = shown(rule.burn_effect);
                Ok(GroundAddReceipt { moved, deliver, notice, taken: true })
            }.await;
            match attempt {
                Ok(receipt) => {
                    tx.commit(deadline).await?;
                    Ok(Ok(receipt))
                }
                Err(error) => loop_error(error).map(Err),
            }
        })).await
    }
}

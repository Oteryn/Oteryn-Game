//! Apply one admitted Ground AddItem consequence with the ordinary move receipt.
use super::*;
use crate::durability::{
    character_progression::CurrentCharacterGameplayFence,
    quest_world_callback::paid_projection::PaidArrival,
};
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
    pub recipient_unavailable: bool,
    pub recipient: Option<GroundAddRecipient<'a>>,
}

#[derive(Clone)]
pub struct GroundAddRecipient<'a> {
    pub fence: CurrentCharacterGameplayFence,
    pub catalogue: &'a QuestStateCatalogue,
    pub arrival: PaidArrival,
    pub movement_revision: u64,
    pub actor_placement: [u8; 16],
}

pub struct GroundAddDelivery {
    pub character: CharacterId,
    pub lease: u64,
    pub reset_epoch: u64,
    pub frame: [u8; 32],
    pub session: GameSessionId,
    pub movement_revision: u64,
    pub actor_placement: [u8; 16],
    pub destination: Position,
    pub arrival_effect: u16,
    pub bundle: [u8; 32],
}

pub struct GroundAddReceipt {
    pub moved: LoopMoveReceipt,
    pub delivery: Option<GroundAddDelivery>,
}

impl DurabilityRoot {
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
            frame,
            recipient_unavailable,
            ..
        } = target;
        self.try_issue_semantic_pass()?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (permit, content, recipient, current) = context;
            let (permit, content, recipient, current) = (*permit, *content, recipient.as_ref(), *current);
            let mut tx = crate::durability::db::begin_type2_transaction(holder, deadline).await?;
            let attempt: LoopResult<GroundAddReceipt> = async {
                assert_recovery_fence(&mut tx, &record).await?;
                let intent = intent_bytes(fence.character_id, &request)?;
                lock_loop_command(&mut tx, command).await?;
                if let Some(replay) = committed_loop_move(&mut tx, command, fence.character_id, &intent).await? {
                    let moved = replay.map_err(LoopError::Refused)?;
                    let row = sqlx::query(
                        "SELECT uuid_send(recipient) AS recipient,uuid_send(recipient_session) AS recipient_session,
                                recipient_movement_revision::text AS movement_revision,transition_key,
                                destination,recipient_actor,recipient_lease_generation::text AS recipient_lease_generation,
                                reset_epoch,frame_digest,substring(placement FROM 1 FOR 32) AS bundle
                           FROM game_quest_ground_add_receipts
                          WHERE move_transaction_id=encode($1,'hex')::uuid AND recipient IS NOT NULL",
                    ).bind(moved.transaction_id.as_slice()).fetch_optional(&mut **tx).await?;
                    let delivery = row.as_ref().map(decode_delivery).transpose()?.flatten();
                    return Ok(GroundAddReceipt { moved, delivery });
                }
                let rule = ground_add::at(anchor).ok_or(LoopError::Refused(LoopMoveRefusal::Rejected))?;
                let LoopDestination::Ground(ground) = &request.destination else {
                    return refuse(LoopMoveRefusal::Rejected);
                };
                let cell = cell_bytes(anchor);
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
                ).bind(moved.transaction_id.as_slice()).bind(&rule.item).bind(cell.as_slice())
                 .fetch_optional(&mut **tx).await? else {
                    moved.floor_effect = Some(rule.mismatch_effect);
                    return Ok(GroundAddReceipt { moved, delivery: None });
                };

                if recipient_unavailable {
                    return refuse(LoopMoveRefusal::Rejected);
                }
                let (transaction, transaction_bytes, event, occurred): (String, Vec<u8>, String, i64) =
                    sqlx::query_as("SELECT t::text,uuid_send(t),game_character_uuid_v7()::text,floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM (SELECT game_character_uuid_v7() AS t OFFSET 0) q")
                        .fetch_one(&mut **tx).await?;
                let occurrence = transaction_bytes.try_into().map_err(|_| DurabilityError::InvalidStoredState)?;
                let item = input["item"]["item_instance_id"].as_str().ok_or(DurabilityError::InvalidStoredState)?;
                let bundle = placement[..32]
                    .try_into().map_err(|_| DurabilityError::InvalidStoredState)?;
                let delivery = recipient.map(|recipient| GroundAddDelivery {
                    character: recipient.fence.character_id,
                    lease: recipient.fence.character_lease_generation,
                    reset_epoch: reset_epoch as u64,
                    frame,
                    session: recipient.fence.game_session_id,
                    movement_revision: recipient.movement_revision,
                    actor_placement: recipient.actor_placement,
                    destination: rule.destination,
                    arrival_effect: rule.arrival_effect,
                    bundle,
                });
                let recipient_id = delivery.as_ref().map(|delivery| *delivery.character.as_bytes());
                let recipient_bytes = recipient_id.as_ref().map(|id| id.as_slice());
                let destination = delivery.as_ref().map(|delivery| cell_bytes(delivery.destination));
                let proof = json!({"rule": rule.key, "move_transaction": moved.transaction_id,
                    "input": input, "placement": placement, "reset_epoch": reset_epoch,
                    "content_digest": content.loop_content_digest(), "recipient": recipient_id,
                    "destination": destination, "recipient_actor": delivery.as_ref().map(|delivery| delivery.actor_placement)});
                let tuple = tx.tuple();
                let envelope = crate::durability::item_craft::audit::encode_map_harvest(
                    fence, command, proof, &transaction, &event, occurred, tuple.tuple(),
                )?;
                sqlx::query("SET CONSTRAINTS ALL DEFERRED").execute(&mut **tx).await?;
                sqlx::query(
                    "INSERT INTO game_quest_ground_add_receipts(transaction_id,event_id,move_transaction_id,transition_key,
                        item_instance_id,input_before,placement,reset_epoch,recipient,occurred_at,envelope_sha256,
                        recipient_session,recipient_movement_revision,destination,recipient_actor,recipient_lease_generation,frame_digest)
                     VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,$4,$5::uuid,$6,$7,$8,encode($9,'hex')::uuid,$10,sha256($11),
                        encode($12,'hex')::uuid,$13::text::numeric,$14,$15,$16::text::numeric,$17)",
                )
                .bind(&transaction).bind(&event).bind(moved.transaction_id.as_slice()).bind(&rule.key)
                .bind(item).bind(&input).bind(&placement).bind(reset_epoch).bind(recipient_bytes)
                .bind(occurred).bind(&envelope)
                .bind(delivery.as_ref().map(|delivery| delivery.session.as_bytes().as_slice()))
                .bind(delivery.as_ref().map(|delivery| delivery.movement_revision.to_string()))
                .bind(destination.as_ref().map(|cell| cell.as_slice()))
                .bind(delivery.as_ref().map(|delivery| delivery.actor_placement.as_slice()))
                .bind(delivery.as_ref().map(|delivery| delivery.lease.to_string()))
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

                if let Some(recipient) = recipient {
                    let landing = &recipient.arrival;
                    let recipient_fence = recipient.fence;
                    let expected_map: [u8; 32] = sha2::Sha256::digest(ground.map_revision.as_bytes()).into();
                    if recipient_fence.runtime_scope != fence.runtime_scope
                        || recipient_fence.scope_ownership_generation != fence.scope_ownership_generation
                        || landing.placed.record.map_revision_digest != expected_map
                        || !landing.matches(*recipient_fence.character_id.as_bytes(),
                            recipient_fence.character_lease_generation, fence.runtime_scope.world_id(),
                            &ground.placement_context, rule.destination)
                        || !super::super::quest_state::ground_add::apply(
                            &mut tx, &node, recipient_fence, recipient.catalogue, rule, occurrence,
                        ).await?
                        || !landing.write(&mut tx).await?
                    {
                        return refuse(LoopMoveRefusal::Stale);
                    }
                }
                moved.floor_effect = Some(rule.burn_effect);
                Ok(GroundAddReceipt { moved, delivery })
            }.await;
            match attempt {
                Ok(receipt) => {
                    if !receipt.moved.replayed && receipt.delivery.is_some() && !current().await {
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

fn cell_bytes(position: Position) -> [u8; 10] {
    let mut cell = [0; 10];
    cell[..4].copy_from_slice(&i32::from(position.x).to_be_bytes());
    cell[4..8].copy_from_slice(&i32::from(position.y).to_be_bytes());
    cell[8..].copy_from_slice(&i16::from(position.floor).to_be_bytes());
    cell
}

pub(super) fn decode_delivery(
    row: &sqlx::postgres::PgRow,
) -> Result<Option<GroundAddDelivery>, DurabilityError> {
    let Some(character) = row.try_get::<Option<Vec<u8>>, _>("recipient")? else {
        return Ok(None);
    };
    let invalid = || DurabilityError::InvalidStoredState;
    let key: String = row.try_get("transition_key")?;
    let rule = ground_add::rules()
        .map_err(|_| invalid())?
        .iter()
        .find(|rule| rule.key == key)
        .ok_or_else(invalid)?;
    if row.try_get::<Vec<u8>, _>("destination")? != cell_bytes(rule.destination) {
        return Err(invalid());
    }
    Ok(Some(GroundAddDelivery {
        lease: row.try_get::<String, _>("recipient_lease_generation")?.parse().map_err(|_| invalid())?,
        reset_epoch: u64::try_from(row.try_get::<i64, _>("reset_epoch")?).map_err(|_| invalid())?,
        frame: row.try_get::<Vec<u8>, _>("frame_digest")?.try_into().map_err(|_| invalid())?,
        character: CharacterId::from_bytes(character.try_into().map_err(|_| invalid())?)
            .map_err(|_| invalid())?,
        session: GameSessionId::decode(&row.try_get::<Vec<u8>, _>("recipient_session")?)
            .map_err(|_| invalid())?,
        movement_revision: row.try_get::<String, _>("movement_revision")?
            .parse().map_err(|_| invalid())?,
        actor_placement: row.try_get::<Vec<u8>, _>("recipient_actor")?
            .try_into().map_err(|_| invalid())?,
        destination: rule.destination,
        arrival_effect: rule.arrival_effect,
        bundle: row.try_get::<Vec<u8>, _>("bundle")?
            .try_into().map_err(|_| invalid())?,
    }))
}

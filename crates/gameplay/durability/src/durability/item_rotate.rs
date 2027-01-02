//! One content-declared rotation under the existing Character and Channel item owner.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_equipment::assert_current_equipment_in_transaction;
use super::command_replay::{
    CommandReceipt, ReceiptKey, encode_receipt_fence, finish_receipt_read, receipt_read_error,
};
use super::db::begin_type2_transaction;
use super::item_loop_move::lock_loop_command;
use super::item_mint::TypedDefinitionRef;
use super::item_transfer::{CurrentCharacterItemFence, scope_of};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_owner_commit::SpellLanePermit;
use super::terrain_tool::{MapMutation, TerrainScope, apply_map_in_transaction};
use super::{DurabilityError, DurabilityRoot};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceTransformKind};
use crate::foundation::CommandRef;
use item_rotate::UseDisposition as Reply;
use oteryn_protocol_oteryn::{item_rotate, world_object};
use sqlx::Row;

pub mod switches;

pub enum ChannelRotateTarget {
    Map(MapMutation),
    Instance {
        item: [u8; 16],
        origin: (i32, i32, i16),
    },
    Refused(Reply),
}

pub fn rotation_successor(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<TypedDefinitionRef> {
    if definition.family != "Item" {
        return None;
    }
    let before = native
        .item_policy(&definition.production_key, &definition.revision_ref)?
        .record();
    let successor = match &before.semantics.use_transform {
        ReferenceItemField::Known(transforms) => transforms
            .targets
            .iter()
            .find(|target| target.kind == ReferenceTransformKind::Rotate)
            .and_then(|target| match &target.target {
                ReferenceItemField::Known(target) => Some(target),
                _ => None,
            }),
        _ => None,
    };
    let (target_key, target_revision) = successor.map_or_else(
        || {
            super::consume_transform::native_rotation_key(&definition.production_key)
                .map(|key| (key, definition.revision_ref.clone()))
        },
        |target| Some((target.key.clone(), target.revision.clone())),
    )?;
    let after = native.item_policy(&target_key, &target_revision)?.record();
    // The ordinary owner preserves container edges, timers and subtype metadata.
    if target_key == definition.production_key
        || target_revision != definition.revision_ref
        || before.semantics.container != after.semantics.container
        || before.semantics.stack != after.semantics.stack
        || before.semantics.temporal != after.semantics.temporal
        || before.semantics.charges != after.semantics.charges
    {
        return None;
    }
    Some(TypedDefinitionRef {
        family: "Item".to_owned(),
        production_key: target_key,
        revision_ref: target_revision,
    })
}

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "the same native item, Channel and session proofs as terrain USE"
    )]
    pub async fn rotate_channel_item(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        scope: TerrainScope,
        command_type: u32,
        intent: Vec<u8>,
        target: ChannelRotateTarget,
        native: &NativeGameplayState,
    ) -> Result<Reply, DurabilityError> {
        let max_intent_bytes = match command_type {
            item_rotate::COMMAND_TYPE_ITEM_ROTATE => item_rotate::MAX_REQUEST_BYTES,
            world_object::COMMAND_TYPE_USE_INTENT => world_object::MAX_USE_INTENT_BYTES,
            _ => return Ok(Reply::Rejected),
        };
        if intent.is_empty()
            || intent.len() > max_intent_bytes
            || command.game_session_id() != fence.game_session_id
            || scope.content_generation != native.source_digest()
        {
            return Ok(Reply::Rejected);
        }
        permit.check_scope(fence.runtime_scope)?;
        let (world, channel) = scope_of(&fence).map_err(|_| DurabilityError::InvalidStoredState)?;
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut native = native;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut native, move |holder, deadline, native| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    if let Some(replay) =
                        channel_rotation_receipt(&mut tx, fence, command, command_type, &intent)
                            .await?
                    {
                        finish_receipt_read(tx.into_inner(), deadline).await?;
                        return Ok(replay);
                    }
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_loop_command(&mut tx, command).await?;
                    if let Some(replay) =
                        channel_rotation_receipt(&mut tx, fence, command, command_type, &intent)
                            .await?
                    {
                        finish_receipt_read(tx.into_inner(), deadline).await?;
                        return Ok(replay);
                    }
                    if assert_current_equipment_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        Some(command),
                        scope.content_generation,
                    )
                    .await
                    .is_err()
                    {
                        return Ok(Reply::StaleState);
                    }
                    let result = match target {
                        ChannelRotateTarget::Map(mutation) => {
                            if !map_pair(native, &mutation, command_type) {
                                Reply::NothingToUse
                            } else if apply_map_in_transaction(
                                &mut tx, fence, command, &intent, &scope, &mutation,
                            )
                            .await?
                            {
                                Reply::Committed
                            } else {
                                Reply::StaleState
                            }
                        }
                        ChannelRotateTarget::Instance { item, origin } => {
                            rotate_instance(
                                &mut tx,
                                fence,
                                command,
                                &scope,
                                &intent,
                                item,
                                origin,
                                (world.as_bytes(), channel.as_bytes()),
                                native,
                            )
                            .await?
                        }
                        ChannelRotateTarget::Refused(reason) => reason,
                    };
                    if result == Reply::Committed {
                        sqlx::query(
                            "INSERT INTO game_channel_rotation_bindings
                            (game_session_id,command_id,command_type,original_fence)
                            VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4)",
                        )
                        .bind(fence.game_session_id.as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .bind(i64::from(command_type))
                        .bind(encode_receipt_fence(fence))
                        .execute(&mut **tx)
                        .await?;
                    }
                    tx.commit(deadline).await?;
                    Ok(result)
                })
            })
            .await
    }
    /// A writer may still hold the command lock after an uncertain commit.
    /// Wait for that writer only when the immutable route lookup missed.
    pub async fn read_channel_rotation_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        command_type: u32,
        intent: Vec<u8>,
    ) -> Result<Option<Reply>, DurabilityError> {
        match self
            .replay_or_fence(
                ReceiptKey {
                    command,
                    command_type,
                    payload: &intent,
                },
                fence,
            )
            .await?
        {
            Some(CommandReceipt::Committed) => return Ok(Some(Reply::Committed)),
            Some(_) => return Ok(Some(Reply::StaleState)),
            None => {}
        }
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_loop_command(&mut tx, command).await?;
                    let result =
                        channel_rotation_receipt(&mut tx, fence, command, command_type, &intent)
                            .await?;
                    finish_receipt_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
            .map_err(receipt_read_error)
    }
}

async fn channel_rotation_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    command_type: u32,
    intent: &[u8],
) -> Result<Option<Reply>, DurabilityError> {
    let replay: Option<bool> = sqlx::query_scalar(
        "SELECT COALESCE(r.character_id=encode($3,'hex')::uuid AND r.intent=$4
                  AND b.command_type=$5 AND b.original_fence=$6,FALSE)
         FROM (
           SELECT character_id,intent FROM game_generic_item_rotate_receipts
           WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
           UNION ALL
           SELECT character_id,intent FROM game_terrain_tool_receipts
           WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
         ) r LEFT JOIN game_channel_rotation_bindings b
           ON b.game_session_id=encode($1,'hex')::uuid AND b.command_id=$2::text::numeric",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(intent)
    .bind(i64::from(command_type))
    .bind(encode_receipt_fence(fence))
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| DurabilityError::Unavailable)?;
    Ok(replay.map(|matched| {
        if matched {
            Reply::Committed
        } else {
            Reply::StaleState
        }
    }))
}

fn map_pair(native: &NativeGameplayState, mutation: &MapMutation, command_type: u32) -> bool {
    if command_type == world_object::COMMAND_TYPE_USE_INTENT {
        return mutation.decay.is_empty()
            && switches::compatible(native, mutation.before, mutation.after);
    }
    let Some(source) = native.item_policy_for_source_id(mutation.before) else {
        return false;
    };
    let Some(target) = native.item_policy_for_source_id(mutation.after) else {
        return false;
    };
    let source = &source.record().production_definition;
    let target = &target.record().production_definition;
    let source = TypedDefinitionRef {
        family: source.family.clone(),
        production_key: source.production_key.clone(),
        revision_ref: source.revision_ref.clone(),
    };
    mutation.decay.is_empty()
        && rotation_successor(native, &source).is_some_and(|after| {
            after.production_key == target.production_key
                && after.revision_ref == target.revision_ref
        })
}

#[allow(
    clippy::too_many_arguments,
    reason = "the typed rotation inputs and their current command fence"
)]
async fn rotate_instance(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    scope: &TerrainScope,
    intent: &[u8],
    item: [u8; 16],
    origin: (i32, i32, i16),
    (world, channel): (&[u8; 16], &[u8; 16]),
    native: &NativeGameplayState,
) -> Result<Reply, DurabilityError> {
    let row = sqlx::query(
        "SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,
                i.state_revision::text, EXISTS (SELECT 1 FROM game_item_keys k
                    WHERE k.item_instance_id=i.item_instance_id) AS keyed, l.custody,l.cell
         FROM game_item_instances i CROSS JOIN LATERAL game_generic_rotate_location(
            i.item_instance_id,i.world_id,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5
         ) l
         WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid
            AND i.lifecycle=1 AND i.quantity>0",
    )
    .bind(item.as_slice())
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(&scope.map_revision)
    .fetch_optional(&mut ***tx)
    .await?;
    let Some(row) = row else {
        return Ok(Reply::StaleState);
    };
    let cell: Option<Vec<u8>> = match row.try_get::<&str, _>("custody")? {
        "carried" => None,
        "ground" => Some(row.try_get("cell")?),
        "locked" => return Ok(Reply::Locked),
        _ => return Ok(Reply::StaleState),
    };
    let before = TypedDefinitionRef {
        family: row.try_get("definition_family")?,
        production_key: row.try_get("definition_production_key")?,
        revision_ref: row.try_get("definition_revision_ref")?,
    };
    if row.try_get::<bool, _>("keyed")? {
        return Ok(Reply::NotPossible);
    }
    let Some(after) = rotation_successor(native, &before) else {
        return Ok(Reply::NothingToUse);
    };
    if let Some(cell) = &cell {
        let [a, b, c, d, e, f, g, h, i, j] = cell.as_slice() else {
            return Ok(Reply::StaleState);
        };
        let target = (
            i32::from_be_bytes([*a, *b, *c, *d]),
            i32::from_be_bytes([*e, *f, *g, *h]),
            i32::from(i16::from_be_bytes([*i, *j])),
        );
        if !oteryn_gameplay_items::reach::within_reach(
            (origin.0, origin.1, i32::from(origin.2)),
            target,
        ) {
            return Ok(Reply::TooFar);
        }
    }
    let applied: bool = sqlx::query_scalar(
        "SELECT game_generic_rotate_item(encode($1,'hex')::uuid,$2::text::numeric,$3::text::numeric,
           encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,
           $8::text::numeric,$9,$10,$11,$12,$13,$14,$15)"
    ).bind(fence.game_session_id.as_bytes().as_slice()).bind(command.command_id().get().to_string())
        .bind(fence.connection_generation.get().to_string()).bind(fence.character_id.as_bytes().as_slice())
        .bind(world.as_slice()).bind(channel.as_slice()).bind(item.as_slice())
        .bind(row.try_get::<&str,_>("state_revision")?).bind(&before.production_key)
        .bind(&before.revision_ref).bind(&after.production_key).bind(&after.revision_ref)
        .bind(&scope.map_revision).bind(cell.as_deref()).bind(intent)
        .fetch_one(&mut ***tx).await?;
    Ok(if applied {
        Reply::Committed
    } else {
        Reply::StaleState
    })
}

//! SUPPLY-STASH-0: Character/World value conversions under the native item fence.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_equipment::assert_current_equipment_in_transaction;
use super::command_replay::{
    CommandReceipt, ReceiptKey, encode_receipt_fence, finish_receipt_read, receipt_read_error,
};
use super::item_loop_move::{ItemLoopContent, carried_weight};
use super::item_mint::{TypedDefinitionRef, uuid_text};
use super::item_transfer::{
    CurrentCharacterItemFence, ItemDefinitionFacts, read_derived_transfer_capacity_centi_oz,
    scope_of, stack_maximum,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use oteryn_gameplay_content::content::ReferenceItemField::Known;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_gameplay_quests::quest::committed_actions::CommittedAction;
use oteryn_protocol_oteryn::stash::*;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};

pub(crate) mod audit;
mod browse;
pub mod container;
mod ground;
mod row_actions;
mod stow;
mod withdrawal;
pub use browse::{StashBrowseCatalogue, StashCatalogueEntry};
pub use row_actions::StashRowRequest;

#[derive(Debug, Clone)]
pub struct StashRequest {
    pub command: CommandRef,
    pub intent: StashIntent,
    /// Exact command-79 bytes. Other owners can use this writer without claiming that wire type.
    pub wire: Option<(u32, Vec<u8>)>,
    /// Resolved by this connection's inventory view; never supplied as a wire identity.
    pub source: Option<[u8; 16]>,
    /// Current page membership. A durable replay precedes ephemeral view resolution.
    pub row_open: bool,
    pub access_refusal: Option<StashOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StashReceipt {
    pub stowed_quantity: u32,
    pub transaction: [u8; 16],
    pub outcome: StashOutcome,
}

struct Plan {
    definition: TypedDefinitionRef,
    entry: String,
    amount: u32,
    before: i64,
    previous: Option<String>,
    parent: Vec<u8>,
    lines: Vec<Value>,
}

// Stored balances may still be withdrawn under their original definition policy.
// The stow planners also require a stackable definition for newly converted items.
fn stowable(native: &NativeGameplayState, definition: &TypedDefinitionRef) -> bool {
    definition.family=="Item" && native.item_policy(&definition.production_key,&definition.revision_ref)
        .is_some_and(|policy| {
            let semantics=&policy.record().semantics;
            matches!(&semantics.trade_restrictions,Known(trade) if trade.marketable==Known(true))
                && !matches!(&semantics.container,Known(_))
        })
}

fn definition(row: &sqlx::postgres::PgRow) -> Result<TypedDefinitionRef, DurabilityError> {
    Ok(TypedDefinitionRef {
        family: "Item".into(),
        production_key: row.try_get("definition_key")?,
        revision_ref: row.try_get("definition_revision")?,
    })
}

fn stash_stack(
    definition: &TypedDefinitionRef,
    facts: &ItemDefinitionFacts,
) -> Option<(u32, bool)> {
    if facts.definition != *definition || facts.container_capacity.is_some() {
        return None;
    }
    stack_maximum(facts.stack).ok()
}

fn stash_row(
    native: &NativeGameplayState,
    row: sqlx::postgres::PgRow,
) -> Result<StashRow, DurabilityError> {
    let definition = definition(&row)?;
    let migration_required = !stowable(native, &definition);
    let stack_maximum = if migration_required {
        None
    } else {
        generation_item_facts(native, &definition)
            .ok()
            .and_then(|facts| stash_stack(&definition, &facts))
            .map(|(maximum, _)| maximum)
    };
    Ok(StashRow {
        handle: row
            .try_get::<Vec<u8>, _>("handle")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        definition_key: definition.production_key,
        definition_revision: definition.revision_ref,
        quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        migration_required,
        marketable: None,
        stack_maximum,
    })
}

pub(super) async fn read_conversion_receipt(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    wire: Option<(u32, &[u8])>,
    internal_intent: Option<&[u8]>,
) -> Result<Option<CommandReceipt>, DurabilityError> {
    let previous = sqlx::query(
        "SELECT uuid_send(r.transaction_id) AS transaction, uuid_send(r.character_id) AS character,
            r.intent, r.wire_intent, r.command_type, r.original_fence, r.outcome,
            (r.batch_ordinal=0 AND r.container_ordinal=0) AS primary_receipt,
            CASE WHEN r.action=2 THEN COALESCE((
                SELECT sum(e.amount)::bigint FROM game_character_stash_operations batch
                JOIN game_character_stash_entries e USING(transaction_id)
                WHERE (batch.game_session_id,batch.command_id)=(r.game_session_id,r.command_id)
                  AND batch.container_ordinal=r.container_ordinal
                  AND batch.command_type IS NOT DISTINCT FROM r.command_type
            ),0) ELSE 0 END AS stowed
         FROM game_character_stash_operations r
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric
         ORDER BY r.batch_ordinal,r.container_ordinal LIMIT 1",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(previous) = previous else {
        return Ok(None);
    };

    let stored_wire = previous.try_get::<Option<Vec<u8>>, _>("wire_intent")?;
    let stored_fence = previous.try_get::<Option<Vec<u8>>, _>("original_fence")?;
    if !previous.try_get::<bool, _>("primary_receipt")?
        || previous.try_get::<Vec<u8>, _>("character")? != fence.character_id.as_bytes()
        || stored_fence.as_deref() != Some(encode_receipt_fence(fence).as_slice())
        || previous.try_get::<Option<i64>, _>("command_type")?
            != wire.map(|(command_type, _)| i64::from(command_type))
        || stored_wire.as_deref() != wire.map(|(_, payload)| payload)
        || (wire.is_none()
            && Some(previous.try_get::<Vec<u8>, _>("intent")?.as_slice()) != internal_intent)
    {
        return Ok(Some(CommandReceipt::Stale));
    }
    let outcome = outcome_from_code(previous.try_get("outcome")?)?;
    if internal_intent.is_none()
        && wire.is_some_and(|(kind, _)| {
            kind == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
        })
    {
        let intent: Vec<u8> = previous.try_get("intent")?;
        let action = decode_stash_intent(&intent)
            .map_err(|_| DurabilityError::InvalidStoredState)?
            .action;
        let StashAction::Withdraw { amount, .. } = action else {
            return Err(DurabilityError::InvalidStoredState);
        };
        return Ok(Some(CommandReceipt::DepotStash(outcome, amount)));
    }
    Ok(Some(CommandReceipt::Stash(StashReceipt {
        transaction: previous
            .try_get::<Vec<u8>, _>("transaction")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        outcome,
        stowed_quantity: u32::try_from(previous.try_get::<i64, _>("stowed")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    })))
}

pub(super) async fn lock_stash_command(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
) -> Result<(), DurabilityError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:stash:' || encode($1,'hex') || ':' || $2,0))")
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl DurabilityRoot {
    pub async fn probe_stash_receipt(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        if key.command.game_session_id() != fence.game_session_id
            || !matches!(
                key.command_type,
                COMMAND_TYPE_STASH_INTENT
                    | oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
            )
            || key.payload.len() > oteryn_protocol_oteryn::world_object::MAX_USE_INTENT_BYTES
        {
            return Ok(None);
        }
        let payload = key.payload.to_vec();
        let command = key.command;
        let command_type = key.command_type;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    lock_stash_command(&mut tx, command).await?;
                    let receipt = read_conversion_receipt(
                        &mut tx,
                        fence,
                        command,
                        Some((command_type, &payload)),
                        None,
                    )
                    .await?;
                    finish_receipt_read(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
            .map_err(receipt_read_error)
    }

    /// Read the original mutation before projecting any page on the successor.
    pub async fn read_stash_conversion_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: &[u8],
    ) -> Result<Option<StashReceipt>, DurabilityError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let wire = wire.to_vec();
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_stash_command(&mut tx, command).await?;
                    let receipt = match read_conversion_receipt(
                        &mut tx,
                        fence,
                        command,
                        Some((COMMAND_TYPE_STASH_INTENT, &wire)),
                        None,
                    )
                    .await?
                    {
                        Some(CommandReceipt::Stash(receipt)) => Some(receipt),
                        Some(_) => return Err(DurabilityError::InvalidStoredState),
                        None => None,
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
    }

    /// One bounded page, including incompatible revisions so stored value never disappears.
    pub async fn read_stash_page(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character: crate::domain::CharacterId,
        page: u32,
        native: &NativeGameplayState,
    ) -> Result<(Vec<StashRow>, bool), DurabilityError> {
        if page > MAX_STASH_PAGE {
            return Err(DurabilityError::InvalidStoredState);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let mut context = native;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context,move |holder,deadline,native|Box::pin(async move {
            let mut tx=super::db::begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&record).await?;
            let rows=sqlx::query("SELECT uuid_send(b.last_entry_id) AS handle,b.definition_key,b.definition_revision,b.quantity FROM game_character_stash_balances b JOIN game_character_roots r USING(character_id,world_id) WHERE b.character_id=encode($1,'hex')::uuid AND b.quantity>0 AND r.lifecycle=1 ORDER BY b.definition_key COLLATE \"C\",b.definition_revision COLLATE \"C\" LIMIT 33 OFFSET $2")
                .bind(character.as_bytes().as_slice()).bind(i64::from(page)*32).fetch_all(&mut *tx).await?;
            let more=rows.len()>32;
            let rows=rows.into_iter().take(32).map(|row| stash_row(native, row)).collect::<Result<Vec<_>, DurabilityError>>()?;
            finish_receipt_read(tx,deadline).await?;
            Ok((rows,more))
        })).await
    }

    /// Serialize against concurrent retries, then plan and commit one conversion or refusal.
    /// The route performs its independent receipt probe before consulting live state.
    #[allow(clippy::too_many_arguments)]
    pub async fn stash_conversion<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: StashRequest,
        native: &NativeGameplayState,
        content: &C,
    ) -> Result<StashReceipt, DurabilityError> {
        self.stash_conversion_at(
            permit, recovery, node, fence, request, native, content, None, None,
        )
        .await
    }

    /// Steward service extends the native stash owner with a closed named-House admission.
    #[allow(clippy::too_many_arguments)]
    pub async fn hireling_stash_conversion<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: StashRequest,
        native: &NativeGameplayState,
        content: &C,
        origin_channel: crate::foundation::ChannelId,
        hireling_id: [u8; 16],
    ) -> Result<StashReceipt, DurabilityError> {
        self.stash_conversion_at(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            Some((origin_channel, hireling_id)),
            None,
        )
        .await
    }

    /// A locker interaction may also name a visible stack in the pinned map.
    #[allow(clippy::too_many_arguments)]
    pub async fn stash_conversion_with_ground<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: StashRequest,
        native: &NativeGameplayState,
        content: &C,
        ground: super::item_loop_move::LoopGround,
    ) -> Result<StashReceipt, DurabilityError> {
        self.stash_conversion_at(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            None,
            Some(ground),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn stash_conversion_at<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: StashRequest,
        native: &NativeGameplayState,
        content: &C,
        hireling: Option<(crate::foundation::ChannelId, [u8; 16])>,
        ground: Option<super::item_loop_move::LoopGround>,
    ) -> Result<StashReceipt, DurabilityError> {
        let intent =
            encode_stash_intent(request.intent).map_err(|_| DurabilityError::InvalidStoredState)?;
        if request.command.game_session_id() != fence.game_session_id
            || request.intent.action == StashAction::Browse
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (native, content, permit);
        let pass = self
            .issue_semantic_pass_in_turn()
            .await
            .map_err(|error| match error {
                DurabilityError::RootTaskFailed => DurabilityError::Unavailable,
                error => error,
            })?;
        pass.run_before_pool_return(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &record).await?;
                lock_stash_command(&mut tx, request.command).await?;
                if let Some(previous) = read_conversion_receipt(
                    &mut tx,
                    fence,
                    request.command,
                    request
                        .wire
                        .as_ref()
                        .map(|(kind, bytes)| (*kind, bytes.as_slice())),
                    Some(&intent),
                )
                .await?
                {
                    finish_receipt_read(tx, deadline).await?;
                    return match previous {
                        CommandReceipt::Stash(receipt) => Ok(receipt),
                        _ => Err(DurabilityError::InvalidStoredState),
                    };
                }
                if let Some((origin, _)) = hireling {
                    context
                        .2
                        .check_channel(fence.runtime_scope.world_id(), origin)?;
                } else {
                    context.2.check_scope(fence.runtime_scope)?;
                }
                let channel = if let Some((origin, id)) = hireling {
                    super::db::lock_admission_relations(&mut tx).await?;
                    if !super::house_hireling::fence::assert_house_inventory_fence(
                        &mut tx,
                        &node,
                        &fence,
                        *origin.as_bytes(),
                    )
                    .await?
                        || !super::house_hireling::food::service_in_transaction(
                            &mut tx,
                            &fence,
                            id,
                            Some(1003),
                        )
                        .await?
                    {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    origin
                } else {
                    assert_current_equipment_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        Some(request.command),
                        context.1.loop_content_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    scope_of(&fence)
                        .map_err(|_| DurabilityError::InvalidStoredState)?
                        .1
                };
                let house_key = if hireling.is_some() {
                    Some(super::house_hireling::audit::read_key(&mut tx, &fence).await?)
                } else {
                    None
                };
                if context.1.loop_content_digest() != context.0.source_digest() {
                    return Err(DurabilityError::Unavailable);
                }
                let writer = StashWriter {
                    permit: context.2,
                    fence,
                    channel,
                    request: &request,
                    intent: &intent,
                    house_key: house_key.as_deref(),
                };
                let receipt = if request.intent.action.needs_stash_actions()
                    && request.access_refusal.is_none()
                {
                    match stow::select(&mut tx, fence, &request, context.0, context.1).await? {
                        Ok(batches) => apply_batch(&mut tx, &writer, batches).await?,
                        Err(outcome) => writer.write(&mut tx, Err(outcome), 0, 0).await?,
                    }
                } else {
                    let from_ground = match ground.as_ref() {
                        Some(at) => {
                            ground::ground_plan(&mut tx, fence, &request, context.0, context.1, at)
                                .await?
                        }
                        None => None,
                    };
                    let planned = match from_ground {
                        Some(planned) => planned,
                        None => plan(&mut tx, fence, &request, context.0, context.1, None).await?,
                    };
                    writer.write(&mut tx, planned, 0, 0).await?
                };
                if receipt.outcome == StashOutcome::Committed {
                    let action = if matches!(request.intent.action, StashAction::Withdraw { .. }) {
                        CommittedAction::StashWithdrawal
                    } else {
                        CommittedAction::StashDeposit
                    };
                    super::quest_state::committed_actions::advance(
                        &mut tx,
                        fence.character_id,
                        request.command,
                        action,
                    )
                    .await?;
                }
                super::db::house_command_commit_issued(request.command);
                super::db::commit_semantic_transaction(tx, deadline).await?;
                Ok(receipt)
            })
        })
        .await
        .finish_receipted_write()
        .await
    }
}

struct StashWriter<'a> {
    permit: &'a super::spell_owner_commit::SpellLanePermit,
    fence: CurrentCharacterItemFence,
    channel: crate::foundation::ChannelId,
    request: &'a StashRequest,
    intent: &'a [u8],
    house_key: Option<&'a str>,
}

impl StashWriter<'_> {
    async fn write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        planned: Result<Plan, StashOutcome>,
        batch_ordinal: i16,
        container_ordinal: i16,
    ) -> Result<StashReceipt, DurabilityError> {
        if planned
            .as_ref()
            .is_ok_and(|plan| plan.lines.len() > withdrawal::CHUNK_SIZE as usize)
        {
            let plan = planned.map_err(|_| DurabilityError::InvalidStoredState)?;
            if !matches!(self.request.intent.action, StashAction::Withdraw { .. })
                || batch_ordinal != 0
                || container_ordinal != 0
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            withdrawal::commit(tx, self, plan).await
        } else {
            self.write_chunk(tx, planned, batch_ordinal, container_ordinal)
                .await
        }
    }
    async fn write_chunk(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        planned: Result<Plan, StashOutcome>,
        batch_ordinal: i16,
        container_ordinal: i16,
    ) -> Result<StashReceipt, DurabilityError> {
        let fence = self.fence;
        let (transaction,event,occurred):(String,String,i64)=sqlx::query_as("SELECT game_character_uuid_v7()::text,game_character_uuid_v7()::text,(extract(epoch FROM clock_timestamp())*1000)::bigint").fetch_one(&mut **tx).await?;
        let outcome = match &planned {
            Ok(_) => StashOutcome::Committed,
            Err(outcome) => *outcome,
        };
        let action = if self.request.intent.action.stow_handle().is_some() {
            2_i16
        } else {
            3
        };
        let stowed_quantity = if action == 2 {
            planned.as_ref().map(|p| p.amount).unwrap_or(0)
        } else {
            0
        };
        let envelope = match &planned {
            Ok(plan) => Some(audit::encode(
                fence,
                self.channel,
                self.request,
                plan,
                &transaction,
                &event,
                occurred,
                self.house_key,
            )?),
            Err(_) => None,
        };
        let world = fence.runtime_scope.world_id();
        sqlx::query("INSERT INTO game_character_stash_operations(transaction_id,game_session_id,command_id,character_id,world_id,intent,action,outcome,event_id,occurred_at,envelope_sha256,house_key,house_scope_ownership_generation,batch_ordinal,container_ordinal,original_fence,wire_intent,command_type) VALUES($1::uuid,encode($2,'hex')::uuid,$3::text::numeric,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6,$7,$8,$9::uuid,$10,sha256($11),$12,$13::text::numeric,$14,$15,$16,$17,$18)")
            .bind(&transaction).bind(fence.game_session_id.as_bytes().as_slice()).bind(self.request.command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(self.intent).bind(action).bind(outcome as i16).bind(envelope.as_ref().map(|_|event.as_str())).bind(occurred).bind(envelope.as_deref())
            .bind(self.house_key).bind(self.house_key.map(|_|fence.scope_ownership_generation.get().to_string())).bind(batch_ordinal).bind(container_ordinal).bind(encode_receipt_fence(fence)).bind(self.request.wire.as_ref().map(|(_, bytes)| bytes.as_slice())).bind(self.request.wire.as_ref().map(|(kind, _)| i64::from(*kind))).execute(&mut **tx).await?;
        if let Ok(plan) = planned {
            apply(tx, self.permit, fence, &plan, action, &transaction).await?;
            let envelope = envelope.ok_or(DurabilityError::InvalidStoredState)?;
            sqlx::query("INSERT INTO game_character_stash_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,event_type_id,schema_revision,retention_profile_id,world_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state) VALUES($1::uuid,$2::uuid,1,1,9,1,'ECONOMY_LEDGER_RETENTION_V1',encode($3,'hex')::uuid,$4,$4+2592000000,$5,sha256($5),1)")
                .bind(&event).bind(&transaction).bind(world.as_bytes().as_slice()).bind(occurred).bind(envelope).execute(&mut **tx).await?;
        }
        Ok(StashReceipt {
            transaction: uuid_text(&transaction)?,
            outcome,
            stowed_quantity,
        })
    }
}

async fn apply_batch(
    tx: &mut Transaction<'_, Postgres>,
    writer: &StashWriter<'_>,
    batches: Vec<Vec<stow::StowInput>>,
) -> Result<StashReceipt, DurabilityError> {
    sqlx::query("SAVEPOINT stash_batch")
        .execute(&mut **tx)
        .await?;
    let mut primary: Option<StashReceipt> = None;
    for (ordinal, inputs) in batches.into_iter().enumerate() {
        let planned = stow::plan(tx, writer.fence, inputs).await?;
        if let Err(refusal) = planned {
            sqlx::query("ROLLBACK TO SAVEPOINT stash_batch")
                .execute(&mut **tx)
                .await?;
            return writer.write(tx, Err(refusal), 0, 0).await;
        }
        let receipt = writer
            .write(
                tx,
                planned,
                i16::try_from(ordinal).map_err(|_| DurabilityError::InvalidStoredState)?,
                0,
            )
            .await?;
        // Verify this balance predecessor before a subsequent chunk can advance it.
        // Everything remains in the same transaction and rolls back on any refusal.
        sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
            .execute(&mut **tx)
            .await?;
        sqlx::query("SET CONSTRAINTS ALL DEFERRED")
            .execute(&mut **tx)
            .await?;
        if let Some(primary) = &mut primary {
            primary.stowed_quantity = primary
                .stowed_quantity
                .checked_add(receipt.stowed_quantity)
                .filter(|quantity| *quantity <= MAX_STASH_STOW_UNITS)
                .ok_or(DurabilityError::InvalidStoredState)?;
        } else {
            primary = Some(receipt);
        }
    }
    primary.ok_or(DurabilityError::InvalidStoredState)
}

fn outcome_from_code(code: i16) -> Result<StashOutcome, DurabilityError> {
    Ok(match code {
        2 => StashOutcome::Committed,
        3 => StashOutcome::NoLocker,
        4 => StashOutcome::Stale,
        5 => StashOutcome::NoRoom,
        6 => StashOutcome::NoBackpack,
        7 => StashOutcome::Overweight,
        8 => StashOutcome::Unsupported,
        9 => StashOutcome::Rejected,
        10 => StashOutcome::PremiumRequired,
        11 => StashOutcome::AmountLimit,
        12 => StashOutcome::Insufficient,
        _ => return Err(DurabilityError::InvalidStoredState),
    })
}

async fn plan<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    request: &StashRequest,
    native: &NativeGameplayState,
    content: &C,
    batch_source: Option<&sqlx::postgres::PgRow>,
) -> Result<Result<Plan, StashOutcome>, DurabilityError> {
    macro_rules! refuse {
        ($outcome:ident) => {
            return Ok(Err(StashOutcome::$outcome))
        };
    }
    if let Some(refusal) = request.access_refusal {
        return Ok(Err(refusal));
    }
    let world = fence.runtime_scope.world_id();
    let bag=sqlx::query("SELECT uuid_send(s.item_instance_id) AS parent,i.definition_family,i.definition_production_key,i.definition_revision_ref FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid AND i.lifecycle=1")
        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(bag) = bag else { refuse!(NoBackpack) };
    let mut parent: Vec<u8> = bag.try_get("parent")?;
    // The root fence serializes the carried graph; item locks are always UUID ordered.
    sqlx::query("SELECT item_instance_id FROM game_item_instances WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id FOR UPDATE")
        .bind(&parent).bind(request.source.unwrap_or([0;16]).as_slice()).fetch_all(&mut **tx).await?;
    let stow = matches!(request.intent.action, StashAction::Stow(_));
    let mut nested = false;
    let standalone;
    let (definition, amount, source) = match request.intent.action {
        StashAction::Stow(_) => {
            if !request.row_open {
                refuse!(Stale);
            }
            let Some(source) = request.source else {
                refuse!(Stale)
            };
            let source = if let Some(row) = batch_source {
                parent = row.try_get("parent")?;
                nested = row.try_get("nested")?;
                row
            } else {
                standalone=sqlx::query("SELECT i.definition_family,i.definition_production_key AS definition_key,i.definition_revision_ref AS definition_revision,i.quantity,to_jsonb(i) AS before_item,e.placement_ordinal::text AS ordinal,i.item_instance_id::text AS item, NOT EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_tiers WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules WHERE item_instance_id=i.item_instance_id) AS plain FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND e.character_id=encode($2,'hex')::uuid AND e.parent_item_instance_id=encode($3,'hex')::uuid AND i.world_id=encode($4,'hex')::uuid AND e.world_id=i.world_id AND i.lifecycle=1")
                .bind(source.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(&parent).bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
                let Some(row) = standalone.as_ref() else {
                    refuse!(Stale)
                };
                row
            };
            if !source.try_get::<bool, _>("plain")?
                || source.try_get::<String, _>("definition_family")? != "Item"
            {
                refuse!(Unsupported);
            }
            let def = definition(source)?;
            let quantity = u32::try_from(source.try_get::<i64, _>("quantity")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            (def, quantity, Some(source))
        }
        StashAction::Withdraw { row, amount } => {
            if !request.row_open {
                refuse!(Stale);
            }
            let row=sqlx::query("SELECT definition_key,definition_revision FROM game_character_stash_balances WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND last_entry_id=encode($3,'hex')::uuid AND quantity>0")
                .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(row.as_slice()).fetch_optional(&mut **tx).await?;
            let Some(row) = row else { refuse!(Stale) };
            (definition(&row)?, amount, None)
        }
        StashAction::Browse
        | StashAction::StowQuantity { .. }
        | StashAction::StowMatching(_)
        | StashAction::StowContents(_) => refuse!(Rejected),
    };
    if !stowable(native, &definition) {
        refuse!(Unsupported);
    }
    let Some(facts) = content.loop_facts(&definition) else {
        refuse!(Unsupported)
    };
    let Some((maximum, stackable)) = stash_stack(&definition, &facts) else {
        refuse!(Unsupported);
    };
    if stow && !stackable {
        refuse!(Unsupported);
    }
    if (stow && amount > maximum) || (!stow && amount > MAX_STASH_OUTPUTS * maximum) {
        refuse!(AmountLimit);
    }
    let mut destinations = Vec::new();
    let outputs = if stow { 0 } else { amount.div_ceil(maximum) };
    if !stow {
        let bag_definition = TypedDefinitionRef {
            family: bag.try_get("definition_family")?,
            production_key: bag.try_get("definition_production_key")?,
            revision_ref: bag.try_get("definition_revision_ref")?,
        };
        let capacity = content
            .loop_facts(&bag_definition)
            .and_then(|f| f.container_capacity)
            .unwrap_or(0)
            .min(20);
        let Some(slots) = withdrawal::slots(
            tx,
            &parent,
            world.as_bytes(),
            capacity as usize,
            outputs as usize,
            content,
        )
        .await?
        else {
            refuse!(NoRoom);
        };
        destinations = slots;
        let Some(weight) = facts.weight else {
            refuse!(Unsupported)
        };
        let carried = match carried_weight(tx, fence.character_id, *world.as_bytes(), content).await
        {
            Ok(weight) => weight,
            Err(super::item_loop_move::LoopError::Refused(_)) => refuse!(Unsupported),
            Err(super::item_loop_move::LoopError::Database(error)) => return Err(error.into()),
            Err(super::item_loop_move::LoopError::Durability(error)) => return Err(error),
        };
        let capacity =
            read_derived_transfer_capacity_centi_oz(tx, fence.character_id, content).await?;
        if carried
            .checked_add(u64::from(weight) * u64::from(amount))
            .is_none_or(|total| total > capacity)
        {
            refuse!(Overweight);
        }
    }
    // The balance is last in the lock order, after root, items and backpack slot.
    // Slot rows are INSERT/DELETE only and the runtime has no UPDATE on them: lock the slot's item row.
    sqlx::query("SELECT s.item_instance_id FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid FOR UPDATE OF i").bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let (before, previous) = balance(tx, fence, &definition).await?;
    if !stow && i64::from(amount) > before {
        refuse!(Insufficient);
    }
    if stow && let Err(refusal) = check_stow_capacity(before, amount) {
        return Ok(Err(refusal));
    }
    let mut lines = Vec::new();
    if let Some(source) = source {
        lines.push(json!({"item":source.try_get::<String,_>("item")?,"count":amount,"nested":nested,"ordinal":source.try_get::<String,_>("ordinal")?,"before":source.try_get::<Value,_>("before_item")?}));
    } else {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT game_character_uuid_v7()::text FROM generate_series(1,$1::integer)",
        )
        .bind(outputs as i32)
        .fetch_all(&mut **tx)
        .await?;
        if ids.len() != destinations.len() {
            return Err(DurabilityError::InvalidStoredState);
        }
        for (i, (item, (bag, ordinal))) in (0u32..).zip(ids.into_iter().zip(destinations)) {
            lines.push(json!({"item":item,"count":(amount-i*maximum).min(maximum),"ordinal":ordinal.to_string(),"nested":bag!=parent,"parent":bag}));
        }
    }
    let entry = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
        .fetch_one(&mut **tx)
        .await?;
    Ok(Ok(Plan {
        definition,
        entry,
        amount,
        before,
        previous,
        parent,
        lines,
    }))
}

async fn balance(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    definition: &TypedDefinitionRef,
) -> Result<(i64, Option<String>), DurabilityError> {
    let world = fence.runtime_scope.world_id();
    let balance=sqlx::query("SELECT quantity,last_entry_id::text AS previous FROM game_character_stash_balances WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND definition_key=$3 AND definition_revision=$4 FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).fetch_optional(&mut **tx).await?;
    Ok(if let Some(balance) = balance {
        (
            balance.try_get::<i64, _>("quantity")?,
            Some(balance.try_get::<String, _>("previous")?),
        )
    } else {
        (0, None)
    })
}

fn check_stow_capacity(before: i64, amount: u32) -> Result<(), StashOutcome> {
    if before + i64::from(amount) > i64::from(MAX_STASH_UNITS) {
        return Err(StashOutcome::AmountLimit);
    }
    Ok(())
}

async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    permit: &super::spell_owner_commit::SpellLanePermit,
    fence: CurrentCharacterItemFence,
    plan: &Plan,
    action: i16,
    transaction: &str,
) -> Result<(), DurabilityError> {
    let world = fence.runtime_scope.world_id();
    // A ground removal takes advisory key 33. Require the exact scope lane
    // before any conversion writes, including for a nested ground source.
    if plan.lines.iter().any(|line| line.get("ground").is_some()) {
        permit.check_scope(fence.runtime_scope)?;
    }
    let entry = &plan.entry;
    let after = plan.before
        + if action == 2 {
            i64::from(plan.amount)
        } else {
            -i64::from(plan.amount)
        };
    sqlx::query("INSERT INTO game_character_stash_entries(entry_id,transaction_id,character_id,world_id,definition_key,definition_revision,amount,quantity_before,quantity_after,previous_entry_id) VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,$6,$7,$8,$9,$10::uuid)")
        .bind(entry).bind(transaction).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&plan.definition.production_key).bind(&plan.definition.revision_ref).bind(i64::from(plan.amount)).bind(plan.before).bind(after).bind(plan.previous.as_deref()).execute(&mut **tx).await?;
    for (position, line) in plan.lines.iter().enumerate() {
        let parent = line
            .get("parent")
            .map(|parent| serde_json::from_value::<Vec<u8>>(parent.clone()))
            .transpose()
            .map_err(|_| DurabilityError::InvalidStoredState)?;

        sqlx::query("INSERT INTO game_character_stash_item_lines(transaction_id,ordinal,item_instance_id,definition_key,definition_revision,quantity,direction,parent_item_instance_id,placement_ordinal,before_item,ground_before,ground_actor) VALUES($1::uuid,$2,($3->>'item')::uuid,$4,$5,($3->>'count')::bigint,$6,encode($7,'hex')::uuid,($3->>'ordinal')::numeric,$8,$3->'ground',decode($3->>'actor','hex'))")
            .bind(transaction).bind(i16::try_from(position+1).map_err(|_|DurabilityError::InvalidStoredState)?).bind(line).bind(&plan.definition.production_key).bind(&plan.definition.revision_ref).bind(if action==2 {1_i16}else{2}).bind(parent.as_deref().unwrap_or(&plan.parent)).bind(line.get("before")).execute(&mut **tx).await?;
    }
    if plan.previous.is_none() {
        sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6::uuid)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&plan.definition.production_key).bind(&plan.definition.revision_ref).bind(after).bind(entry).execute(&mut **tx).await?;
    } else {
        sqlx::query("UPDATE game_character_stash_balances SET quantity=$5,last_entry_id=$6::uuid WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND definition_key=$3 AND definition_revision=$4")
            .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&plan.definition.production_key).bind(&plan.definition.revision_ref).bind(after).bind(entry).execute(&mut **tx).await?;
    }
    for line in &plan.lines {
        if action == 2 {
            let retired: bool = sqlx::query_scalar("UPDATE game_item_instances SET quantity=quantity-($1->>'count')::bigint,
                lifecycle=CASE WHEN quantity=($1->>'count')::bigint THEN 2 ELSE 1 END,last_transaction_id=$2::uuid
                WHERE item_instance_id=($1->>'item')::uuid RETURNING lifecycle=2")
                .bind(line).bind(transaction).fetch_one(&mut **tx).await?;
            if retired {
                let removed = if line.get("ground").is_some() && line["nested"] == false {
                    sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=($1->>'item')::uuid AND to_jsonb(game_item_ground_locations)=$1->'ground'")
                     .bind(line).execute(&mut **tx).await?
                } else if line["nested"] == true {
                    sqlx::query("DELETE FROM game_item_nested_entries WHERE item_instance_id=($1->>'item')::uuid")
                        .bind(line).execute(&mut **tx).await?
                } else {
                    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=($1->>'item')::uuid")
                        .bind(line).execute(&mut **tx).await?
                };
                if removed.rows_affected() != 1 {
                    return Err(DurabilityError::InvalidStoredState);
                }
            }
        } else {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,($1->>'count')::bigint,1,$5::uuid)")
                .bind(line).bind(world.as_bytes().as_slice()).bind(&plan.definition.production_key).bind(&plan.definition.revision_ref).bind(transaction).execute(&mut **tx).await?;
            if line["nested"] == true {
                let bag = serde_json::from_value::<Vec<u8>>(line["parent"].clone())
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,($1->>'ordinal')::numeric,$4::uuid)")
      .bind(line).bind(world.as_bytes().as_slice()).bind(&bag).bind(transaction).execute(&mut **tx).await?;
            } else {
                sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,($1->>'ordinal')::numeric,$5::uuid)")
                .bind(line).bind(world.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(&plan.parent).bind(transaction).execute(&mut **tx).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stash_stow_uses_the_per_balance_unit_limit() {
        let limit = i64::from(MAX_STASH_UNITS);
        assert_eq!(check_stow_capacity(limit - 100, 100), Ok(()));
        assert_eq!(
            check_stow_capacity(limit - 99, 100),
            Err(StashOutcome::AmountLimit)
        );
    }

    #[test]
    fn historical_premium_refusal_remains_replayable() {
        assert!(matches!(
            outcome_from_code(10),
            Ok(StashOutcome::PremiumRequired)
        ));
    }
}

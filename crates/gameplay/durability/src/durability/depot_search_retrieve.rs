//! Depot search retrieval: one command moves every matching depot or Inbox item, nested
//! entries included, into the main backpack as a batch of the item loop's conserved moves.
//! Canary 52550d5e `src/creatures/players/player.cpp:10813` retrieveAllItemsFromDepotSearch:
//! the items found by `requestDepotSearchItem` (:10763, ContainerIterator, nested included)
//! move until the inventory has no room, and what does not fit stays.
use super::*;
use crate::domain::premium::PremiumGate;
use crate::durability::character_equipment::observe_equipment_replay;
use crate::durability::quest_state::collect_outcome::{
    RecoverableCollectReceipt, prepare_recovered_collect,
};
use crate::durability::store::{StoreClaimSource, claim_source_in_transaction};

/// The CHECK bound of a child loop receipt's batch ordinal (migration 0227).
const RETRIEVE_ITEMS_MAX: i64 = 1280;

/// The terminal outcome of one retrieval command, also its replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepotSearchRetrieval {
    /// Units moved into the backpack; zero when nothing fit.
    Retrieved(u32),
    /// Nothing of the definition is held in depot or Inbox custody.
    NotFound,
}

/// The stored outcome of one command 182, from whichever owner committed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepotSearchReceipt {
    /// A supply-stash withdrawal of this amount.
    Stash(oteryn_protocol_oteryn::stash::StashOutcome, u32),
    /// A batch of depot and Inbox items.
    Custody(DepotSearchRetrieval),
}

/// The owner of the item nested at any depth under a Character's depot or Inbox root, the
/// Store Gold Pouch excluded (its coins are already carried).
pub(super) async fn custody_owner(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
) -> LoopResult<Option<[u8; 16]>> {
    let owner: Option<String> =
        sqlx::query_scalar("SELECT game_depot_search_custody_owner(encode($1,'hex')::uuid)::text")
            .bind(item.as_slice())
            .fetch_one(&mut **tx)
            .await?;
    optional_uuid(owner)
}

struct Candidate {
    item: [u8; 16],
    quantity: u32,
    depot: Option<(u16, u8)>,
    path: Vec<[u8; 16]>,
}

enum Retrieval {
    Definition {
        client_id: u32,
        all: bool,
        wire: Option<Vec<u8>>,
    },
    StoreItem {
        item: [u8; 16],
        delivery: [u8; 16],
        operation: [u8; 16],
        wire: Vec<u8>,
    },
    MailRoot([u8; 16]),
}

pub(in crate::durability) fn mail_receipt_binding(mut item: [u8; 16]) -> Option<[u8; 16]> {
    if item[6] >> 4 != 7 {
        return None;
    }
    // Distinguish exact mail UUIDv7 requests from store UUIDs and five-byte depot keys.
    item[6] &= 0x0f;
    Some(item)
}

impl DurabilityRoot {
    /// Command 182 retrieval from depot and Inbox custody. Replay returns the stored outcome.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_depot_search_retrieval<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        client_id: u32,
        all: bool,
    ) -> std::result::Result<
        std::result::Result<DepotSearchRetrieval, LoopMoveRefusal>,
        DurabilityError,
    > {
        self.commit_custody_retrieval(
            permit,
            recovery,
            node,
            fence,
            command,
            content,
            Retrieval::Definition {
                client_id,
                all,
                wire: None,
            },
        )
        .await
        .map(|result| result.map(|(retrieval, _)| retrieval))
    }

    /// Wire retrieval binds its immutable result to the original admission and bytes.
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing item-loop fence and content proof"
    )]
    pub async fn commit_depot_search_wire_retrieval<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        client_id: u32,
        all: bool,
        wire: &[u8],
    ) -> Result<Result<DepotSearchRetrieval, LoopMoveRefusal>, DurabilityError> {
        self.commit_custody_retrieval(
            permit,
            recovery,
            node,
            fence,
            command,
            content,
            Retrieval::Definition {
                client_id,
                all,
                wire: Some(wire.to_vec()),
            },
        )
        .await
        .map(|result| result.map(|(retrieval, _)| retrieval))
    }

    pub async fn probe_depot_search_retrieval(
        &self,
        key: super::super::command_replay::ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<DepotSearchRetrieval>, DurabilityError> {
        use super::super::command_replay::{encode_receipt_fence, finish_receipt_read};
        if key.command.game_session_id() != fence.game_session_id
            || key.command_type != oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
        {
            return Ok(None);
        }
        let wire = key.payload.to_vec();
        let command = key.command;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = super::super::db::begin_semantic_transaction(holder, deadline).await?;
            let row: Option<(bool, i64)> = sqlx::query_as(
                "SELECT found,retrieved FROM game_depot_search_retrieve_receipts
                 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                   AND character_id=encode($3,'hex')::uuid AND original_fence=$4 AND wire_intent=$5"
            ).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string())
                .bind(fence.character_id.as_bytes().as_slice()).bind(encode_receipt_fence(fence))
                .bind(wire).fetch_optional(&mut *tx).await?;
            let retrieval = match row {
                Some((true, amount)) => Some(DepotSearchRetrieval::Retrieved(
                    u32::try_from(amount).map_err(|_| DurabilityError::InvalidStoredState)?
                )),
                Some((false, _)) => Some(DepotSearchRetrieval::NotFound),
                None => None,
            };
            finish_receipt_read(tx, deadline).await?;
            Ok(retrieval)
        })).await
    }

    /// Recover the exact command 182, serializing with an in-flight COMMIT of either owner.
    /// `None` proves that the command committed nothing and no longer can.
    pub async fn read_depot_search_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: &[u8],
    ) -> Result<Option<DepotSearchReceipt>, DurabilityError> {
        use super::super::character_stash::{lock_stash_command, read_conversion_receipt};
        use super::super::command_replay::{CommandReceipt, encode_receipt_fence};
        use oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH;
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let wire = wire.to_vec();
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = super::super::db::begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &record).await?;
            lock_stash_command(&mut tx, command).await?;
            lock_loop_command(&mut tx, command).await?;
            let receipt = match read_conversion_receipt(
                &mut tx, fence, command, Some((COMMAND_TYPE_DEPOT_SEARCH, &wire)), None,
            ).await? {
                Some(CommandReceipt::DepotStash(outcome, amount)) => {
                    Some(DepotSearchReceipt::Stash(outcome, amount))
                }
                Some(_) => return Err(DurabilityError::InvalidStoredState),
                None => {
                    // A row of another request is a conflict, never an absent receipt.
                    let row: Option<(bool, i64, bool)> = sqlx::query_as(
                        "SELECT found,retrieved,
                                character_id=encode($3,'hex')::uuid
                                AND original_fence IS NOT DISTINCT FROM $4
                                AND wire_intent IS NOT DISTINCT FROM $5
                         FROM game_depot_search_retrieve_receipts
                         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric"
                    ).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string())
                        .bind(fence.character_id.as_bytes().as_slice()).bind(encode_receipt_fence(fence))
                        .bind(&wire).fetch_optional(&mut *tx).await?;
                    match row {
                        Some((true, retrieved, true)) => Some(DepotSearchReceipt::Custody(DepotSearchRetrieval::Retrieved(
                            u32::try_from(retrieved).map_err(|_| DurabilityError::InvalidStoredState)?
                        ))),
                        Some((false, _, true)) => Some(DepotSearchReceipt::Custody(DepotSearchRetrieval::NotFound)),
                        Some((_, _, false)) => return Err(DurabilityError::InvalidStoredState),
                        None => None,
                    }
                }
            };
            super::super::db::commit_semantic_read(tx, deadline).await?;
            Ok(receipt)
        })).await
    }

    /// Withdraw an exact delivered mail root through the existing fenced item-loop owner.
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing item-loop fence and content proof"
    )]
    pub async fn withdraw_mail_root<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        item: [u8; 16],
    ) -> Result<Result<DepotSearchRetrieval, LoopMoveRefusal>, DurabilityError> {
        self.commit_custody_retrieval(
            permit,
            recovery,
            node,
            fence,
            command,
            content,
            Retrieval::MailRoot(item),
        )
        .await
        .map(|result| result.map(|(retrieval, _)| retrieval))
    }

    /// Recover both successful withdrawals and the persisted no-room outcome.
    pub async fn read_mail_withdrawal_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
    ) -> Result<Option<DepotSearchRetrieval>, DurabilityError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let Some(binding) = mail_receipt_binding(item) else {
            return Ok(None);
        };
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_loop_command(&mut tx, command).await?;
                    let row: Option<(bool, i64)> = sqlx::query_as(
                        "SELECT found,retrieved FROM game_depot_search_retrieve_receipts
                 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                   AND character_id=encode($3,'hex')::uuid AND request=$4",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(binding.as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let outcome = match row {
                        Some((true, retrieved)) => Some(DepotSearchRetrieval::Retrieved(
                            u32::try_from(retrieved)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                        )),
                        Some((false, _)) => Some(DepotSearchRetrieval::NotFound),
                        None => None,
                    };
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(outcome)
                })
            })
            .await
    }

    /// Recover the exact Store command, serializing with an in-flight COMMIT.
    pub async fn read_store_inbox_retrieval_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        wire: &[u8],
    ) -> Result<Option<DepotSearchRetrieval>, DurabilityError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let binding = item;
        let wire = wire.to_vec();
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = super::super::db::begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &record).await?;
            lock_loop_command(&mut tx, command).await?;
            let row: Option<(bool, i64)> = sqlx::query_as(
                "SELECT found,retrieved FROM game_depot_search_retrieve_receipts
                 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                   AND character_id=encode($3,'hex')::uuid AND request=$4 AND original_fence=$5 AND wire_intent=$6"
            ).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string())
                .bind(fence.character_id.as_bytes().as_slice()).bind(binding.as_slice()).bind(super::super::command_replay::encode_receipt_fence(fence))
                .bind(&wire)
                .fetch_optional(&mut *tx).await?;
            let outcome = match row {
                Some((true, retrieved)) => Some(DepotSearchRetrieval::Retrieved(
                    u32::try_from(retrieved).map_err(|_| DurabilityError::InvalidStoredState)?
                )),
                Some((false, _)) => Some(DepotSearchRetrieval::NotFound),
                None => None,
            };
            super::super::db::commit_semantic_read(tx, deadline).await?;
            Ok(outcome)
        })).await
    }

    /// Resolve a lost Store Inbox acknowledgement under the original retrieval lock.
    pub async fn recover_store_inbox_claim(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        delivery: [u8; 16],
        operation: [u8; 16],
        item: [u8; 16],
    ) -> Result<Option<StoreClaimSource>, DurabilityError> {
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
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_loop_command(&mut tx, command).await?;
                    let bound =
                        store_claim_binding(&mut tx, fence, delivery, operation, item).await?;
                    let source = if bound {
                        claim_source_in_transaction(&mut tx, delivery).await?
                    } else {
                        None
                    };
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(source)
                })
            })
            .await
    }

    /// Claim one exact Store Inbox instance through the native retrieval transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "same authorities and native content as depot search"
    )]
    pub async fn commit_store_inbox_retrieval<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        item: [u8; 16],
        delivery: [u8; 16],
        wire: &[u8],
        operation: [u8; 16],
    ) -> std::result::Result<
        std::result::Result<Option<StoreClaimSource>, LoopMoveRefusal>,
        DurabilityError,
    > {
        self.commit_custody_retrieval(
            permit,
            recovery,
            node,
            fence,
            command,
            content,
            Retrieval::StoreItem {
                item,
                delivery,
                operation,
                wire: wire.to_vec(),
            },
        )
        .await
        .map(|result| result.map(|(_, source)| source))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "retrieval uses the existing fenced item owners"
    )]
    async fn commit_custody_retrieval<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        retrieval: Retrieval,
    ) -> std::result::Result<CustodyRetrievalResult, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        let claim = match &retrieval {
            Retrieval::StoreItem {
                delivery,
                operation,
                ..
            } => Some((*delivery, *operation)),
            _ => None,
        };
        let (request, key, all, exact_item, delivery, mail, wire) = match retrieval {
            Retrieval::Definition { client_id: 0, .. } => {
                return Ok(Err(LoopMoveRefusal::Rejected));
            }
            Retrieval::Definition {
                client_id,
                all,
                wire,
            } => {
                let mut request = client_id.to_be_bytes().to_vec();
                request.push(u8::from(all));
                (
                    request,
                    Some(format!("oteryn:item.tibia.i{client_id}")),
                    all,
                    None,
                    None,
                    false,
                    wire,
                )
            }
            Retrieval::StoreItem {
                item,
                delivery,
                wire,
                ..
            } => (
                item.to_vec(),
                None,
                false,
                Some(item),
                Some(delivery),
                false,
                Some(wire),
            ),
            Retrieval::MailRoot(item) => {
                let Some(binding) = mail_receipt_binding(item) else {
                    return Ok(Err(LoopMoveRefusal::Rejected));
                };
                (binding.to_vec(), None, false, Some(item), None, true, None)
            }
        };
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (permit, content);
        let wire_retrieval = wire.is_some() || delivery.is_some();
        let pass = self.issue_semantic_pass_in_turn().await?.run_before_pool_return(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (permit, content) = *context;
            let mut tx = super::super::db::begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &record).await?;
            lock_loop_command(&mut tx, command).await?;
            if let Some(row) = sqlx::query("SELECT character_id::text,request,found,retrieved,original_fence,wire_intent FROM game_depot_search_retrieve_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_optional(&mut *tx).await? {
                let exact_wire = if wire.is_some() {
                    row.try_get::<Option<Vec<u8>>, _>("wire_intent")? == wire
                        && row.try_get::<Option<Vec<u8>>, _>("original_fence")?
                            == Some(super::super::command_replay::encode_receipt_fence(fence))
                } else {
                    true
                };
                if uuid_text(row.try_get("character_id")?)? != *fence.character_id.as_bytes()
                    || row.try_get::<Vec<u8>,_>("request")? != request || !exact_wire {
                    tx.rollback().await?;
                    return Ok(Err(LoopMoveRefusal::Rejected));
                }
                let retrieved = u32::try_from(row.try_get::<i64,_>("retrieved")?).map_err(|_| DurabilityError::InvalidStoredState)?;
                let found: bool = row.try_get("found")?;
                if let Some(item) = exact_item.filter(|_| mail) {
                    let reconstruction = if found && retrieved > 0 {
                        prepare_recovered_collect(&mut tx, &fence, command,
                            RecoverableCollectReceipt::InboxWithdrawal(item)).await?
                    } else {
                        None
                    };
                    let digest = content.loop_content_digest();
                    let authority = if reconstruction.is_some() {
                        assert_current_equipment_in_transaction(
                            &mut tx, &record, &node, &fence, Some(command), digest,
                        ).await.map(|_| ())
                    } else {
                        observe_equipment_replay(&mut tx, &node, &fence, command, digest).await
                    };
                    if let Err(error) = authority {
                        tx.rollback().await?;
                        return loop_error(error.into()).map(Err);
                    }
                    if let Some(reconstruction) = reconstruction {
                        reconstruction.record(&mut tx, &fence, command).await?;
                    }
                }
                if wire.is_some() && delivery.is_none() {
                    super::super::command_replay::finish_receipt_read(tx, deadline).await?;
                    let result = if found { DepotSearchRetrieval::Retrieved(retrieved) }
                        else { DepotSearchRetrieval::NotFound };
                    return Ok(Ok((result, None)));
                }
                return finish_retrieval(tx, deadline, found, retrieved, delivery, command).await.map(Ok);
            }
            let attempt: LoopResult<(bool, u32)> = async {
                assert_current_equipment_in_transaction(&mut tx, &record, &node, &fence, Some(command), content.loop_content_digest()).await?;
                let (world, _) = scope_of(&fence).map_err(|_| LoopError::Refused(LoopMoveRefusal::Rejected))?;
                if let (Some((delivery, operation)), Some(item)) = (claim, exact_item) {
                    sqlx::query(
                        "INSERT INTO game_store_claim_operations(delivery_operation_id,claim_operation_id)
                         SELECT operation_id,encode($2,'hex')::uuid FROM store_delivery_receipts
                         WHERE operation_id=encode($1,'hex')::uuid
                           AND item_instance_id=encode($3,'hex')::uuid
                           AND character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid
                         ON CONFLICT DO NOTHING",
                    ).bind(delivery.as_slice()).bind(operation.as_slice()).bind(item.as_slice())
                        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice())
                        .execute(&mut *tx).await?;
                    if !store_claim_binding(&mut tx, fence, delivery, operation, item).await? {
                        return Err(LoopError::Refused(LoopMoveRefusal::Rejected));
                    }
                }
                // Roots in fixed order, then their nested entries; each row carries its ancestry,
                // so an entry inside an already moved match travels with it, never twice.
                let rows = if let Some(item) = exact_item.filter(|_| mail) {
                    sqlx::query("SELECT x.item_instance_id::text,0::int depth,NULL::int town_id,
                           NULL::smallint box_number,ARRAY[x.item_instance_id::text] path,i.quantity
                         FROM game_item_character_inbox_locations x
                         JOIN game_item_instances i USING(item_instance_id,world_id)
                         WHERE x.item_instance_id=encode($1,'hex')::uuid
                           AND x.character_id=encode($2,'hex')::uuid AND x.world_id=encode($3,'hex')::uuid
                           AND i.lifecycle=1
                           AND i.definition_family='Item' AND i.definition_production_key IN ($4,$5)").bind(item.as_slice())
                        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice())
                        .bind(oteryn_gameplay_items::mail::STAMPED_PARCEL_KEY)
                        .bind(oteryn_gameplay_items::mail::STAMPED_LETTER_KEY)
                        .fetch_all(&mut *tx).await?
                } else if let Some(item) = exact_item {
                    sqlx::query("SELECT x.item_instance_id::text,0::int depth,NULL::int town_id,
                        NULL::smallint box_number,ARRAY[x.item_instance_id::text] path,i.quantity
                        FROM game_item_character_inbox_locations x
                        JOIN game_item_instances i USING(item_instance_id)
                        JOIN store_delivery_receipts r ON r.item_instance_id=x.item_instance_id
                        WHERE x.item_instance_id=encode($1,'hex')::uuid
                          AND x.character_id=encode($2,'hex')::uuid AND x.world_id=encode($3,'hex')::uuid
                          AND r.character_id=x.character_id AND r.world_id=x.world_id AND i.lifecycle=1
                          AND NOT EXISTS (
                              SELECT 1 FROM store_delivery_receipts r
                              LEFT JOIN game_store_claim_operations c ON c.delivery_operation_id=r.operation_id
                              WHERE r.item_instance_id=x.item_instance_id AND (
                                  EXISTS(SELECT 1 FROM game_store_restore_conflicts f WHERE f.delivery_operation_id=r.operation_id)
                                  OR EXISTS(SELECT 1 FROM game_store_restore_conflicts f WHERE f.operation_id=c.claim_operation_id)
                              )
                          )")
                        .bind(item.as_slice()).bind(fence.character_id.as_bytes().as_slice())
                        .bind(world.as_bytes().as_slice()).fetch_all(&mut *tx).await?
                } else {
                    sqlx::query(r#"
                    WITH RECURSIVE roots AS (
                        SELECT d.item_instance_id, 4::smallint kind, d.town_id, d.box_number
                          FROM game_item_character_depot_locations d
                         WHERE d.character_id=encode($1,'hex')::uuid AND d.world_id=encode($2,'hex')::uuid
                        UNION ALL
                        SELECT x.item_instance_id, 6::smallint, NULL::int, NULL::smallint
                          FROM game_item_character_inbox_locations x JOIN game_item_instances p USING(item_instance_id)
                         WHERE x.character_id=encode($1,'hex')::uuid AND x.world_id=encode($2,'hex')::uuid
                           AND p.definition_production_key<>$5
                           -- An unclaimed Store delivery leaves the Inbox only through its CLAIM.
                           AND NOT EXISTS (
                               SELECT 1 FROM store_delivery_receipts r
                               LEFT JOIN game_store_claim_operations c ON c.delivery_operation_id=r.operation_id
                               WHERE r.item_instance_id=x.item_instance_id AND (
                                   c.delivery_operation_id IS NULL
                                   OR EXISTS(SELECT 1 FROM game_store_restore_conflicts f WHERE f.delivery_operation_id=r.operation_id)
                                   OR EXISTS(SELECT 1 FROM game_store_restore_conflicts f WHERE f.operation_id=c.claim_operation_id)
                               )
                           )
                    ), tree AS (
                        SELECT item_instance_id, kind, town_id, box_number, 0 depth, ARRAY[item_instance_id::text] path FROM roots
                        UNION ALL
                        SELECT n.item_instance_id, t.kind, t.town_id, t.box_number, t.depth+1, t.path||n.item_instance_id::text
                          FROM tree t JOIN game_item_nested_entries n ON n.parent_item_instance_id=t.item_instance_id
                         WHERE t.depth<16
                    )
                    SELECT t.item_instance_id::text, t.depth, t.town_id, t.box_number, t.path, i.quantity
                      FROM tree t JOIN game_item_instances i USING(item_instance_id)
                     WHERE i.lifecycle=1 AND i.world_id=encode($2,'hex')::uuid AND i.definition_family='Item'
                       AND i.definition_production_key=$3
                     ORDER BY t.kind, t.town_id, t.box_number, t.path
                     LIMIT $4"#)
                    .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&key).bind(RETRIEVE_ITEMS_MAX)
                    .bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch).fetch_all(&mut *tx).await?
                };
                let mut candidates = Vec::with_capacity(rows.len());
                for row in rows {
                    let town: Option<i32> = row.try_get("town_id")?;
                    let box_number: Option<i16> = row.try_get("box_number")?;
                    let depth: i32 = row.try_get("depth")?;
                    candidates.push(Candidate {
                        item: uuid_text(row.try_get("item_instance_id")?)?,
                        quantity: stored_u32(row.try_get("quantity")?)?,
                        depot: match (depth, town, box_number) {
                            (0, Some(town), Some(box_number)) => Some((
                                u16::try_from(town).map_err(|_| DurabilityError::InvalidStoredState)?,
                                u8::try_from(box_number).map_err(|_| DurabilityError::InvalidStoredState)?,
                            )),
                            _ => None,
                        },
                        path: row.try_get::<Vec<String>,_>("path")?.iter().map(|id| uuid_text(id)).collect::<Result<_,_>>()?,
                    });
                }
                if candidates.is_empty() {
                    return Ok((false, 0));
                }
                let mut moved: Vec<[u8; 16]> = Vec::new();
                let mut retrieved = 0_u32;
                for candidate in candidates {
                    if candidate.path.iter().any(|ancestor| moved.contains(ancestor)) {
                        continue;
                    }
                    let ordinal = i16::try_from(moved.len() + 1).map_err(|_| DurabilityError::InvalidStoredState)?;
                    let obtain = if exact_item.is_none() {
                        searched_destination(&mut tx, &fence, content, candidate.item).await?
                    } else {
                        None
                    };
                    let mut taken = false;
                    for destination in obtain.into_iter().chain([LoopDestination::MainBackpack]) {
                        taken = attempt_child(&mut tx, permit, &record, &node, &fence, command, content, &candidate, ordinal, destination).await?;
                        if taken {
                            break;
                        }
                    }
                    if !taken {
                        // The backpack is full or the Character overweight: the rest stays.
                        break;
                    }
                    moved.push(candidate.item);
                    retrieved = retrieved.saturating_add(candidate.quantity);
                    if !all {
                        break;
                    }
                }
                Ok((true, retrieved))
            }.await;
            match attempt {
                Ok((false, 0)) if mail => {
                    tx.rollback().await?;
                    Ok(Ok((DepotSearchRetrieval::NotFound, None)))
                }
                Ok((true, 0)) if delivery.is_some() => {
                    // Registration and inventory are part of the same claim. A capacity
                    // refusal rolls back both.
                    tx.rollback().await?;
                    Ok(Ok((DepotSearchRetrieval::Retrieved(0), None)))
                }
                Ok((false, 0)) if delivery.is_some() => {
                    let claimed = delivery.ok_or(DurabilityError::InvalidStoredState)?;
                    // A concurrent successful move can be replayed. A claim that finds
                    // nothing and no source writes its NotFound receipt, so a lost COMMIT
                    // acknowledgement replays the refusal (#3859 receipt contract).
                    match claim_source_in_transaction(&mut tx, claimed).await? {
                        Some(source) => {
                            super::super::db::commit_semantic_transaction(tx, deadline).await?;
                            Ok(Ok((DepotSearchRetrieval::Retrieved(0), Some(source))))
                        }
                        None => {
                            sqlx::query("INSERT INTO game_depot_search_retrieve_receipts(game_session_id,command_id,character_id,request,found,retrieved,original_fence,wire_intent) VALUES(encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4,$5,$6,$7,$8)")
                                .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice())
                                .bind(&request).bind(false).bind(0_i64)
                                .bind(wire_retrieval.then(|| super::super::command_replay::encode_receipt_fence(fence)))
                                .bind(wire.as_deref()).execute(&mut *tx).await?;
                            finish_retrieval(tx, deadline, false, 0, delivery, command).await.map(Ok)
                        }
                    }
                }
                Ok((found, retrieved)) => {
                    sqlx::query("INSERT INTO game_depot_search_retrieve_receipts(game_session_id,command_id,character_id,request,found,retrieved,original_fence,wire_intent) VALUES(encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4,$5,$6,$7,$8)")
                        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice())
                        .bind(&request).bind(found).bind(i64::from(retrieved))
                        .bind(wire_retrieval.then(|| super::super::command_replay::encode_receipt_fence(fence)))
                        .bind(wire.as_deref()).execute(&mut *tx).await?;
                    finish_retrieval(tx, deadline, found, retrieved, delivery, command).await.map(Ok)
                }
                Err(error) => { tx.rollback().await?; loop_error(error).map(Err) }
            }
        })).await;
        if wire_retrieval || claim.is_some() {
            pass.finish_receipted_write().await
        } else {
            pass.finish().await
        }
    }
}

type CustodyRetrieval = (DepotSearchRetrieval, Option<StoreClaimSource>);
type CustodyRetrievalResult = std::result::Result<CustodyRetrieval, LoopMoveRefusal>;

async fn store_claim_binding(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    delivery: [u8; 16],
    operation: [u8; 16],
    item: [u8; 16],
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_store_claim_operations c
         JOIN store_delivery_receipts r ON r.operation_id=c.delivery_operation_id
         WHERE c.delivery_operation_id=encode($1,'hex')::uuid
           AND c.claim_operation_id=encode($2,'hex')::uuid
           AND r.item_instance_id=encode($3,'hex')::uuid
           AND r.character_id=encode($4,'hex')::uuid AND r.world_id=encode($5,'hex')::uuid)",
    )
    .bind(delivery.as_slice())
    .bind(operation.as_slice())
    .bind(item.as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await
}

async fn finish_retrieval(
    mut tx: Transaction<'_, Postgres>,
    deadline: tokio::time::Instant,
    found: bool,
    retrieved: u32,
    delivery: Option<[u8; 16]>,
    command: CommandRef,
) -> std::result::Result<CustodyRetrieval, DurabilityError> {
    let retrieval = if found {
        DepotSearchRetrieval::Retrieved(retrieved)
    } else {
        DepotSearchRetrieval::NotFound
    };
    // NotFound can mean a racing claim already moved this item. A full
    // backpack instead records a refusal and leaves the item for a new command.
    let source = if let Some(delivery) = delivery
        && retrieval != DepotSearchRetrieval::Retrieved(0)
    {
        let source = claim_source_in_transaction(&mut tx, delivery).await?;
        if retrieved > 0 && source.is_none() {
            tx.rollback().await?;
            return Err(DurabilityError::InvalidStoredState);
        }
        source
    } else {
        None
    };
    if delivery.is_some() {
        super::super::db::commit_store_retrieval_transaction(tx, deadline, command).await?;
    } else {
        super::super::db::commit_semantic_transaction(tx, deadline).await?;
    }
    Ok((retrieval, source))
}

/// The container that a Premium Character's Obtain settings assign to a searched item.
async fn searched_destination<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    content: &C,
    item: [u8; 16],
) -> LoopResult<Option<LoopDestination>> {
    let account: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let account = account
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if !content.wheel_premium_current(account) {
        return Ok(None);
    }
    let world = *fence.runtime_scope.world_id().as_bytes();
    let Some((definition, _, _)) = lock_live_item(tx, item, world).await? else {
        return refuse(LoopMoveRefusal::Stale);
    };
    depot_move::obtain_destination(tx, fence.character_id, world, content, &definition).await
}

/// One child move under a savepoint: a refusal (no room, overweight) rolls back only itself.
#[allow(clippy::too_many_arguments)]
async fn attempt_child<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content: &C,
    candidate: &Candidate,
    ordinal: i16,
    destination: LoopDestination,
) -> LoopResult<bool> {
    let main = destination == LoopDestination::MainBackpack;
    sqlx::query("SAVEPOINT depot_search_item")
        .execute(&mut **tx)
        .await?;
    let attempt: LoopResult<()> = async {
        let request = LoopMoveRequest {
            item: candidate.item,
            count: None,
            pickup_cell: None,
            destination,
        };
        let depot = candidate.depot.map(|(town, box_number)| DepotMove {
            town,
            box_number,
            deposit: false,
            request_digest: [0; 32],
            premium: PremiumGate::CLOSED,
        });
        let intent = serde_json::to_vec(&json!({"character": fence.character_id.as_bytes(), "request": request, "depot": depot, "depot_search": ordinal}))
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        apply_loop_move(
            tx,
            permit,
            record,
            node,
            fence,
            command,
            content,
            &request,
            &intent,
            depot,
            None,
            Some(ordinal),
            None,
        )
        .await?;
        // Each child proves its exact state before a later child may top it up.
        sqlx::query("SET CONSTRAINTS game_item_loop_line_proven IMMEDIATE")
            .execute(&mut **tx)
            .await?;
        sqlx::query("SET CONSTRAINTS game_item_loop_line_proven DEFERRED")
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
    .await;
    let accepted = match attempt {
        Ok(()) => true,
        Err(LoopError::Refused(
            LoopMoveRefusal::NoRoom | LoopMoveRefusal::Overweight | LoopMoveRefusal::NoBackpack,
        )) => false,
        // An assigned container that cannot take the item leaves it to the main backpack.
        Err(LoopError::Refused(_)) if !main => false,
        Err(error) => return Err(error),
    };
    if !accepted {
        sqlx::query("ROLLBACK TO SAVEPOINT depot_search_item")
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("RELEASE SAVEPOINT depot_search_item")
        .execute(&mut **tx)
        .await?;
    Ok(accepted)
}

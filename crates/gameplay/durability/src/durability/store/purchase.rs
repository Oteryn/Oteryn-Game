use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence, assert_item_only_fence,
};
use super::super::db::{
    begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
    lock_admission_relations,
};
use super::super::house_hireling::fence::active_house_session_account;
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::super::{DurabilityError, DurabilityRoot};
use super::codec::{MAX_ANSWER_BYTES, PurchaseRequest, StoreValidationError, uuid_string, uuid_v7};
use super::purchase_history::StorePurchaseHistoryEntry;
use super::storage::{PurchaseRequestState, StoreDurabilityError, account_matches};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use sqlx::Row;

/// The unfinished item purchases of one buyer in one World.
struct PendingItems {
    account: [u8; 16],
    character: [u8; 16],
    world: [u8; 16],
    bindings: Vec<Vec<u8>>,
    removed_only: bool,
}

impl PendingItems {
    async fn in_transaction(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<Vec<super::PendingStorePurchase>, sqlx::Error> {
        let Self {
            account,
            character,
            world,
            bindings,
            removed_only,
        } = self;
        let rows: Vec<(sqlx::types::Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT p.purchase_request_id,p.binding_digest
             FROM store_purchase_requests p JOIN game_character_roots c USING(character_id)
             WHERE p.account_id=encode($1,'hex')::uuid AND p.character_id=encode($2,'hex')::uuid
               AND c.world_id=encode($3,'hex')::uuid
               AND (
                 (p.state=1 AND (p.binding_digest=ANY($4::bytea[]) OR (NOT $5 AND EXISTS (
                     SELECT 1 FROM game_store_item_reservations r
                     WHERE r.purchase_request_id=p.purchase_request_id AND r.character_id=p.character_id
                 ))))
                 OR (p.state=2 AND p.binding_digest=ANY($4::bytea[])
                     AND game_store_open_operations(p.answer)>0)
               )
               AND NOT EXISTS(SELECT 1 FROM game_store_purchase_retries r WHERE r.retry_id=p.purchase_request_id)
             ORDER BY (p.binding_digest=ANY($4::bytea[])) DESC,p.created_at,p.purchase_request_id LIMIT 20",
        ).bind(account.as_slice()).bind(character.as_slice()).bind(world.as_slice()).bind(bindings).bind(removed_only)
            .fetch_all(&mut **tx).await?;
        Ok(rows
            .into_iter()
            .map(
                |(purchase_id, binding_digest)| super::PendingStorePurchase {
                    purchase_id: *purchase_id.as_bytes(),
                    character_id: character,
                    world_id: world,
                    binding_digest,
                },
            )
            .collect())
    }
}

impl DurabilityRoot {
    /// Prove whether the original bound request was durably accepted, including
    /// a still-unanswered reservation whose COMMIT response was lost.
    pub async fn read_store_purchase_state(
        &self,
        request: PurchaseRequest,
    ) -> Result<Option<PurchaseRequestState>, StoreDurabilityError> {
        request.validate()?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    lock_request(&mut tx, &request).await?;
                    let state = read_request(&mut tx, &request).await;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(state)
                })
            })
            .await?
    }

    /// Find an accepted ordinary purchase with a unit that has no Game delivery receipt.
    pub async fn pending_paid_store_item(
        &self,
        account: [u8; 16],
        offer: String,
        world: [u8; 16],
    ) -> Result<Option<super::PendingStorePurchase>, StoreDurabilityError> {
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let row: Option<(sqlx::types::Uuid, sqlx::types::Uuid, Vec<u8>)> = sqlx::query_as(
                "SELECT p.purchase_request_id,p.character_id,p.binding_digest
                 FROM game_store_purchase_history h JOIN store_purchase_requests p USING(purchase_request_id)
                 JOIN game_character_roots c ON c.character_id=p.character_id
                 WHERE c.world_id=encode($3,'hex')::uuid AND h.account_id=encode($1,'hex')::uuid AND h.offer_key=$2 AND h.currency='TIBIA_COIN' AND p.state=2
                   AND game_store_open_operations(p.answer)>0
                 ORDER BY h.purchased_at_ms,h.purchase_request_id LIMIT 1",
            ).bind(account.as_slice()).bind(offer).bind(world.as_slice()).fetch_optional(&mut *tx).await?;
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(row.map(|(purchase_id, character_id, binding_digest)| super::PendingStorePurchase {
                purchase_id: *purchase_id.as_bytes(),
                character_id: *character_id.as_bytes(),
                world_id: world,
                binding_digest,
            })))
        })).await?
    }

    /// Page legacy accepted journals whose offer is identifiable only by the buyer's quote binding.
    pub async fn pending_legacy_paid_store_items(
        &self,
        account: [u8; 16],
        world: [u8; 16],
        after: Option<[u8; 16]>,
    ) -> Result<Vec<super::PendingStorePurchase>, StoreDurabilityError> {
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let rows: Vec<(sqlx::types::Uuid, sqlx::types::Uuid, Vec<u8>)> = sqlx::query_as(
                "SELECT p.purchase_request_id,p.character_id,p.binding_digest
                 FROM store_purchase_requests p JOIN game_character_roots c USING(character_id)
                 WHERE p.account_id=encode($1,'hex')::uuid AND c.world_id=encode($2,'hex')::uuid
                   AND p.state=2 AND game_store_accepted_operation(p.answer) IS NOT NULL
                   AND ($3::uuid IS NULL OR p.purchase_request_id>$3)
                   AND NOT EXISTS(SELECT 1 FROM game_store_purchase_history h
                                  WHERE h.purchase_request_id=p.purchase_request_id)
                   AND NOT EXISTS(SELECT 1 FROM store_delivery_receipts r
                                  WHERE r.operation_id=game_store_accepted_operation(p.answer))
                   AND NOT EXISTS(SELECT 1 FROM game_store_restore_conflicts conflict
                                  WHERE conflict.operation_id=game_store_accepted_operation(p.answer))
                 ORDER BY p.purchase_request_id LIMIT 20",
            ).bind(account.as_slice()).bind(world.as_slice()).bind(after.map(sqlx::types::Uuid::from_bytes))
                .fetch_all(&mut *tx).await?;
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(rows.into_iter().map(|(purchase_id, character_id, binding_digest)| super::PendingStorePurchase {
                purchase_id: *purchase_id.as_bytes(),
                character_id: *character_id.as_bytes(),
                world_id: world,
                binding_digest,
            }).collect()))
        })).await?
    }

    /// Select unfinished purchases, including legacy journals identified by an exact quote.
    /// Paid journals without a receipt require one of the supplied exact quote bindings.
    /// Removed-offer recovery also limits unanswered journals to those bindings. It runs when a
    /// player opens the Store, so it is answered beside the write holder.
    pub async fn pending_store_item_purchases(
        &self,
        account: [u8; 16],
        character: [u8; 16],
        world: [u8; 16],
        legacy_bindings: Vec<Vec<u8>>,
        removed_only: bool,
    ) -> Result<Vec<super::PendingStorePurchase>, StoreDurabilityError> {
        let read = PendingItems {
            account,
            character,
            world,
            bindings: legacy_bindings,
            removed_only,
        };
        if removed_only {
            return self
                .run_unfenced_look(move |tx| {
                    Box::pin(async move { Ok(Ok(read.in_transaction(tx).await?)) })
                })
                .await?;
        }
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let pending = read.in_transaction(&mut tx).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(pending))
                })
            })
            .await?
    }

    pub async fn read_store_purchase_retry(
        &self,
        retry: PurchaseRequest,
    ) -> Result<Option<super::PendingStorePurchase>, StoreDurabilityError> {
        retry.validate()?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let row: Option<(sqlx::types::Uuid, sqlx::types::Uuid, sqlx::types::Uuid, Vec<u8>)> = sqlx::query_as(
                "SELECT original.purchase_request_id,original.character_id,retry.world_id,original.binding_digest
                 FROM game_store_purchase_retries retry
                 JOIN store_purchase_requests request ON request.purchase_request_id=retry.retry_id
                 JOIN store_purchase_requests original ON original.purchase_request_id=retry.original_id
                 WHERE retry.retry_id=encode($1,'hex')::uuid
                   AND request.account_id=encode($2,'hex')::uuid AND original.account_id=request.account_id
                   AND request.character_id=encode($3,'hex')::uuid AND request.binding_digest=$4",
            ).bind(retry.purchase_request_id.as_slice()).bind(retry.account_id.as_slice())
                .bind(retry.character_id.as_slice()).bind(retry.binding_digest().as_slice())
                .fetch_optional(&mut *tx).await?;
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(row.map(|(purchase_id, character_id, world_id, binding_digest)| super::PendingStorePurchase {
                purchase_id: *purchase_id.as_bytes(), character_id: *character_id.as_bytes(),
                world_id: *world_id.as_bytes(), binding_digest,
            })))
        })).await?
    }

    /// Link a replacement request id to its retained original under the current session
    /// fence, in the same transaction: a replaced session cannot commit the journal or link.
    pub async fn record_store_purchase_retry(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        retry: PurchaseRequest,
        original: [u8; 16],
        world: [u8; 16],
    ) -> Result<(), StoreDurabilityError> {
        retry.validate()?;
        if retry.character_id != *fence.character_id.as_bytes() {
            return Err(StoreDurabilityError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    // Store purchases take the request lock before the character row; keep that order.
                    lock_request(&mut tx, &retry).await?;
                    if assert_gameplay_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                    {
                        return Ok(Err(StoreDurabilityError::AuthorityRejected));
                    }
                    let linked = link_retry(&mut tx, &retry, original, world).await;
                    if linked.is_ok() {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(linked)
                })
            })
            .await?
    }

    /// Read a terminal reply for the same immutable binding without creating a journal row.
    pub async fn read_store_purchase_answer(
        &self,
        request: PurchaseRequest,
    ) -> Result<Option<Vec<u8>>, StoreDurabilityError> {
        request.validate()?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    // A lost COMMIT reply can leave the debit finishing on its
                    // original connection. Prove absence only after its request lock.
                    lock_request(&mut tx, &request).await?;
                    let answer = sqlx::query_scalar(
                        "SELECT answer FROM store_purchase_requests WHERE state=2 \
                         AND purchase_request_id=encode($1,'hex')::uuid \
                         AND account_id=encode($2,'hex')::uuid AND character_id=encode($3,'hex')::uuid \
                         AND binding_digest=$4",
                    )
                    .bind(request.purchase_request_id.as_slice())
                    .bind(request.account_id.as_slice())
                    .bind(request.character_id.as_slice())
                    .bind(request.binding_digest().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(answer))
                })
            })
            .await?
    }

    /// Read-only restore gate. Existence permits only the normal retry path, which still
    /// checks the immutable binding before reconciliation; this never creates a request.
    pub async fn has_store_purchase_request(
        &self,
        purchase_request_id: [u8; 16],
        account_id: [u8; 16],
        character_id: [u8; 16],
    ) -> Result<bool, StoreDurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let retained: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM store_purchase_requests \
                     WHERE purchase_request_id=encode($1,'hex')::uuid \
                     AND account_id=encode($2,'hex')::uuid AND character_id=encode($3,'hex')::uuid)"
                ).bind(purchase_request_id.as_slice()).bind(account_id.as_slice())
                    .bind(character_id.as_slice()).fetch_one(&mut *tx).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(retained))
                })
            })
            .await?
    }

    /// The World that a retained request named to Platform. A row from before it was
    /// kept, and the row of an item purchase, has none.
    pub async fn store_checkout_world(
        &self,
        purchase_request_id: [u8; 16],
    ) -> Result<Option<[u8; 16]>, StoreDurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let world: Option<Option<sqlx::types::Uuid>> = sqlx::query_scalar(
                        "SELECT checkout_world_id FROM store_purchase_requests \
                         WHERE purchase_request_id=$1",
                    )
                    .bind(sqlx::types::Uuid::from_bytes(purchase_request_id))
                    .fetch_optional(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(world.flatten().map(|world| *world.as_bytes())))
                })
            })
            .await?
    }

    /// Retain the first immutable purchase binding; retries return its saved answer.
    pub async fn record_purchase_request(
        &self,
        request: PurchaseRequest,
    ) -> Result<PurchaseRequestState, StoreDurabilityError> {
        request.validate()?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let state = match record_request(&mut tx, &request).await {
                        Ok(state) => state,
                        Err(error) => return Ok(Err(error)),
                    };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(state))
                })
            })
            .await?
    }

    /// As [`Self::record_purchase_request`] for the buyer's own session: a replaced
    /// session creates no checkout. A new row keeps the World that the request names
    /// to Platform.
    pub async fn record_purchase_checkout(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: PurchaseRequest,
        world: [u8; 16],
    ) -> Result<PurchaseRequestState, StoreDurabilityError> {
        request.validate()?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        let world = Some(sqlx::types::Uuid::from_bytes(world));
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    lock_request(&mut tx, &request).await?;
                    if !assert_character_purchase_fence(&mut tx, &node, &fence, &request).await? {
                        return Ok(Err(StoreDurabilityError::AuthorityRejected));
                    }
                    let state = match record_request_at(&mut tx, &request, world).await {
                        Ok(state) => state,
                        Err(error) => return Ok(Err(error)),
                    };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(state))
                })
            })
            .await?
    }

    /// Save exact Platform answer bytes once, under the same purchase binding lock.
    pub async fn record_store_answer(
        &self,
        request: PurchaseRequest,
        answer: Vec<u8>,
    ) -> Result<Vec<u8>, StoreDurabilityError> {
        self.record_store_answer_with_history(request, answer, None)
            .await
    }

    /// Save the Platform answer and its optional immutable Game display row atomically.
    pub async fn record_store_answer_with_history(
        &self,
        request: PurchaseRequest,
        answer: Vec<u8>,
        history: Option<StorePurchaseHistoryEntry>,
    ) -> Result<Vec<u8>, StoreDurabilityError> {
        self.retain_store_answer(request, answer, history, None)
            .await
    }

    /// Retain a recovery answer only while the recovering controller still owns the Character.
    pub async fn record_fenced_store_answer_with_history(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: PurchaseRequest,
        answer: Vec<u8>,
        history: Option<StorePurchaseHistoryEntry>,
    ) -> Result<Vec<u8>, StoreDurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        self.retain_store_answer(
            request,
            answer,
            history,
            Some((recovery, Some((node.clone(), fence)))),
        )
        .await
    }

    /// `authority` without a session belongs to a worker: it proves only the
    /// recovery generation.
    pub(super) async fn retain_store_answer(
        &self,
        request: PurchaseRequest,
        answer: Vec<u8>,
        history: Option<StorePurchaseHistoryEntry>,
        authority: Option<(
            CharacterRecoveryFenceV1,
            Option<(NodeIncarnationProof, CurrentCharacterGameplayFence)>,
        )>,
    ) -> Result<Vec<u8>, StoreDurabilityError> {
        request.validate()?;
        if answer.is_empty() || answer.len() > MAX_ANSWER_BYTES {
            return Err(StoreValidationError::InvalidBytes.into());
        }
        if let Some(entry) = history.as_ref() {
            let bounded = |text: &str| !text.is_empty() && text.len() <= 128;
            if !uuid_v7(&entry.order_id)
                || !bounded(&entry.offer_key)
                || !bounded(&entry.catalog_revision)
                || !bounded(&entry.currency)
                || entry.price == 0
                || entry.price > i64::MAX as u64
            {
                return Err(StoreValidationError::InvalidBytes.into());
            }
        }
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    if let Some((recovery, session)) = authority {
                        assert_recovery_fence(&mut tx, &recovery).await?;
                        lock_admission_relations(&mut tx).await?;
                        lock_request(&mut tx, &request).await?;
                        if let Some((node, fence)) = session
                            && !assert_character_purchase_fence(&mut tx, &node, &fence, &request).await?
                        {
                            return Ok(Err(StoreDurabilityError::AuthorityRejected));
                        }
                    } else {
                        // Serialize the service check with the first reservation insert.
                        lock_request(&mut tx, &request).await?;
                        let character_service: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM game_store_character_service_reservations
                                           WHERE purchase_request_id=encode($1,'hex')::uuid)",
                        ).bind(request.purchase_request_id.as_slice()).fetch_one(&mut *tx).await?;
                        if character_service {
                            return Ok(Err(StoreDurabilityError::AuthorityRejected));
                        }
                    }
                    match record_request(&mut tx, &request).await {
                        Ok(PurchaseRequestState::Answered(stored)) if stored != answer => {
                            return Ok(Err(StoreDurabilityError::ConflictingBinding));
                        }
                        Ok(PurchaseRequestState::Answered(_)) => {}
                        Ok(PurchaseRequestState::Sent) => {
                            store_answer(&mut tx, &request, &answer, history.as_ref()).await?;
                        }
                        Err(error) => return Ok(Err(error)),
                    }
                    if let Err(error) = super::hireling_reservation::release_refused(&mut tx, &request, &answer).await { return Ok(Err(error)); }
                    if refused(&answer) {
                        sqlx::query(
                            "UPDATE game_store_character_service_reservations SET state=3
                             WHERE purchase_request_id=encode($1,'hex')::uuid AND state=1",
                        ).bind(request.purchase_request_id.as_slice()).execute(&mut *tx).await?;
                        for sql in [
                            "DELETE FROM game_store_item_reservations WHERE purchase_request_id=encode($1,'hex')::uuid",
                            "DELETE FROM game_character_store_cosmetics WHERE purchase_id=encode($1,'hex')::uuid AND operation_id IS NULL",
                        ] {
                            sqlx::query(sql).bind(request.purchase_request_id.as_slice()).execute(&mut *tx).await?;
                        }
                    }
                    // Release entitlement reservations with the definitive refusal itself, so
                    // a crash before the separate release cannot leave a stale debit pending.
                    // The later release stays an idempotent no-op.
                    if super::prey_purchase::definitive_refusal(&answer) {
                        for sql in [
                            "DELETE FROM game_prey_expansion_purchases WHERE purchase_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
                            "DELETE FROM game_charm_expansion_purchases WHERE purchase_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
                            "DELETE FROM game_store_service_purchases WHERE purchase_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND operation_id IS NULL",
                        ] {
                            sqlx::query(sql).bind(request.purchase_request_id.as_slice())
                                .bind(request.character_id.as_slice()).execute(&mut *tx).await?;
                        }
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(answer))
                })
            })
            .await?
    }
}

/// Link a replacement request id to its original journal row inside the caller's transaction.
async fn link_retry(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    retry: &PurchaseRequest,
    original: [u8; 16],
    world: [u8; 16],
) -> Result<(), StoreDurabilityError> {
    if record_request(tx, retry).await? != PurchaseRequestState::Sent {
        return Err(StoreDurabilityError::ConflictingBinding);
    }
    sqlx::query(
        "INSERT INTO game_store_purchase_retries(retry_id,original_id,world_id)
         SELECT encode($1,'hex')::uuid,p.purchase_request_id,encode($4,'hex')::uuid
         FROM store_purchase_requests p
         WHERE p.purchase_request_id=encode($2,'hex')::uuid AND p.account_id=encode($3,'hex')::uuid
           AND p.character_id=encode($5,'hex')::uuid
         ON CONFLICT(retry_id) DO NOTHING",
    )
    .bind(retry.purchase_request_id.as_slice())
    .bind(original.as_slice())
    .bind(retry.account_id.as_slice())
    .bind(world.as_slice())
    .bind(retry.character_id.as_slice())
    .execute(&mut **tx)
    .await?;
    let matches: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_store_purchase_retries r
         JOIN store_purchase_requests p ON p.purchase_request_id=r.original_id
         WHERE r.retry_id=encode($1,'hex')::uuid AND r.original_id=encode($2,'hex')::uuid
           AND r.world_id=encode($3,'hex')::uuid AND p.character_id=encode($4,'hex')::uuid)",
    )
    .bind(retry.purchase_request_id.as_slice())
    .bind(original.as_slice())
    .bind(world.as_slice())
    .bind(retry.character_id.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    if matches {
        Ok(())
    } else {
        Err(StoreDurabilityError::ConflictingBinding)
    }
}

/// The Store journal and reservation release are session-owned, independent of XP.
pub(super) async fn assert_character_purchase_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterGameplayFence,
    request: &PurchaseRequest,
) -> Result<bool, DurabilityError> {
    if request.character_id != *fence.character_id.as_bytes() {
        return Ok(false);
    }
    let item_fence = fence.item_fence();
    // A Hireling is also bought inside a House, whose session has its own proof.
    let current = assert_item_only_fence(tx, &item_fence, node).await?.is_ok()
        || active_house_session_account(tx, node, &item_fence)
            .await?
            .is_some();
    Ok(current && account_matches(tx, fence, &request.account_id).await?)
}

/// Answer a sent request once, with its optional immutable display row.
pub(super) async fn store_answer(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
    answer: &[u8],
    history: Option<&StorePurchaseHistoryEntry>,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "UPDATE store_purchase_requests SET state=2, answer=$2 \
         WHERE purchase_request_id=encode($1,'hex')::uuid AND state=1",
    )
    .bind(request.purchase_request_id.as_slice())
    .bind(answer)
    .execute(&mut **tx)
    .await?;
    if let Some(entry) = history {
        sqlx::query(
            "INSERT INTO game_store_purchase_history \
             (purchase_request_id,account_id,character_id,order_id,offer_key, \
             catalog_revision,price,currency,purchased_at_ms) VALUES \
             (encode($1,'hex')::uuid,encode($2,'hex')::uuid, \
             encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,$6,$7,$8, \
             floor(extract(epoch FROM statement_timestamp())*1000)::bigint)",
        )
        .bind(request.purchase_request_id.as_slice())
        .bind(request.account_id.as_slice())
        .bind(request.character_id.as_slice())
        .bind(entry.order_id.as_slice())
        .bind(&entry.offer_key)
        .bind(&entry.catalog_revision)
        .bind(entry.price as i64)
        .bind(&entry.currency)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

pub(super) async fn record_request(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
) -> Result<PurchaseRequestState, StoreDurabilityError> {
    record_request_at(tx, request, None).await
}

/// `world` is the World that the request names to Platform. A repeat names it
/// again, also after the Character moved.
pub(super) async fn record_request_at(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
    world: Option<sqlx::types::Uuid>,
) -> Result<PurchaseRequestState, StoreDurabilityError> {
    lock_request(tx, request).await?;
    if let Some(state) = read_request(tx, request).await? {
        return Ok(state);
    }
    insert_request_with_checkout_world(tx, request, world).await?;
    Ok(PurchaseRequestState::Sent)
}

pub(super) async fn lock_request(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
) -> Result<(), DurabilityError> {
    lock_request_id(tx, request.purchase_request_id).await
}

pub(super) async fn lock_request_id(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    purchase_request_id: [u8; 16],
) -> Result<(), DurabilityError> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:store-purchase:'||encode($1,'hex'),0))",
    )
    .bind(purchase_request_id.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Read an exact binding while the caller holds the purchase advisory lock.
pub(super) async fn read_request(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
) -> Result<Option<PurchaseRequestState>, StoreDurabilityError> {
    let digest = request.binding_digest();
    if let Some(row) = sqlx::query(
        "SELECT account_id::text,character_id::text,binding_digest,state,answer \
         FROM store_purchase_requests WHERE purchase_request_id=encode($1,'hex')::uuid",
    )
    .bind(request.purchase_request_id.as_slice())
    .fetch_optional(&mut **tx)
    .await?
    {
        if row.try_get::<String, _>("account_id")? != uuid_string(&request.account_id)
            || row.try_get::<String, _>("character_id")? != uuid_string(&request.character_id)
            || row.try_get::<Vec<u8>, _>("binding_digest")? != digest
        {
            return Err(StoreDurabilityError::ConflictingBinding);
        }
        return match row.try_get::<i16, _>("state")? {
            1 => Ok(Some(PurchaseRequestState::Sent)),
            2 => Ok(Some(PurchaseRequestState::Answered(row.try_get("answer")?))),
            _ => Err(DurabilityError::InvalidStoredState.into()),
        };
    }
    Ok(None)
}

/// Insert only after checking the binding under the purchase advisory lock. An
/// item purchase keeps no checkout World.
pub(super) async fn insert_request(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
) -> Result<(), StoreDurabilityError> {
    insert_request_with_checkout_world(tx, request, None)
        .await
        .map_err(Into::into)
}

pub(super) async fn insert_request_with_checkout_world(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &PurchaseRequest,
    checkout_world: Option<sqlx::types::Uuid>,
) -> Result<(), DurabilityError> {
    let digest = request.binding_digest();
    sqlx::query(
        "INSERT INTO store_purchase_requests \
         (purchase_request_id,account_id,character_id,binding_digest,state,checkout_world_id) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,1,$5)",
    )
    .bind(request.purchase_request_id.as_slice())
    .bind(request.account_id.as_slice())
    .bind(request.character_id.as_slice())
    .bind(digest.as_slice())
    .bind(checkout_world)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) fn refused(answer: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(answer).is_ok_and(|value| {
        matches!(
            value["result"].as_str(),
            Some(
                "STALE_QUOTE"
                    | "OFFER_UNAVAILABLE"
                    | "PURCHASE_DISABLED"
                    | "INSUFFICIENT_BALANCE"
                    | "ACCOUNT_RESTRICTED"
            )
        )
    })
}

use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::{CurrentCharacterGameplayFence, assert_item_only_fence},
    db::{
        begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
        lock_admission_relations,
    },
    runtime_scope_assignment::NodeIncarnationProof,
    store::StoreDurabilityError,
};
use oteryn_gameplay_native_admission_source::store::prey_v2::{
    DeliveryIntent, PreyStoreCodec, ReceiptCode,
};
use sqlx::{Postgres, Transaction};

impl DurabilityRoot {
    /// Resolve one authenticated offline DELIVER under the recovery, character,
    /// account and operation fences. None leaves the paid operation unresolved.
    pub async fn deliver_prey_store_v2(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        intent: &DeliveryIntent,
        raw: &[u8],
        recovery_only: bool,
    ) -> Result<Option<Vec<u8>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let source = source.to_owned();
        let operation = intent.operation_id.clone();
        let raw = raw.to_vec();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let codec = PreyStoreCodec::new(&source);
            let intent = codec.decode_intent(&operation, &raw).map_err(|_| DurabilityError::InvalidStoredState)?;
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            // A recovery pass decides nothing: it only reads a retained receipt
            // under the operation lock. The offline restore runs it as the
            // control role, which cannot lock a character or an account.
            let (target, account) = if recovery_only {
                (None, None)
            } else {
                lock_target(&mut tx, &intent).await?
            };
            lock_operation(&mut tx, &operation).await?;

            if let Some((stored, receipt)) = sqlx::query_as::<_, (Vec<u8>, Vec<u8>)>(
                "SELECT o.intent,r.receipt FROM game_store_prey_operations o
                 JOIN game_store_prey_receipts r USING(operation_id) WHERE o.operation_id=$1::text::uuid
                 ORDER BY r.recovery_generation DESC LIMIT 1"
            ).bind(&operation).fetch_optional(&mut *tx).await? {
                if stored != raw {
                    return Err(DurabilityError::InvalidStoredState);
                }
                codec.validate_receipt(&intent, &receipt).map_err(|_| DurabilityError::InvalidStoredState)?;
                commit_semantic_read(tx, deadline).await?;
                return Ok(Some(receipt));
            }

            // A v1 operation can never be reinterpreted as a paid direct grant.
            let earlier: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM store_delivery_receipts WHERE operation_id=$1::text::uuid)
                     OR EXISTS(SELECT 1 FROM game_store_claim_operations WHERE claim_operation_id=$1::text::uuid)
                     OR EXISTS(SELECT 1 FROM game_store_restore_conflicts WHERE operation_id=$1::text::uuid)
                     OR EXISTS(SELECT 1 FROM game_store_premium_registrations WHERE operation_id=$1::text::uuid)"
            ).bind(&operation).fetch_one(&mut *tx).await?;
            if earlier {
                return Err(DurabilityError::InvalidStoredState);
            }
            let generation = recovery.recovery_generation.to_string();
            // A new local journal row cannot distinguish an original retained
            // Platform answer from a new debit after a restore.
            if recovery_only || recovery.predecessor_generation != 0 {
                commit_semantic_read(tx, deadline).await?;
                return Ok(None);
            }

            let (code, balance) = decide(&mut tx, &intent, account, target).await?;
            let decided_at: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
                .fetch_one(&mut *tx).await?;
            let receipt = codec.receipt(&intent, code, &generation, &decided_at.to_string())
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            sqlx::query(
                "INSERT INTO game_store_prey_operations(operation_id,entitlement_id,account_id,character_id,
                     world_id,intent,binding_digest,offer_key,quantity,result_code,recovery_generation,decided_at)
                 VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid,$5::text::uuid,
                     $6,$7,$8,$9,$10,$11::text::numeric,$12)"
            ).bind(&operation).bind(&intent.entitlement_id).bind(&intent.account_id).bind(&intent.character_id)
                .bind(&intent.world_id).bind(raw).bind(intent.binding_digest()).bind(&intent.offer_key)
                .bind(i32::from(intent.quantity)).bind(code.as_str()).bind(&generation).bind(decided_at)
                .execute(&mut *tx).await?;
            match (code, balance) {
                (ReceiptCode::Ok, Some(balance)) => credit_wildcards(&mut tx, &intent, balance).await?,
                (ReceiptCode::Ok, None) => super::expansion::grant_permanent_store_slot(&mut tx, &operation).await?,
                _ => {
                    sqlx::query("INSERT INTO game_store_prey_no_grants(operation_id) VALUES($1::text::uuid)")
                        .bind(&operation).execute(&mut *tx).await?;
                }
            }
            record_envelope(&mut tx, &codec, &intent, &generation, &receipt).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Some(receipt))
        })).await
    }
}

/// The locked character (account, world, eligible) and whether the account is
/// open; `None` when the row does not exist.
type Target = (Option<(String, String, bool)>, Option<bool>);

async fn lock_target(
    tx: &mut Transaction<'_, Postgres>,
    intent: &DeliveryIntent,
) -> Result<Target, DurabilityError> {
    // Lock by character before checking the current portfolio. Bazaar and
    // world moves must take the character write lock before changing it.
    let target = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT account_id::text,world_id::text,lifecycle=1 AND NOT game_account_closure_detached(character_id)
         FROM game_character_roots WHERE character_id=$1::text::uuid FOR SHARE"
    ).bind(&intent.character_id).fetch_optional(&mut **tx).await?;
    let account = sqlx::query_scalar::<_, String>(
        "SELECT account_id::text FROM game_character_account_guards
         WHERE account_id=$1::text::uuid FOR UPDATE",
    )
    .bind(&intent.account_id)
    .fetch_optional(&mut **tx)
    .await?;
    let account = if let Some(account) = account {
        // A closure may have committed while the account guard was
        // contended. Read its state with the guard already held.
        Some(
            sqlx::query_scalar("SELECT NOT game_account_closure_closed($1::text::uuid)")
                .bind(account)
                .fetch_one(&mut **tx)
                .await?,
        )
    } else {
        None
    };
    Ok((target, account))
}

async fn lock_operation(
    tx: &mut Transaction<'_, Postgres>,
    operation: &str,
) -> Result<(), DurabilityError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||replace($1,'-',''),0))")
        .bind(operation).execute(&mut **tx).await?;
    Ok(())
}

type Balance = (i16, Option<String>);

async fn decide(
    tx: &mut Transaction<'_, Postgres>,
    intent: &DeliveryIntent,
    account_open: Option<bool>,
    target: Option<(String, String, bool)>,
) -> Result<(ReceiptCode, Option<Balance>), DurabilityError> {
    if account_open.is_none() {
        return Ok((ReceiptCode::AccountNotFound, None));
    }
    if account_open != Some(true)
        || !target.is_some_and(|(account, world, eligible)| {
            eligible && account == intent.account_id && world == intent.world_id
        })
    {
        return Ok((ReceiptCode::TargetIneligible, None));
    }
    let Some(offer) = oteryn_gameplay_economy::store::prey_offer(&intent.offer_key) else {
        return Ok((ReceiptCode::Unsupported, None));
    };
    if intent.product_id != offer.product
        || intent.unit_kind != offer.unit_kind
        || intent.grant_key != offer.grant
        || intent.product_version != "1"
        || intent.grant_revision != "1"
        || intent.quantity != offer.quantity
    {
        return Ok((ReceiptCode::GrantUnknown, None));
    }
    if offer.unit_kind == "PREY_PERMANENT_SLOT" {
        let owned: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_account_prey_unlocks WHERE account_id=$1::text::uuid
             AND world_id=$2::text::uuid AND unlock_kind='PREY_SLOT_PERMANENT' AND target=3)",
        )
        .bind(&intent.account_id)
        .bind(&intent.world_id)
        .fetch_one(&mut **tx)
        .await?;
        return Ok((
            if owned {
                ReceiptCode::SlotAlreadyOwned
            } else {
                ReceiptCode::Ok
            },
            None,
        ));
    }
    let balance = sqlx::query_as::<_, Balance>(
        "SELECT balance,last_claim_id::text FROM game_account_prey_wildcards
         WHERE account_id=$1::text::uuid AND world_id=$2::text::uuid FOR UPDATE",
    )
    .bind(&intent.account_id)
    .bind(&intent.world_id)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or((0, None));
    let limit: i16 =
        sqlx::query_scalar("SELECT game_store_prey_credit_limit($1::text::uuid,$2::text::uuid)")
            .bind(&intent.account_id)
            .bind(&intent.world_id)
            .fetch_one(&mut **tx)
            .await?;
    if i32::from(balance.0) + i32::from(offer.quantity) > i32::from(limit) {
        Ok((ReceiptCode::WildcardLimit, None))
    } else {
        Ok((ReceiptCode::Ok, Some(balance)))
    }
}

async fn credit_wildcards(
    tx: &mut Transaction<'_, Postgres>,
    intent: &DeliveryIntent,
    (before, previous): Balance,
) -> Result<(), DurabilityError> {
    let quantity =
        i16::try_from(intent.quantity).map_err(|_| DurabilityError::InvalidStoredState)?;
    let after = before + quantity;
    sqlx::query(
        "INSERT INTO game_account_prey_wildcard_entries(claim_id,account_id,world_id,previous_claim_id,
             kind,requested,credited,balance_before,balance_after)
         VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid,'STORE',$5,$5,$6,$7)"
    ).bind(&intent.operation_id).bind(&intent.account_id).bind(&intent.world_id).bind(previous)
        .bind(quantity).bind(before).bind(after).execute(&mut **tx).await?;
    sqlx::query(
        "INSERT INTO game_account_prey_wildcards(account_id,world_id,balance,last_claim_id)
         VALUES($1::text::uuid,$2::text::uuid,$3,$4::text::uuid)
         ON CONFLICT(account_id,world_id) DO UPDATE SET balance=EXCLUDED.balance,last_claim_id=EXCLUDED.last_claim_id"
    ).bind(&intent.account_id).bind(&intent.world_id).bind(after).bind(&intent.operation_id).execute(&mut **tx).await?;
    Ok(())
}

async fn record_envelope(
    tx: &mut Transaction<'_, Postgres>,
    codec: &PreyStoreCodec<'_>,
    intent: &DeliveryIntent,
    generation: &str,
    receipt: &[u8],
) -> Result<(), DurabilityError> {
    let digest = codec
        .decision_digest(intent, receipt)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "INSERT INTO game_store_prey_receipts(operation_id,recovery_generation,receipt,decision_digest)
         VALUES($1::text::uuid,$2::text::numeric,$3,$4)"
    ).bind(&intent.operation_id).bind(generation).bind(receipt).bind(digest).execute(&mut **tx).await?;
    Ok(())
}

impl DurabilityRoot {
    /// Re-attest a surviving decision. Its original bytes and effect are kept.
    pub async fn reattest_prey_store_v2(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        operation: &str,
    ) -> Result<Option<Vec<u8>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let source = source.to_owned();
        let operation = operation.to_owned();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let codec = PreyStoreCodec::new(&source);
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_operation(&mut tx, &operation).await?;
            let Some((raw, binding, original, digest, proven)) = sqlx::query_as::<_, (Vec<u8>, String, Vec<u8>, String, bool)>(
                "SELECT o.intent,o.binding_digest,r.receipt,r.decision_digest,CASE
                    WHEN o.result_code<>'STORE_OK' THEN EXISTS (
                        SELECT 1 FROM game_store_prey_no_grants g WHERE g.operation_id=o.operation_id
                            AND g.created_xact_id=o.created_xact_id)
                    WHEN o.offer_key='store:permanent-prey-slot' THEN EXISTS (
                        SELECT 1 FROM game_account_prey_unlocks u WHERE u.store_operation_id=o.operation_id
                            AND u.account_id=o.account_id AND u.world_id=o.world_id AND u.target=3
                            AND u.claiming_character_id=o.character_id)
                    ELSE EXISTS (
                        SELECT 1 FROM game_account_prey_wildcard_entries e WHERE e.claim_id=o.operation_id
                            AND e.kind='STORE' AND e.account_id=o.account_id AND e.world_id=o.world_id
                            AND e.credited=o.quantity)
                 END
                 FROM game_store_prey_operations o JOIN game_store_prey_receipts r
                   ON r.operation_id=o.operation_id AND r.recovery_generation=o.recovery_generation
                 WHERE o.operation_id=$1::text::uuid AND o.recovery_generation<$2::text::numeric"
            ).bind(&operation).bind(recovery.recovery_generation.to_string()).fetch_optional(&mut *tx).await? else {
                commit_semantic_read(tx, deadline).await?;
                return Ok(None);
            };
            let intent = codec.decode_intent(&operation, &raw).map_err(|_| DurabilityError::InvalidStoredState)?;
            if !proven || intent.binding_digest() != binding
                || codec.decision_digest(&intent, &original).map_err(|_| DurabilityError::InvalidStoredState)? != digest
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            let generation = recovery.recovery_generation.to_string();
            let envelope = codec.reattest_receipt(&intent, &original, &generation)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let stored = sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT receipt FROM game_store_prey_receipts WHERE operation_id=$1::text::uuid
                 AND recovery_generation=$2::text::numeric"
            ).bind(&operation).bind(&generation).fetch_optional(&mut *tx).await?;
            if let Some(stored) = stored {
                if stored != envelope {
                    return Err(DurabilityError::InvalidStoredState);
                }
                commit_semantic_read(tx, deadline).await?;
            } else {
                record_envelope(&mut tx, &codec, &intent, &generation, &envelope).await?;
                commit_semantic_transaction(tx, deadline).await?;
            }
            Ok(Some(envelope))
        })).await
    }
}

impl DurabilityRoot {
    /// A confirmed Buy reserves its exact bytes before a network attempt.
    /// None means a disabled fresh purchase. A retained answer (including a
    /// refusal) is returned byte for byte. Only the buyer's current session may
    /// open a reservation or continue an unanswered one.
    pub async fn reserve_prey_store_v2_purchase(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: Option<(&NodeIncarnationProof, CurrentCharacterGameplayFence)>,
        account: String,
        id: String,
        request: Vec<u8>,
        allow_new: bool,
    ) -> Result<Option<Option<Vec<u8>>>, StoreDurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let session = session.map(|(node, fence)| (node.clone(), fence));
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            lock_purchase(&mut tx, &id).await?;
            let stored = read_purchase(&mut tx, &id).await?;
            if let Some((stored, answer)) = &stored {
                if stored != &request {
                    return Ok(Err(StoreDurabilityError::ConflictingBinding));
                }
                if answer.is_some() {
                    commit_semantic_read(tx, deadline).await?;
                    return Ok(Ok(Some(answer.clone())));
                }
            } else if !allow_new || recovery.predecessor_generation != 0 {
                commit_semantic_read(tx, deadline).await?;
                return Ok(Ok(None));
            }
            let current = match &session {
                Some((node, fence)) => assert_item_only_fence(&mut tx, &fence.item_fence(), node).await?.is_ok()
                    && sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT 1 FROM game_character_roots
                         WHERE character_id=encode($1,'hex')::uuid AND account_id=$2::text::uuid)"
                    ).bind(fence.character_id.as_bytes().as_slice()).bind(&account).fetch_one(&mut *tx).await?,
                None => false,
            };
            if !current {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            if stored.is_some() {
                commit_semantic_read(tx, deadline).await?;
                return Ok(Ok(Some(None)));
            }
            sqlx::query(
                "INSERT INTO game_store_prey_purchases(purchase_request_id,recovery_generation,request)
                 VALUES($1::text::uuid,$2::text::numeric,$3)"
            ).bind(&id).bind(recovery.recovery_generation.to_string()).bind(&request).execute(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(Some(None)))
        })).await?
    }

    /// Whether this exact request was durably reserved. A reservation whose COMMIT
    /// response was lost still holds the purchase lock, so a miss proves its absence.
    pub async fn has_prey_store_v2_purchase(
        &self,
        id: String,
        request: Vec<u8>,
    ) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    lock_purchase(&mut tx, &id).await?;
                    let stored = read_purchase(&mut tx, &id).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(stored.is_some_and(|(stored, _)| stored == request))
                })
            })
            .await
    }

    pub async fn record_prey_store_purchase_answer(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        id: String,
        request: Vec<u8>,
        answer: Vec<u8>,
    ) -> Result<(), DurabilityError> {
        use oteryn_gameplay_native_admission_source::store::prey_v2::PurchaseDecision;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let typed = PreyStoreCodec::new(source)
            .purchase_answer(&request, &answer)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if typed.purchase_request_id != id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let operation = match typed.decision {
            PurchaseDecision::Accepted { units: [unit], .. } => Some(unit.delivery_operation_id),
            _ => None,
        };
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let (stored, existing) = sqlx::query_as::<_, (Vec<u8>, Option<Vec<u8>>)>(
                "SELECT request,answer FROM game_store_prey_purchases WHERE purchase_request_id=$1::text::uuid FOR UPDATE"
            ).bind(&id).fetch_one(&mut *tx).await?;
            if stored != request || existing.as_ref().is_some_and(|bytes| bytes != &answer) {
                return Err(DurabilityError::InvalidStoredState);
            }
            if existing.is_none() {
                sqlx::query(
                    "UPDATE game_store_prey_purchases SET answer=$2,delivery_operation_id=$3::text::uuid
                     WHERE purchase_request_id=$1::text::uuid"
                ).bind(&id).bind(answer).bind(operation).execute(&mut *tx).await?;
                commit_semantic_transaction(tx, deadline).await?;
            } else {
                commit_semantic_read(tx, deadline).await?;
            }
            Ok(())
        })).await
    }
}

/// One saved envelope and its immutable binding, as queued for publication.
pub struct PreyStorePublication {
    pub operation: String,
    pub intent: Vec<u8>,
    pub receipt: Vec<u8>,
}

impl DurabilityRoot {
    pub async fn pending_prey_store_receipts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: &str,
        after: &str,
    ) -> Result<Vec<PreyStorePublication>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let world = world.to_owned();
        let after = after.to_owned();
        let generation = recovery.recovery_generation.to_string();
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, Vec<u8>, Vec<u8>)>(
                "SELECT o.operation_id::text,o.intent,r.receipt FROM game_store_prey_operations o
                 CROSS JOIN LATERAL (
                     SELECT receipt,published_in_generation FROM game_store_prey_receipts
                     WHERE operation_id=o.operation_id ORDER BY recovery_generation DESC LIMIT 1
                 ) r WHERE o.world_id=$1::text::uuid AND o.operation_id>$2::text::uuid
                 AND (r.published_in_generation IS NULL OR r.published_in_generation<$3::text::numeric)
                 ORDER BY o.operation_id LIMIT 16"
            ).bind(&world).bind(&after).bind(generation).fetch_all(&mut **tx).await?;
            Ok(rows.into_iter().map(|(operation, intent, receipt)| PreyStorePublication { operation, intent, receipt }).collect())
        })).await
    }

    pub async fn acknowledge_prey_store_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        operation: &str,
        receipt: Vec<u8>,
    ) -> Result<(), DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let operation = operation.to_owned();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_operation(&mut tx, &operation).await?;
            sqlx::query(
                "UPDATE game_store_prey_receipts SET published_in_generation=$3::text::numeric
                 WHERE operation_id=$1::text::uuid AND receipt=$2"
            ).bind(&operation).bind(receipt).bind(recovery.recovery_generation.to_string()).execute(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await
        })).await
    }
}

impl DurabilityRoot {
    /// Take the same account lock as a grant and the existing Prey ledger.
    pub async fn prey_store_slot_evidence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        account_id: &str,
        world_id: &str,
    ) -> Result<oteryn_gameplay_native_admission_source::store::prey_v2::Evidence, DurabilityError>
    {
        use oteryn_gameplay_native_admission_source::store::prey_v2::Evidence;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let account_id = account_id.to_owned();
        let world_id = world_id.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let exists = sqlx::query_scalar::<_, String>(
                        "SELECT account_id::text FROM game_character_account_guards
                 WHERE account_id=$1::text::uuid FOR UPDATE",
                    )
                    .bind(&account_id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    if exists.is_none() {
                        return Err(DurabilityError::Unavailable);
                    }
                    let owned = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_account_prey_unlocks
                 WHERE account_id=$1::text::uuid AND world_id=$2::text::uuid
                 AND unlock_kind='PREY_SLOT_PERMANENT' AND target=3)",
                    )
                    .bind(&account_id)
                    .bind(&world_id)
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Evidence::SlotOwnership {
                        account_id,
                        world_id,
                        recovery_generation: recovery.recovery_generation.to_string(),
                        prey_state_revision: if owned { 2 } else { 1 },
                        owned,
                    })
                })
            })
            .await
    }

    pub async fn prey_store_receipt_evidence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        operation: &str,
        receipt: &[u8],
    ) -> Result<
        Option<oteryn_gameplay_native_admission_source::store::prey_v2::Evidence>,
        DurabilityError,
    > {
        use oteryn_gameplay_native_admission_source::store::prey_v2::Evidence;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let source = source.to_owned();
        let operation = operation.to_owned();
        let receipt = receipt.to_vec();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_operation(&mut tx, &operation).await?;
            let generation = recovery.recovery_generation.to_string();
            let row = sqlx::query_as::<_, (Vec<u8>, String, String, bool, bool)>(
                "SELECT o.intent,o.binding_digest,r.decision_digest,o.result_code<>'STORE_OK',
                     CASE WHEN o.result_code<>'STORE_OK' THEN EXISTS (
                         SELECT 1 FROM game_store_prey_no_grants g WHERE g.operation_id=o.operation_id
                         AND g.created_xact_id=o.created_xact_id)
                     WHEN o.offer_key='store:permanent-prey-slot' THEN EXISTS (
                         SELECT 1 FROM game_account_prey_unlocks u WHERE u.store_operation_id=o.operation_id
                         AND u.account_id=o.account_id AND u.world_id=o.world_id AND u.target=3
                         AND u.claiming_character_id=o.character_id)
                     ELSE EXISTS (
                         SELECT 1 FROM game_account_prey_wildcard_entries e WHERE e.claim_id=o.operation_id
                         AND e.kind='STORE' AND e.account_id=o.account_id AND e.world_id=o.world_id
                         AND e.credited=o.quantity) END
                 FROM game_store_prey_operations o JOIN game_store_prey_receipts r USING(operation_id)
                 WHERE o.operation_id=$1::text::uuid AND r.receipt=$2
                 AND r.recovery_generation=$3::text::numeric
                 AND (r.recovery_generation>o.recovery_generation OR o.result_code<>'STORE_OK')"
            ).bind(&operation).bind(&receipt).bind(&generation).fetch_optional(&mut *tx).await?;
            let evidence = if let Some((raw, binding, decision_digest, no_grant, proven)) = row {
                let codec = PreyStoreCodec::new(&source);
                let intent = codec.decode_intent(&operation, &raw).map_err(|_| DurabilityError::InvalidStoredState)?;
                if !proven || intent.binding_digest() != binding
                    || codec.decision_digest(&intent, &receipt).map_err(|_| DurabilityError::InvalidStoredState)? != decision_digest
                {
                    return Err(DurabilityError::InvalidStoredState);
                }
                Some(Evidence::DeliveryDecision {
                    operation_id: operation,
                    offer_key: intent.offer_key.clone(),
                    account_id: intent.account_id.clone(),
                    character_id: intent.character_id.clone(),
                    world_id: intent.world_id.clone(),
                    entitlement_id: intent.entitlement_id.clone(),
                    quantity: intent.quantity,
                    recovery_generation: generation,
                    decision_digest,
                    no_grant,
                })
            } else {
                None
            };
            commit_semantic_read(tx, deadline).await?;
            Ok(evidence)
        })).await
    }
}

/// Serialize every attempt of one purchase request until its transaction ends.
async fn lock_purchase(tx: &mut Transaction<'_, Postgres>, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:prey-store-purchase:'||$1,0))",
    )
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn read_purchase(
    tx: &mut Transaction<'_, Postgres>,
    id: &str,
) -> Result<Option<(Vec<u8>, Option<Vec<u8>>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT request,answer FROM game_store_prey_purchases WHERE purchase_request_id=$1::text::uuid",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
}

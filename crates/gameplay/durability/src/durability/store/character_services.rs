//! Player services reserve Game eligibility before the Platform debit.
use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::CurrentCharacterGameplayFence,
    character_services::{Change, change, check_rename, sex_transition, trusted_now},
    db::{
        begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
        lock_admission_relations,
    },
    runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation},
};
use super::PendingStorePurchase;
use super::codec::{DeliveryIdentity, DeliveryReceipt, PurchaseRequest, uuid_v7};
use super::purchase::{insert_request, lock_request, read_request};
use super::storage::{
    PurchaseRequestState, ReceiptPayload, StoreDurabilityError, account_matches,
    assert_store_fence, write_receipt,
};
use sqlx::{Row, types::Uuid};

pub const CHARACTER_SEX_CHANGE_OFFER: &str = "store:character-sex-change";
const ENTITLEMENT: &str = "store-character-service";

#[derive(Clone, serde::Serialize)]
pub enum StoreCharacterService {
    Rename(String),
    SexChange,
}

pub struct StoreCharacterServiceDelivery {
    pub request: PurchaseRequest,
    pub identity: DeliveryIdentity,
    pub operation_id: [u8; 16],
}

impl DurabilityRoot {
    /// Read the one pending confirmation belonging to the previous controller.
    pub async fn pending_store_character_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        account: [u8; 16],
    ) -> Result<Option<(PendingStorePurchase, StoreCharacterService, PurchaseRequestState)>, StoreDurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let character = *fence.character_id.as_bytes();
            let world = *fence.runtime_scope.world_id().as_bytes();
            let pending = sqlx::query(
                "SELECT s.purchase_request_id,p.binding_digest,s.requested_name,p.answer
                 FROM game_store_character_service_reservations s
                 JOIN store_purchase_requests p USING(purchase_request_id)
                 WHERE s.character_id=$1 AND p.account_id=$2 AND s.world_id=$3 AND s.state=1
                   AND (s.origin_session_id,s.origin_connection_generation)
                        IS DISTINCT FROM ($4::uuid,$5::text::numeric)",
            )
            .bind(Uuid::from_bytes(character))
            .bind(Uuid::from_bytes(account))
            .bind(Uuid::from_bytes(world))
            .bind(Uuid::from_bytes(*fence.game_session_id.as_bytes()))
            .bind(fence.connection_generation.get().to_string())
            .fetch_optional(&mut *tx).await?;
            let Some(row) = pending else {
                commit_semantic_read(tx, deadline).await?;
                return Ok(Ok(None));
            };
            lock_admission_relations(&mut tx).await?;
            if !assert_store_fence(&mut tx, &fence, &node, None).await?
                || !account_matches(&mut tx, &fence, &account).await?
            {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            let purchase_id: Uuid = row.try_get("purchase_request_id")?;
            let pending = PendingStorePurchase {
                purchase_id: *purchase_id.as_bytes(),
                character_id: character,
                world_id: world,
                binding_digest: row.try_get("binding_digest")?,
            };
            let action = row.try_get::<Option<String>, _>("requested_name")?
                .map_or(StoreCharacterService::SexChange, StoreCharacterService::Rename);
            let state = row.try_get::<Option<Vec<u8>>, _>("answer")?
                .map_or(PurchaseRequestState::Sent, PurchaseRequestState::Answered);
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(Some((pending, action, state))))
        })).await?
    }

    pub async fn reserve_store_character_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        mut request: PurchaseRequest,
        action: StoreCharacterService,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(PurchaseRequest, PurchaseRequestState), StoreDurabilityError> {
        request.validate()?;
        if request.character_id != *fence.character_id.as_bytes() {
            return Err(StoreDurabilityError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let result = async {
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                lock_request(&mut tx, &request).await?;
                let purchase = Uuid::from_bytes(request.purchase_request_id);
                let world = Uuid::from_bytes(*fence.runtime_scope.world_id().as_bytes());
                if let Some(state) = read_request(&mut tx, &request).await? {
                    let original: Option<Uuid> = sqlx::query_scalar(
                        "SELECT original_id FROM game_store_purchase_retries
                         WHERE retry_id=$1 AND world_id=$2",
                    ).bind(purchase).bind(world).fetch_optional(&mut *tx).await?;
                    let original = original.unwrap_or(purchase);
                    let reserved: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_store_character_service_reservations
                                       WHERE purchase_request_id=$1 AND world_id=$2)",
                    ).bind(original).bind(world).fetch_one(&mut *tx).await?;
                    if !reserved || !prove_current_incarnation(&mut tx, &node).await? {
                        return Err(StoreDurabilityError::AuthorityRejected);
                    }
                    if original != purchase {
                        request.purchase_request_id = *original.as_bytes();
                        let state = read_request(&mut tx, &request).await?
                            .ok_or(DurabilityError::InvalidStoredState)?;
                        return Ok((request, state));
                    }
                    return Ok((request, state));
                }
                if !assert_store_fence(&mut tx, &fence, &node, None).await?
                    || !account_matches(&mut tx, &fence, &request.account_id).await?
                {
                    return Err(StoreDurabilityError::AuthorityRejected);
                }
                let character = Uuid::from_bytes(request.character_id);
                let session = Uuid::from_bytes(*fence.game_session_id.as_bytes());
                let generation = fence.connection_generation.get().to_string();
                // A successor retries the in-flight service or the matching service that
                // produced the current Character revision. Pending reservations take priority.
                if let Some((original, retryable)) = sqlx::query_as::<_, (Uuid, bool)>(
                    "SELECT s.purchase_request_id,
                            p.account_id=$2 AND p.binding_digest=$3 AND s.world_id=$4
                            AND (s.origin_session_id,s.origin_connection_generation)
                                IS DISTINCT FROM ($5::uuid,$6::text::numeric)
                     FROM game_store_character_service_reservations s
                     JOIN store_purchase_requests p USING(purchase_request_id)
                     WHERE s.character_id=$1 AND (
                         s.state=1 OR (
                             s.state=2 AND p.account_id=$2 AND p.binding_digest=$3 AND s.world_id=$4
                             AND (s.origin_session_id,s.origin_connection_generation)
                                 IS DISTINCT FROM ($5::uuid,$6::text::numeric)
                             AND EXISTS (
                                 SELECT 1 FROM game_character_service_changes c
                                 WHERE c.store_purchase_request_id=s.purchase_request_id
                                   AND c.new_revision=$7::text::numeric
                             )
                         )
                     )
                     ORDER BY s.state LIMIT 1",
                ).bind(character).bind(Uuid::from_bytes(request.account_id))
                    .bind(request.binding_digest().as_slice()).bind(world).bind(session).bind(&generation)
                    .bind(fence.expected_character_revision.get().to_string())
                    .fetch_optional(&mut *tx).await? {
                    if !retryable {
                        return Err(StoreDurabilityError::CharacterServiceRefused("CHAR_CMD_LIFECYCLE_CONFLICT"));
                    }
                    // The active Character fence serializes new aliases with service delivery.
                    // The original purchase ID remains the only ID sent to Platform.
                    insert_request(&mut tx, &request).await?;
                    sqlx::query(
                        "INSERT INTO game_store_purchase_retries(retry_id,original_id,world_id) VALUES($1,$2,$3)",
                    ).bind(purchase).bind(original).bind(world).execute(&mut *tx).await?;
                    request.purchase_request_id = *original.as_bytes();
                    let state = read_request(&mut tx, &request).await?
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    return Ok((request, state));
                }
                let busy: bool = sqlx::query_scalar(
                    "SELECT NOT EXISTS(SELECT 1 FROM game_character_progression_state WHERE character_id=$1)
                         OR game_account_closure_closed($2)",
                ).bind(character).bind(Uuid::from_bytes(request.account_id)).fetch_one(&mut *tx).await?;
                if busy {
                    return Err(StoreDurabilityError::CharacterServiceRefused("CHAR_CMD_LIFECYCLE_CONFLICT"));
                }
                let root = root_facts(&mut tx, character).await?;
                let (name, sex) = match action {
                    StoreCharacterService::Rename(name) => {
                        check_rename(&mut tx, &root, &name, None).await?
                            .map_err(StoreDurabilityError::CharacterServiceRefused)?;
                        (Some(name), None)
                    }
                    StoreCharacterService::SexChange => {
                        let sex = sex_transition(&root, None)?
                            .ok_or(StoreDurabilityError::CharacterServiceRefused("CHAR_CMD_SEX_CHANGE_NOT_ALLOWED"))?;
                        (None, Some(sex))
                    }
                };
                trusted_now(&mut tx, Some(&Uuid::from_bytes(request.account_id).to_string())).await?;
                let (old_sex, new_sex) = sex.unzip();
                insert_request(&mut tx, &request).await?;
                sqlx::query(
                    "INSERT INTO game_store_character_service_reservations
                        (purchase_request_id,character_id,world_id,requested_name,old_sex,new_sex,
                         origin_session_id,origin_connection_generation)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8::text::numeric)",
                ).bind(purchase).bind(character).bind(world).bind(name).bind(old_sex).bind(new_sex)
                    .bind(session).bind(generation).execute(&mut *tx).await?;
                Ok((request, PurchaseRequestState::Sent))
            }.await;
            if result.is_ok() {
                commit_semantic_transaction(tx, deadline).await?;
            }
            Ok(result)
        })).await?
    }

    /// Read committed receipts without rereading the Platform delivery intent.
    pub async fn read_store_character_service_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: PurchaseRequest,
        operation: [u8; 16],
    ) -> Result<Option<DeliveryReceipt>, StoreDurabilityError> {
        request.validate()?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !prove_current_incarnation(&mut tx, &node).await? {
                        return Ok(Err(StoreDurabilityError::AuthorityRejected));
                    }
                    let bytes: Option<Vec<u8>> = sqlx::query_scalar(
                        "SELECT r.receipt FROM store_delivery_receipts r
                 JOIN store_purchase_requests p USING(purchase_request_id)
                 WHERE r.purchase_request_id=$1 AND r.operation_id=$2 AND r.entitlement_key=$3
                   AND p.account_id=$4 AND p.character_id=$5 AND p.binding_digest=$6",
                    )
                    .bind(Uuid::from_bytes(request.purchase_request_id))
                    .bind(Uuid::from_bytes(operation))
                    .bind(ENTITLEMENT)
                    .bind(Uuid::from_bytes(request.account_id))
                    .bind(Uuid::from_bytes(request.character_id))
                    .bind(request.binding_digest().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let receipt = bytes
                        .as_deref()
                        .map(serde_json::from_slice)
                        .transpose()
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(receipt))
                })
            })
            .await?
    }

    /// The retained acceptance and reservation authorize one transition and its Store receipt.
    pub async fn apply_store_character_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        plan: StoreCharacterServiceDelivery,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<DeliveryReceipt, StoreDurabilityError> {
        plan.identity.validate()?;
        plan.request.validate()?;
        if !uuid_v7(&plan.operation_id) {
            return Err(super::StoreValidationError::InvalidUuid.into());
        }
        if plan.identity.character_id != plan.request.character_id
            || plan.identity.account_id != plan.request.account_id
            || plan.identity.character_id != *fence.character_id.as_bytes()
            || plan.identity.world_id != *fence.runtime_scope.world_id().as_bytes()
        {
            return Err(StoreDurabilityError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let result = async {
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                lock_request(&mut tx, &plan.request).await?;
                let Some(PurchaseRequestState::Answered(_)) = read_request(&mut tx, &plan.request).await? else {
                    return Err(StoreDurabilityError::AuthorityRejected);
                };
                if !prove_current_incarnation(&mut tx, &node).await? {
                    return Err(StoreDurabilityError::AuthorityRejected);
                }
                let purchase = Uuid::from_bytes(plan.request.purchase_request_id);
                let operation = Uuid::from_bytes(plan.operation_id);
                sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-restore-operation:'||$1::uuid::text,0))")
                    .bind(operation).execute(&mut *tx).await?;
                let character = Uuid::from_bytes(plan.request.character_id);
                let account = Uuid::from_bytes(plan.request.account_id);
                let world = Uuid::from_bytes(plan.identity.world_id);
                let reservation = sqlx::query(
                    "SELECT s.requested_name,s.old_sex,s.new_sex,s.state
                     FROM game_store_character_service_reservations s
                     JOIN store_purchase_requests p USING(purchase_request_id)
                     WHERE s.purchase_request_id=$1 AND s.character_id=$2 AND s.world_id=$3
                       AND game_store_accepted_operation(p.answer)=$4
                       AND NOT EXISTS(SELECT 1 FROM game_store_restore_conflicts
                                      WHERE operation_id=$4 AND delivery_operation_id IS NULL)",
                ).bind(purchase).bind(character).bind(world).bind(operation)
                    .fetch_optional(&mut *tx).await?.ok_or(StoreDurabilityError::AuthorityRejected)?;
                if reservation.try_get::<i16, _>("state")? == 2 {
                    let bytes: Vec<u8> = sqlx::query_scalar(
                        "SELECT receipt FROM store_delivery_receipts WHERE purchase_request_id=$1
                           AND operation_id=$2 AND fulfilment_unit_id=$3 AND entitlement_key=$4",
                    ).bind(purchase).bind(operation).bind(&plan.identity.fulfilment_unit_id).bind(ENTITLEMENT)
                        .fetch_optional(&mut *tx).await?.ok_or(StoreDurabilityError::ConflictingOperation)?;
                    return serde_json::from_slice(&bytes).map_err(|_| DurabilityError::InvalidStoredState.into());
                }
                if reservation.try_get::<i16, _>("state")? != 1
                    || !assert_store_fence(&mut tx, &fence, &node, None).await?
                    || !account_matches(&mut tx, &fence, &plan.identity.account_id).await?
                {
                    return Err(StoreDurabilityError::AuthorityRejected);
                }
                let root = root_facts(&mut tx, character).await?;
                let current_name: String = root.try_get("name")?;
                let requested_name: Option<String> = reservation.try_get("requested_name")?;
                let (purpose, new_name, sex_change) = if let Some(name) = requested_name.as_deref() {
                    check_rename(&mut tx, &root, name, Some(purchase)).await?
                        .map_err(StoreDurabilityError::CharacterServiceRefused)?;
                    ("RENAME", name, None)
                } else {
                    let old_sex: i16 = reservation.try_get("old_sex")?;
                    let new_sex: i16 = reservation.try_get("new_sex")?;
                    if sex_transition(&root, Some(new_sex))? != Some((old_sex, new_sex)) {
                        return Err(StoreDurabilityError::CharacterServiceRefused("CHAR_CMD_SEX_CHANGE_NOT_ALLOWED"));
                    }
                    ("SEX_CHANGE", current_name.as_str(), Some((old_sex, new_sex)))
                };
                let now = trusted_now(&mut tx, Some(&account.to_string())).await?;
                // For rename, retire the pending namespace hold under the name lock.
                // The Character Authority trigger installs the final reservation in this transaction.
                sqlx::query("UPDATE game_store_character_service_reservations SET state=2 WHERE purchase_request_id=$1 AND state=1")
                    .bind(purchase).execute(&mut *tx).await?;
                change(&mut tx, Change {
                    character: &character.to_string(),
                    operation: None,
                    store_purchase: Some(purchase),
                    purpose,
                    sex_change,
                    revision: &root.try_get::<String, _>("character_revision")?,
                    old_name: &current_name,
                    new_name,
                    old_lifecycle: 1,
                    new_lifecycle: 1,
                    worlds: None,
                    now,
                }).await?;
                write_receipt(&mut tx, &recovery, plan.operation_id, &plan.identity, ReceiptPayload {
                    purchase_request_id: Some(plan.request.purchase_request_id),
                    entitlement_key: Some(ENTITLEMENT),
                    ..ReceiptPayload::default()
                }).await
            }.await;
            if result.is_ok() {
                commit_semantic_transaction(tx, deadline).await?;
            }
            Ok(result)
        })).await?
    }
}

async fn root_facts(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: Uuid,
) -> Result<sqlx::postgres::PgRow, DurabilityError> {
    sqlx::query(
        "SELECT name,name_key,sex,character_revision::text
           FROM game_character_roots WHERE character_id=$1 AND lifecycle=1 FOR UPDATE",
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await
    .map_err(Into::into)
}

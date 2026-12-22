//! One final decision per Platform operation of the Store unit kind `SERVICE`.
//! A decision, its effect and its receipt commit together. A temporary problem
//! writes nothing, so the operation stays pending and is decided on a retry.
use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    db::{
        begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
        lock_admission_relations,
    },
    store_hunting_xp,
};
use super::purchase;
use super::services::{self, StorePreyPack, StoreService, StoreServiceDelivery};
use super::storage::{ReceiptPayload, write_receipt};
use super::{
    DeliveryIdentity, PurchaseRequest, PurchaseRequestState, StoreDurabilityError,
    StorePurchaseHistoryEntry,
};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use oteryn_gameplay_native_admission_source::store::service::{
    self as wire, ServiceCode, ServiceDelivery, ServiceIntent, ServiceRequest,
};
use sqlx::{Postgres, Transaction, types::Uuid};

/// The offer of an intent, resolved from the catalogue revision it names.
#[derive(Clone, Debug)]
pub struct StoreServiceOffer {
    pub effect: StoreServiceEffect,
    /// The binding that the purchase journal keeps for this quote and buyer.
    pub quote_binding: Vec<u8>,
    pub price: u64,
}

#[derive(Clone, Debug)]
pub enum StoreServiceEffect {
    PreyWildcards(StorePreyPack),
    /// The step of the price ladder that was sold.
    XpBoost(i16),
    /// The storage key of one blessing.
    Blessing(String),
    CharmExpansion,
    PermanentPreySlot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreServiceDecision {
    /// The exact bytes to publish.
    pub receipt: Vec<u8>,
    pub code: ServiceCode,
    /// Decided by this call. A replay is not fresh.
    pub fresh: bool,
}

/// Nothing was written and the operation stays pending. Each reason contradicts
/// what this store already holds, so the caller raises an alarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreServiceWait {
    /// The operation is decided for other intent bytes, or a refund names a
    /// delivery of another account or unit.
    DifferentIntent,
    /// Another Store profile already used the operation.
    OperationInUse,
    /// Platform reports a refund of a unit that was applied here.
    AlreadyApplied,
}

/// The operation of a refunded unit whose intent Platform no longer hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreServiceOperation {
    Deliver,
    Refund,
}

pub struct StoreServicePublication {
    pub operation_id: String,
    pub receipt: Vec<u8>,
}

type Outcome<T> = Result<Result<T, StoreServiceWait>, DurabilityError>;

impl DurabilityRoot {
    /// Decide one DELIVER. `None` for the offer means that the catalogue revision
    /// is known and does not sell this offer with this grant.
    pub async fn decide_store_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        intent: &ServiceIntent,
        offer: Option<StoreServiceOffer>,
    ) -> Outcome<StoreServiceDecision> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let ServiceRequest::Deliver(delivery) = intent.request().clone() else {
            return Err(DurabilityError::InvalidConfiguration);
        };
        let subject = Subject::new(intent, &delivery)?;
        let (source, intent) = (source.to_owned(), intent.clone());
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let ledger = Ledger::new(&source, &recovery);
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    purchase::lock_request_id(&mut tx, *subject.purchase.as_bytes()).await?;
                    let standing = standing(&mut tx, &subject).await?;
                    lock_operation(&mut tx, subject.operation).await?;
                    if let Some(replay) = ledger.replay(&mut tx, &intent).await? {
                        if replay.is_ok() {
                            commit_semantic_transaction(tx, deadline).await?;
                        }
                        return Ok(replay);
                    }
                    let code = if in_use(&mut tx, subject.operation).await? {
                        ServiceCode::OperationConflict
                    } else {
                        decide(&mut tx, &recovery, &subject, &delivery, offer, standing).await?
                    };
                    let receipt = ledger.record(&mut tx, &intent, code).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(StoreServiceDecision {
                        receipt,
                        code,
                        fresh: true,
                    }))
                })
            })
            .await
    }

    /// Decide one refund together with its delivery, when that is still open.
    /// `delivery` is the DELIVER intent, or `None` when Platform answered that
    /// the unit is refunded and no longer hands the intent out.
    pub async fn decide_store_service_refund(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        refund: &ServiceIntent,
        delivery: Option<&ServiceIntent>,
    ) -> Outcome<StoreServiceDecision> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let ServiceRequest::Refund {
            delivery_operation_id,
        } = refund.request()
        else {
            return Err(DurabilityError::InvalidConfiguration);
        };
        if delivery.is_some_and(|delivery| {
            !matches!(delivery.request(), ServiceRequest::Deliver(_))
                || delivery.operation_id() != delivery_operation_id
        }) {
            return Err(DurabilityError::InvalidConfiguration);
        }
        if delivery.is_some_and(|delivery| {
            delivery.account_id() != refund.account_id()
                || delivery.entitlement_id() != refund.entitlement_id()
        }) {
            return Ok(Err(StoreServiceWait::DifferentIntent));
        }
        let delivery_operation = uuid(delivery_operation_id)?;
        let operation = uuid(refund.operation_id())?;
        let unit = (uuid(refund.account_id())?, uuid(refund.entitlement_id())?);
        let (source, refund, delivery) = (source.to_owned(), refund.clone(), delivery.cloned());
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let ledger = Ledger::new(&source, &recovery);
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    // The delivery comes first, so a refund and a delivery of the
                    // same unit wait for each other and never both succeed.
                    lock_operation(&mut tx, delivery_operation).await?;
                    lock_operation(&mut tx, operation).await?;
                    if let Some(replay) = ledger.replay(&mut tx, &refund).await? {
                        if replay.is_ok() {
                            commit_semantic_transaction(tx, deadline).await?;
                        }
                        return Ok(replay);
                    }
                    if in_use(&mut tx, operation).await? {
                        return Ok(Err(StoreServiceWait::OperationInUse));
                    }
                    let delivered = match stored(&mut tx, delivery_operation).await? {
                        Some(stored) => {
                            if stored.unit.is_some_and(|stored| stored != unit) {
                                return Ok(Err(StoreServiceWait::DifferentIntent));
                            }
                            stored.code
                        }
                        None => {
                            let used = in_use(&mut tx, delivery_operation).await?;
                            let code = if used {
                                ServiceCode::OperationConflict
                            } else {
                                ServiceCode::LineRevoked
                            };
                            match &delivery {
                                Some(delivery) => {
                                    ledger.record(&mut tx, delivery, code).await?;
                                }
                                None if used => {
                                    return Ok(Err(StoreServiceWait::OperationInUse));
                                }
                                None => {
                                    record_refunded(
                                        &mut tx,
                                        &recovery,
                                        delivery_operation,
                                        StoreServiceOperation::Deliver,
                                    )
                                    .await?;
                                }
                            }
                            code
                        }
                    };
                    let code = match delivered {
                        ServiceCode::Ok => ServiceCode::LineAlreadyClaimed,
                        // It does not prove that nothing was applied.
                        ServiceCode::OperationConflict => ServiceCode::OperationConflict,
                        _ => ServiceCode::Ok,
                    };
                    let receipt = ledger.record(&mut tx, &refund, code).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(StoreServiceDecision {
                        receipt,
                        code,
                        fresh: true,
                    }))
                })
            })
            .await
    }

    /// Close an operation that Platform reports as refunded. It has no intent, so
    /// nothing is published for it. The delivery releases the reservation.
    pub async fn close_refunded_store_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        kind: StoreServiceOperation,
        operation_id: &str,
    ) -> Outcome<()> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let operation = uuid(operation_id)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_operation(&mut tx, operation).await?;
                    match stored(&mut tx, operation).await? {
                        Some(stored)
                            if matches!(
                                (kind, stored.code),
                                (StoreServiceOperation::Deliver, ServiceCode::Ok)
                                    | (
                                        StoreServiceOperation::Refund,
                                        ServiceCode::LineAlreadyClaimed
                                    )
                            ) =>
                        {
                            return Ok(Err(StoreServiceWait::AlreadyApplied));
                        }
                        Some(_) => {}
                        None if in_use(&mut tx, operation).await? => {
                            return Ok(Err(StoreServiceWait::OperationInUse));
                        }
                        None => {
                            record_refunded(&mut tx, &recovery, operation, kind).await?;
                        }
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(()))
                })
            })
            .await
    }

    /// Page the decisions whose receipt Platform has not acknowledged, in the
    /// form of the current recovery generation. `after` is the last operation of
    /// the previous page.
    pub async fn pending_store_service_receipts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        after: Option<&str>,
    ) -> Result<Vec<StoreServicePublication>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let after = after.map_or(Ok(Uuid::nil()), uuid)?;
        let source = source.to_owned();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let ledger = Ledger::new(&source, &recovery);
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let rows: Vec<(Vec<u8>, String, i64)> = sqlx::query_as(
                        "SELECT d.intent,d.result_code,d.decided_at
                         FROM game_store_service_receipts r
                         JOIN game_store_service_decisions d USING(operation_id)
                         WHERE r.acknowledged_at IS NULL AND r.operation_id>$1
                           AND NOT EXISTS (SELECT 1 FROM game_store_service_receipts newer
                               WHERE newer.operation_id=r.operation_id
                                 AND newer.recovery_generation>r.recovery_generation)
                         ORDER BY r.operation_id LIMIT 16",
                    )
                    .bind(after)
                    .fetch_all(&mut *tx)
                    .await?;
                    let mut pending = Vec::with_capacity(rows.len());
                    for (raw, code, decided_at) in rows {
                        let intent = ServiceIntent::decode(&raw)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        let receipt = ledger
                            .attest(&mut tx, &intent, parse(&code)?, decided_at)
                            .await?;
                        pending.push(StoreServicePublication {
                            operation_id: intent.operation_id().to_owned(),
                            receipt,
                        });
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(pending)
                })
            })
            .await
    }

    /// Platform accepted exactly these receipt bytes.
    pub async fn acknowledge_store_service_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        operation_id: &str,
        receipt: Vec<u8>,
    ) -> Result<(), DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let operation = uuid(operation_id)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let acknowledged = sqlx::query(
                        "UPDATE game_store_service_receipts SET acknowledged_at=statement_timestamp()
                         WHERE operation_id=$1 AND receipt=$2 AND acknowledged_at IS NULL",
                    )
                    .bind(operation)
                    .bind(receipt)
                    .execute(&mut *tx)
                    .await?;
                    if acknowledged.rows_affected() == 0 {
                        return commit_semantic_read(tx, deadline).await;
                    }
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}

fn uuid(text: &str) -> Result<Uuid, DurabilityError> {
    Uuid::parse_str(text).map_err(|_| DurabilityError::InvalidStoredState)
}

fn parse(code: &str) -> Result<ServiceCode, DurabilityError> {
    ServiceCode::parse(code).ok_or(DurabilityError::InvalidStoredState)
}

/// After the checks below, a refused effect means contradictory stored rows. The
/// transaction rolls back and the operation stays pending.
fn unsettled(error: StoreDurabilityError) -> DurabilityError {
    match error {
        StoreDurabilityError::Unavailable(error) => error,
        _ => DurabilityError::InvalidStoredState,
    }
}

struct Subject {
    operation: Uuid,
    entitlement: Uuid,
    order: Uuid,
    purchase: Uuid,
    account: Uuid,
    character: Uuid,
    world: Uuid,
}

impl Subject {
    fn new(intent: &ServiceIntent, delivery: &ServiceDelivery) -> Result<Self, DurabilityError> {
        Ok(Self {
            operation: uuid(intent.operation_id())?,
            entitlement: uuid(intent.entitlement_id())?,
            order: uuid(&delivery.order_id)?,
            purchase: uuid(&delivery.purchase_request_id)?,
            account: uuid(intent.account_id())?,
            character: uuid(&delivery.character_id)?,
            world: uuid(&delivery.world_id)?,
        })
    }

    fn identity(&self) -> DeliveryIdentity {
        DeliveryIdentity {
            account_id: *self.account.as_bytes(),
            character_id: *self.character.as_bytes(),
            world_id: *self.world.as_bytes(),
            fulfilment_unit_id: self.entitlement.to_string(),
        }
    }

    /// The retained form of Platform's answer to the purchase of this unit.
    fn answer(&self) -> String {
        format!(
            r#"{{"result":"ACCEPTED","order_id":"{}","operation_ids":["{}"]}}"#,
            self.order, self.operation
        )
    }
}

/// Both keys, in the order of the restore tool: every delivery path takes the
/// first, and the release of a reservation takes the second.
async fn lock_operation(
    tx: &mut Transaction<'_, Postgres>,
    operation: Uuid,
) -> Result<(), DurabilityError> {
    for key in [
        format!("oteryn:store-delivery:{}", operation.simple()),
        format!("oteryn:store-restore-operation:{operation}"),
    ] {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Evidence that another Store profile owns the operation. The caller holds its
/// lock and found no service decision.
async fn in_use(
    tx: &mut Transaction<'_, Postgres>,
    operation: Uuid,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM store_delivery_receipts WHERE operation_id=$1)
             OR EXISTS(SELECT 1 FROM game_store_claim_operations WHERE claim_operation_id=$1)
             OR EXISTS(SELECT 1 FROM game_store_premium_registrations WHERE operation_id=$1)
             OR EXISTS(SELECT 1 FROM game_store_restore_conflicts WHERE operation_id=$1)
             OR EXISTS(SELECT 1 FROM game_store_prey_operations WHERE operation_id=$1)",
    )
    .bind(operation)
    .fetch_one(&mut **tx)
    .await?)
}

#[derive(Clone, Copy)]
struct Standing {
    account_found: bool,
    /// The account is open and the Character still belongs to it in this World.
    eligible: bool,
}

/// Lock the account and the Character, so neither can close, move or be sold
/// before the commit.
async fn standing(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
) -> Result<Standing, DurabilityError> {
    let account_found = sqlx::query_scalar::<_, Uuid>(
        "SELECT account_id FROM game_character_account_guards WHERE account_id=$1 FOR UPDATE",
    )
    .bind(subject.account)
    .fetch_optional(&mut **tx)
    .await?
    .is_some();
    sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=$1 FOR SHARE")
        .bind(subject.character)
        .fetch_optional(&mut **tx)
        .await?;
    // A closure or a move may have committed while a lock was awaited.
    let eligible = account_found
        && sqlx::query_scalar(
            "SELECT NOT game_account_closure_closed($2) AND EXISTS (
                 SELECT 1 FROM game_character_roots
                 WHERE character_id=$1 AND account_id=$2 AND world_id=$3 AND lifecycle=1
                   AND NOT game_account_closure_detached(character_id))",
        )
        .bind(subject.character)
        .bind(subject.account)
        .bind(subject.world)
        .fetch_one(&mut **tx)
        .await?;
    Ok(Standing {
        account_found,
        eligible,
    })
}

struct Stored {
    intent: Option<Vec<u8>>,
    code: ServiceCode,
    decided_at: i64,
    /// Account and entitlement. A unit refunded without an intent has neither.
    unit: Option<(Uuid, Uuid)>,
}

async fn stored(
    tx: &mut Transaction<'_, Postgres>,
    operation: Uuid,
) -> Result<Option<Stored>, DurabilityError> {
    type Row = (Option<Vec<u8>>, String, i64, Option<Uuid>, Option<Uuid>);
    let row: Option<Row> = sqlx::query_as(
        "SELECT intent,result_code,decided_at,account_id,entitlement_id
         FROM game_store_service_decisions WHERE operation_id=$1",
    )
    .bind(operation)
    .fetch_optional(&mut **tx)
    .await?;
    row.map(|(intent, code, decided_at, account, entitlement)| {
        Ok(Stored {
            intent,
            code: parse(&code)?,
            decided_at,
            unit: account.zip(entitlement),
        })
    })
    .transpose()
}

/// Writes decisions and receipts for one recovery generation.
struct Ledger<'a> {
    source: &'a str,
    generation: String,
}

impl<'a> Ledger<'a> {
    fn new(source: &'a str, recovery: &CharacterRecoveryFenceV1) -> Self {
        Self {
            source,
            generation: recovery.recovery_generation.to_string(),
        }
    }

    async fn replay(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &ServiceIntent,
    ) -> Result<Option<Result<StoreServiceDecision, StoreServiceWait>>, DurabilityError> {
        let Some(stored) = stored(tx, uuid(intent.operation_id())?).await? else {
            return Ok(None);
        };
        if stored.intent.as_deref() != Some(intent.raw()) {
            return Ok(Some(Err(StoreServiceWait::DifferentIntent)));
        }
        let receipt = self
            .attest(tx, intent, stored.code, stored.decided_at)
            .await?;
        Ok(Some(Ok(StoreServiceDecision {
            receipt,
            code: stored.code,
            fresh: false,
        })))
    }

    /// The effect of a commit is already in this transaction: the stored decision
    /// closes the operation for every later delivery row.
    async fn record(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &ServiceIntent,
        code: ServiceCode,
    ) -> Result<Vec<u8>, DurabilityError> {
        let (delivery, refunded) = match intent.request() {
            ServiceRequest::Deliver(delivery) => (Some(delivery), None),
            ServiceRequest::Refund {
                delivery_operation_id,
            } => (None, Some(delivery_operation_id)),
        };
        let member = |member: fn(&ServiceDelivery) -> &String| delivery.map(member);
        let decided_at: i64 = sqlx::query_scalar(
            "INSERT INTO game_store_service_decisions
                 (operation_id,operation_kind,delivery_operation_id,account_id,entitlement_id,
                  purchase_request_id,character_id,world_id,offer_key,catalog_revision,intent,
                  binding_digest,outcome,result_code,recovery_generation,decided_at)
             VALUES($1::text::uuid,CASE WHEN $2::text IS NULL THEN 'DELIVER' ELSE 'REVOKE_UNCLAIMED' END,
                 $2::text::uuid,$3::text::uuid,$4::text::uuid,$5::text::uuid,$6::text::uuid,
                 $7::text::uuid,$8,$9,$10,$11,$12,$13,$14::text::numeric,
                 floor(extract(epoch FROM statement_timestamp()))::bigint)
             RETURNING decided_at",
        )
        .bind(intent.operation_id())
        .bind(refunded)
        .bind(intent.account_id())
        .bind(intent.entitlement_id())
        .bind(member(|delivery| &delivery.purchase_request_id))
        .bind(member(|delivery| &delivery.character_id))
        .bind(member(|delivery| &delivery.world_id))
        .bind(member(|delivery| &delivery.offer_key))
        .bind(member(|delivery| &delivery.catalog_revision))
        .bind(intent.raw())
        .bind(intent.binding_digest())
        .bind(code.outcome())
        .bind(code.as_str())
        .bind(&self.generation)
        .fetch_one(&mut **tx)
        .await?;
        self.attest(tx, intent, code, decided_at).await
    }

    /// The receipt of a stored decision for the current generation. After a
    /// restore this adds one row; the decision and its time do not change.
    async fn attest(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &ServiceIntent,
        code: ServiceCode,
        decided_at: i64,
    ) -> Result<Vec<u8>, DurabilityError> {
        let receipt = wire::receipt(
            self.source,
            intent,
            code,
            &self.generation,
            &decided_at.to_string(),
        )
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        let operation = uuid(intent.operation_id())?;
        sqlx::query(
            "INSERT INTO game_store_service_receipts(operation_id,recovery_generation,receipt)
             VALUES($1,$2::text::numeric,$3) ON CONFLICT DO NOTHING",
        )
        .bind(operation)
        .bind(&self.generation)
        .bind(receipt)
        .execute(&mut **tx)
        .await?;
        Ok(sqlx::query_scalar(
            "SELECT receipt FROM game_store_service_receipts
             WHERE operation_id=$1 AND recovery_generation=$2::text::numeric",
        )
        .bind(operation)
        .bind(&self.generation)
        .fetch_one(&mut **tx)
        .await?)
    }
}

async fn record_refunded(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    operation: Uuid,
    kind: StoreServiceOperation,
) -> Result<(), DurabilityError> {
    let (kind, code) = match kind {
        StoreServiceOperation::Deliver => ("DELIVER", ServiceCode::LineRevoked),
        StoreServiceOperation::Refund => ("REVOKE_UNCLAIMED", ServiceCode::Ok),
    };
    sqlx::query(
        "INSERT INTO game_store_service_decisions
             (operation_id,operation_kind,outcome,result_code,local_only,recovery_generation,decided_at)
         VALUES($1,$3,$4,$5,true,$2::text::numeric,
             floor(extract(epoch FROM statement_timestamp()))::bigint)",
    )
    .bind(operation)
    .bind(recovery.recovery_generation.to_string())
    .bind(kind)
    .bind(code.outcome())
    .bind(code.as_str())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn decide(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    subject: &Subject,
    delivery: &ServiceDelivery,
    offer: Option<StoreServiceOffer>,
    standing: Standing,
) -> Result<ServiceCode, DurabilityError> {
    let Some(offer) = offer else {
        return Ok(ServiceCode::GrantUnknown);
    };
    if !standing.account_found {
        return Ok(ServiceCode::AccountNotFound);
    }
    let request = PurchaseRequest {
        purchase_request_id: *subject.purchase.as_bytes(),
        account_id: *subject.account.as_bytes(),
        character_id: *subject.character.as_bytes(),
        binding: offer.quote_binding,
    };
    let recorded = match purchase::read_request(tx, &request).await {
        Ok(None) => false,
        Ok(Some(PurchaseRequestState::Answered(answer))) => {
            if !same_answer(&answer, &subject.answer()) {
                return Ok(ServiceCode::IntentInvalid);
            }
            true
        }
        // The intent proves the answer that was lost on the way back.
        Ok(Some(PurchaseRequestState::Sent)) => {
            let history = StorePurchaseHistoryEntry {
                order_id: *subject.order.as_bytes(),
                offer_key: delivery.offer_key.clone(),
                catalog_revision: delivery.catalog_revision.clone(),
                price: offer.price,
                currency: "TIBIA_COIN".into(),
            };
            purchase::store_answer(tx, &request, subject.answer().as_bytes(), Some(&history))
                .await?;
            true
        }
        Err(StoreDurabilityError::ConflictingBinding) => return Ok(ServiceCode::IntentInvalid),
        Err(error) => return Err(unsettled(error)),
    };
    if !recorded || !standing.eligible {
        return Ok(ServiceCode::TargetIneligible);
    }
    let entitlement = match offer.effect {
        StoreServiceEffect::PreyWildcards(count) => {
            let service = StoreService::PreyWildcards { count };
            return settle(tx, recovery, subject, request, service).await;
        }
        StoreServiceEffect::XpBoost(tier) => {
            let service = StoreService::XpBoost { tier };
            return settle(tx, recovery, subject, request, service).await;
        }
        // The proof of the delivery row adds the copy.
        StoreServiceEffect::Blessing(key) => format!("store-blessing:{key}"),
        StoreServiceEffect::CharmExpansion => {
            if let Some(refusal) = charm_expansion(tx, subject).await? {
                return Ok(refusal);
            }
            "charm-expansion".into()
        }
        StoreServiceEffect::PermanentPreySlot => {
            if let Some(refusal) = prey_slot_refusal(tx, subject).await? {
                return Ok(refusal);
            }
            // The proof of the delivery row unlocks the slot.
            "permanent-prey-slot".into()
        }
    };
    write_receipt(
        tx,
        recovery,
        *subject.operation.as_bytes(),
        &subject.identity(),
        ReceiptPayload {
            purchase_request_id: Some(*subject.purchase.as_bytes()),
            entitlement_key: Some(&entitlement),
            ..ReceiptPayload::default()
        },
    )
    .await
    .map_err(unsettled)?;
    close_outbox(tx, subject).await?;
    Ok(ServiceCode::Ok)
}

/// Add the expansion that this purchase reserved, unless the Character has it.
async fn charm_expansion(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
) -> Result<Option<ServiceCode>, DurabilityError> {
    let (reserved, owned): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM game_charm_expansion_purchases
                    WHERE purchase_id=$1 AND character_id=$2 AND world_id=$3),
                EXISTS(SELECT 1 FROM game_character_charm_expansions WHERE character_id=$2)",
    )
    .bind(subject.purchase)
    .bind(subject.character)
    .bind(subject.world)
    .fetch_one(&mut **tx)
    .await?;
    if owned {
        return Ok(Some(ServiceCode::AlreadyOwned));
    }
    if !reserved {
        return Ok(Some(ServiceCode::TargetIneligible));
    }
    let added = sqlx::query(
        "INSERT INTO game_character_charm_expansions(character_id) VALUES($1)
         ON CONFLICT DO NOTHING",
    )
    .bind(subject.character)
    .execute(&mut **tx)
    .await?;
    Ok((added.rows_affected() == 0).then_some(ServiceCode::AlreadyOwned))
}

async fn prey_slot_refusal(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
) -> Result<Option<ServiceCode>, DurabilityError> {
    let (reserved, unlocked): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM game_prey_expansion_purchases
                    WHERE purchase_id=$1 AND character_id=$2 AND world_id=$4 AND slot_account_id=$3),
                EXISTS(SELECT 1 FROM game_account_prey_unlocks
                    WHERE account_id=$3 AND world_id=$4
                      AND unlock_kind='PREY_SLOT_PERMANENT' AND target=3)",
    )
    .bind(subject.purchase)
    .bind(subject.character)
    .bind(subject.account)
    .bind(subject.world)
    .fetch_one(&mut **tx)
    .await?;
    Ok(if unlocked {
        Some(ServiceCode::AlreadyOwned)
    } else {
        (!reserved).then_some(ServiceCode::TargetIneligible)
    })
}

/// Platform takes the service receipt, never the delivery row's own bytes.
async fn close_outbox(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "UPDATE store_receipt_outbox SET acknowledged_at=statement_timestamp()
         WHERE operation_id=$1 AND acknowledged_at IS NULL",
    )
    .bind(subject.operation)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Compare the members, so that a differently spaced journal entry still matches.
fn same_answer(stored: &[u8], expected: &str) -> bool {
    let expected = serde_json::from_str::<serde_json::Value>(expected);
    matches!((serde_json::from_slice::<serde_json::Value>(stored), expected),
        (Ok(stored), Ok(expected)) if stored == expected)
}

/// Apply a service that the ordinary Store reservation holds.
async fn settle(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    subject: &Subject,
    request: PurchaseRequest,
    service: StoreService,
) -> Result<ServiceCode, DurabilityError> {
    let delivery = StoreServiceDelivery {
        identity: subject.identity(),
        request,
        operation_id: *subject.operation.as_bytes(),
        service,
    };
    match services::settlement_state(
        tx,
        &delivery.request,
        &delivery.identity,
        delivery.operation_id,
        service,
    )
    .await?
    {
        Some(false) => {}
        None => return Ok(ServiceCode::TargetIneligible),
        // Settled without its delivery row.
        Some(true) => return Err(DurabilityError::InvalidStoredState),
    }
    if let Some(refusal) = refusal(tx, subject, service).await? {
        return Ok(refusal);
    }
    services::settle_service(tx, recovery, &delivery, false)
        .await?
        .map_err(unsettled)?;
    close_outbox(tx, subject).await?;
    Ok(ServiceCode::Ok)
}

/// The rule of the effect at the time of delivery. The reservation of this unit
/// does not count against itself.
async fn refusal(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
    service: StoreService,
) -> Result<Option<ServiceCode>, DurabilityError> {
    match service {
        StoreService::PreyWildcards { .. } => {
            let balance: Option<i16> = sqlx::query_scalar(
                "SELECT balance FROM game_account_prey_wildcards
                 WHERE account_id=$1 AND world_id=$2 FOR UPDATE",
            )
            .bind(subject.account)
            .bind(subject.world)
            .fetch_optional(&mut **tx)
            .await?;
            let after = balance.unwrap_or_default() + service.amount();
            Ok((after > services::STORE_CAP).then_some(ServiceCode::LimitReached))
        }
        StoreService::XpBoost { .. } => {
            let (active, today) = store_hunting_xp::standing(
                tx,
                subject.character.as_bytes(),
                subject.world.as_bytes(),
            )
            .await?;
            Ok(if active {
                Some(ServiceCode::AlreadyOwned)
            } else {
                (today >= store_hunting_xp::DAILY_BOOSTS).then_some(ServiceCode::LimitReached)
            })
        }
        _ => Ok(Some(ServiceCode::Unsupported)),
    }
}

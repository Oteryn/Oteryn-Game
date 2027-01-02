//! One final decision per Platform operation of the Store unit kind `SERVICE`.
//! A decision, its effect and its receipt commit together. A temporary problem
//! writes nothing, so the operation stays pending and is decided on a retry.
use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::CurrentCharacterGameplayFence,
    character_services::{
        Change, RenameRule, change, check_rename, in_session, sex_transition, trusted_now,
    },
    db::{
        begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
        lock_admission_relations,
    },
    platform_streams::enforcement::namelock::lift_after_store_rename,
    runtime_scope_assignment::NodeIncarnationProof,
    store_hunting_xp,
};
use super::character_services::{ENTITLEMENT, StoreCharacterService, root_facts};
use super::death_redemption::{self, ExperienceRedemption};
use super::hireling_model::{HirelingStoreAction, HirelingStorePurchase};
use super::hireling_reservation::apply_effect;
use super::purchase;
use super::services::{self, StorePreyPack, StoreService, StoreServiceDelivery};
use super::storage::{ReceiptPayload, assert_store_fence, raise_owner_revision, write_receipt};
use super::{
    DeliveryIdentity, PurchaseRequest, PurchaseRequestState, StoreDurabilityError,
    StorePurchaseHistoryEntry,
};
use super::{reward_access, service_blessings, temple_teleport};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use oteryn_gameplay_native_admission_source::store::service::{
    self as wire, ServiceCode, ServiceDelivery, ServiceIntent, ServiceRequest,
};
use sqlx::{Postgres, Row, Transaction, types::Uuid};
use std::sync::Arc;

/// The offer of an intent, resolved from the catalogue revision it names.
#[derive(Clone, Debug)]
pub struct StoreServiceOffer {
    pub effect: StoreServiceEffect,
    /// The binding digest of this quote and buyer, without a customization. The
    /// customization that the purchase reserved is added here.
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
    HirelingUnlock(u16),
    HirelingRename,
    HirelingSexChange,
    CharacterRename,
    CharacterSexChange,
    /// A service that the ordinary Store reservation holds.
    Service(StoreService),
    /// With the progression policy of the session that decides. Only that session can
    /// apply the experience.
    DeathRedemption(Option<Arc<dyn ExperienceRedemption>>),
}

/// Who asks for the decision. Only a change of the Character itself needs it: it
/// moves the Character revision that a live session holds.
#[derive(Clone)]
pub enum StoreServicePresence {
    /// A worker without a session. The change waits while the Character is in one.
    Worker,
    /// The session that controls the Character.
    Session {
        node: NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    },
    /// The restore tool. No session of the restored store is alive.
    Restore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreServiceDecision {
    /// The exact bytes to publish.
    pub receipt: Vec<u8>,
    pub code: ServiceCode,
    /// Decided by this call. A replay is not fresh.
    pub fresh: bool,
}

/// Nothing was written and the operation stays pending. Each reason but
/// `InSession` contradicts what this store already holds, so the caller raises an
/// alarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreServiceWait {
    /// The operation is decided for other intent bytes, or a refund names a
    /// delivery of another account or unit.
    DifferentIntent,
    /// Another Store profile already used the operation.
    OperationInUse,
    /// Platform reports a refund of a unit that was applied here.
    AlreadyApplied,
    /// The change of a Character waits for the session that controls it, or for
    /// the end of that session.
    InSession,
}

/// The operation of a refunded unit whose intent Platform no longer hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreServiceOperation {
    Deliver,
    Refund,
}

pub struct StoreServicePublication {
    pub kind: StoreServiceOperation,
    pub operation_id: String,
    pub receipt: Vec<u8>,
    /// The receipts of the generations before each restore, oldest first. Platform
    /// may already hold any of them, when only its acknowledgement was lost.
    pub earlier: Vec<Vec<u8>>,
}

type Outcome<T> = Result<Result<T, StoreServiceWait>, DurabilityError>;

/// Operation, intent, result code, decision time and the receipts of earlier generations.
type PendingReceipt = (Uuid, Vec<u8>, String, i64, Vec<Vec<u8>>);

impl DurabilityRoot {
    /// Decide one DELIVER. `None` for the offer means that the catalogue revision
    /// is known and does not sell this offer with this grant.
    pub async fn decide_store_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        intent: &ServiceIntent,
        offer: Option<StoreServiceOffer>,
        presence: StoreServicePresence,
    ) -> Outcome<StoreServiceDecision> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let ServiceRequest::Deliver(delivery) = intent.request().clone() else {
            return Err(DurabilityError::InvalidConfiguration);
        };
        let subject = Subject::new(intent, &delivery)?;
        let (source, intent) = (source.to_owned(), intent.clone());
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let ledger = Ledger::new(&source, &recovery);
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    purchase::lock_request_id(&mut tx, *subject.purchase.as_bytes()).await?;
                    let restore = matches!(presence, StoreServicePresence::Restore);
                    let session = match &presence {
                        StoreServicePresence::Session { node, fence } => {
                            Some((node.clone(), *fence))
                        }
                        _ => None,
                    };
                    let presence = Presence::of(&mut tx, &subject, presence).await?;
                    let standing = standing(&mut tx, &subject).await?;
                    lock_operation(&mut tx, subject.operation).await?;
                    if let Some(replay) = ledger.replay(&mut tx, &intent).await? {
                        if replay.is_ok() {
                            commit_semantic_transaction(tx, deadline).await?;
                        }
                        return Ok(replay);
                    }
                    let unit = (subject.account, subject.entitlement);
                    let decided = if expansion_granted(&mut tx, subject.operation, unit).await? {
                        close_outbox(&mut tx, subject.operation).await?;
                        Ok(ServiceCode::Ok)
                    } else if in_use(&mut tx, subject.operation).await? {
                        Ok(ServiceCode::OperationConflict)
                    } else {
                        let context = Context {
                            recovery: &recovery,
                            subject: &subject,
                            delivery: &delivery,
                            presence,
                            session,
                            restore,
                        };
                        context.decide(&mut tx, offer, standing).await?
                    };
                    let code = match decided {
                        Ok(code) => code,
                        // The drop rolls back a purchase answer taken from the intent.
                        Err(wait) => return Ok(Err(wait)),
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
        self.issue_semantic_pass_in_turn()
            .await?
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
                            let granted =
                                expansion_granted(&mut tx, delivery_operation, unit).await?;
                            let code = if granted {
                                close_outbox(&mut tx, delivery_operation).await?;
                                ServiceCode::Ok
                            } else if used {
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
    /// nothing is published for it, not even an earlier refusal that Platform never
    /// acknowledged. The delivery releases the reservation.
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
        self.issue_semantic_pass_in_turn()
            .await?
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
                        Some(_) => {
                            sqlx::query(
                                "UPDATE game_store_service_receipts
                                 SET acknowledged_at=statement_timestamp()
                                 WHERE operation_id=$1 AND acknowledged_at IS NULL",
                            )
                            .bind(operation)
                            .execute(&mut *tx)
                            .await?;
                        }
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
    /// the previous page. A decision that cannot be decoded is its operation id, so
    /// that it does not hold up the ones after it.
    pub async fn pending_store_service_receipts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        source: &str,
        after: Option<&str>,
    ) -> Result<Vec<Result<StoreServicePublication, String>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let after = after.map_or(Ok(Uuid::nil()), uuid)?;
        let source = source.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let ledger = Ledger::new(&source, &recovery);
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let rows: Vec<PendingReceipt> = sqlx::query_as(
                        "SELECT r.operation_id,d.intent,d.result_code,d.decided_at,
                             ARRAY(SELECT earlier.receipt FROM game_store_service_receipts earlier
                              WHERE earlier.operation_id=r.operation_id
                                AND earlier.recovery_generation<$2::text::numeric
                              ORDER BY earlier.recovery_generation)
                         FROM game_store_service_receipts r
                         JOIN game_store_service_decisions d USING(operation_id)
                         WHERE r.acknowledged_at IS NULL AND r.operation_id>$1
                           AND NOT EXISTS (SELECT 1 FROM game_store_service_receipts newer
                               WHERE newer.operation_id=r.operation_id
                                 AND newer.recovery_generation>r.recovery_generation)
                         ORDER BY r.operation_id LIMIT 16",
                    )
                    .bind(after)
                    .bind(&ledger.generation)
                    .fetch_all(&mut *tx)
                    .await?;
                    let mut pending = Vec::with_capacity(rows.len());
                    for (operation, raw, code, decided_at, earlier) in rows {
                        let stored = ServiceIntent::decode(&raw)
                            .ok()
                            .filter(|intent| intent.operation_id() == operation.to_string())
                            .zip(parse(&code).ok());
                        let Some((intent, code)) = stored else {
                            pending.push(Err(operation.to_string()));
                            continue;
                        };
                        // It fails on a stored value before it writes anything.
                        let receipt = match ledger
                            .attest(&mut tx, &intent, code, decided_at)
                            .await
                        {
                            Err(DurabilityError::InvalidStoredState) => {
                                pending.push(Err(operation.to_string()));
                                continue;
                            }
                            receipt => receipt?,
                        };
                        pending.push(Ok(StoreServicePublication {
                            kind: match intent.request() {
                                ServiceRequest::Deliver(_) => StoreServiceOperation::Deliver,
                                ServiceRequest::Refund { .. } => StoreServiceOperation::Refund,
                            },
                            operation_id: intent.operation_id().to_owned(),
                            receipt,
                            earlier,
                        }));
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(pending)
                })
            })
            .await
    }

    /// Platform accepted exactly these receipt bytes, so nothing of the operation
    /// is left to publish.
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
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let acknowledged = sqlx::query(
                        "UPDATE game_store_service_receipts SET acknowledged_at=statement_timestamp()
                         WHERE operation_id=$1 AND acknowledged_at IS NULL AND EXISTS (
                             SELECT 1 FROM game_store_service_receipts accepted
                             WHERE accepted.operation_id=$1 AND accepted.receipt=$2)",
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

/// Whether the Task Board already granted this unit in a transaction of its own. A
/// session that ended after that grant left only the decision open.
async fn expansion_granted(
    tx: &mut Transaction<'_, Postgres>,
    operation: Uuid,
    (account, entitlement): (Uuid, Uuid),
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_store_service_purchases p
             JOIN store_delivery_receipts d ON d.operation_id=p.operation_id
             WHERE p.operation_id=$1 AND p.kind='WEEKLY_TASK_EXPANSION'
               AND d.account_id=$2 AND d.fulfilment_unit_id=$3)",
    )
    .bind(operation)
    .bind(account)
    .bind(entitlement.to_string())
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
    // The strongest lock that an effect takes, so that it never waits for a second
    // reader of the same row.
    sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=$1 FOR UPDATE")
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

/// Whether the caller may change the Character itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Presence {
    Free,
    InSession,
}

impl Presence {
    /// The caller holds the admission relations, so no session can begin or end
    /// before the commit. The fence takes its rows before those of `standing`.
    async fn of(
        tx: &mut Transaction<'_, Postgres>,
        subject: &Subject,
        presence: StoreServicePresence,
    ) -> Result<Self, DurabilityError> {
        let free = match presence {
            StoreServicePresence::Restore => true,
            StoreServicePresence::Worker => {
                !in_session(
                    tx,
                    &subject.character.to_string(),
                    &subject.account.to_string(),
                )
                .await?
            }
            StoreServicePresence::Session { node, fence } => {
                fence.character_id.as_bytes() == subject.character.as_bytes()
                    && assert_store_fence(tx, &fence, &node, None).await?
            }
        };
        Ok(if free { Self::Free } else { Self::InSession })
    }
}

/// The customization that the purchase reserved.
enum Customization {
    None,
    Hireling(HirelingStoreAction),
    Character(StoreCharacterService, Option<(i16, i16)>),
}

impl Customization {
    /// `None` when the purchase reserved no customization of this kind.
    async fn reserved(
        tx: &mut Transaction<'_, Postgres>,
        subject: &Subject,
        effect: &StoreServiceEffect,
    ) -> Result<Option<Self>, DurabilityError> {
        match effect {
            StoreServiceEffect::HirelingUnlock(_)
            | StoreServiceEffect::HirelingRename
            | StoreServiceEffect::HirelingSexChange => {
                let action: Option<Vec<u8>> = sqlx::query_scalar(
                    "SELECT action FROM game_hireling_store_reservations
                     WHERE purchase_request_id=$1 AND character_id=$2",
                )
                .bind(subject.purchase)
                .bind(subject.character)
                .fetch_optional(&mut **tx)
                .await?;
                let action = action
                    .map(|action| serde_json::from_slice::<HirelingStoreAction>(&action))
                    .transpose()
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                Ok(action
                    .filter(|action| match (effect, action) {
                        (
                            StoreServiceEffect::HirelingUnlock(sold),
                            HirelingStoreAction::Unlock { entitlement_id },
                        ) => sold == entitlement_id,
                        (
                            StoreServiceEffect::HirelingRename,
                            HirelingStoreAction::Rename { .. },
                        )
                        | (
                            StoreServiceEffect::HirelingSexChange,
                            HirelingStoreAction::SexChange { .. },
                        ) => true,
                        _ => false,
                    })
                    .map(Self::Hireling))
            }
            StoreServiceEffect::CharacterRename | StoreServiceEffect::CharacterSexChange => {
                let rename = matches!(effect, StoreServiceEffect::CharacterRename);
                let row: Option<(Option<String>, Option<i16>, Option<i16>)> = sqlx::query_as(
                    "SELECT requested_name,old_sex,new_sex
                     FROM game_store_character_service_reservations
                     WHERE purchase_request_id=$1 AND character_id=$2 AND world_id=$3",
                )
                .bind(subject.purchase)
                .bind(subject.character)
                .bind(subject.world)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(
                    row.and_then(|(name, old, new)| match (rename, name, old.zip(new)) {
                        (true, Some(name), None) => {
                            Some(Self::Character(StoreCharacterService::Rename(name), None))
                        }
                        (false, None, Some(sexes)) => Some(Self::Character(
                            StoreCharacterService::SexChange,
                            Some(sexes),
                        )),
                        _ => None,
                    }),
                )
            }
            _ => Ok(Some(Self::None)),
        }
    }

    /// The binding that the purchase journal keeps for this quote.
    fn binding(&self, quote: Vec<u8>) -> Result<Vec<u8>, DurabilityError> {
        match self {
            Self::None => Some(quote),
            Self::Hireling(action) => action.purchase_binding(&quote),
            Self::Character(action, _) => action.purchase_binding(&quote),
        }
        .ok_or(DurabilityError::InvalidStoredState)
    }
}

struct Context<'a> {
    recovery: &'a CharacterRecoveryFenceV1,
    subject: &'a Subject,
    delivery: &'a ServiceDelivery,
    presence: Presence,
    session: Option<(NodeIncarnationProof, CurrentCharacterGameplayFence)>,
    /// Every session has ended, and none can take what waits for one.
    restore: bool,
}

impl Context<'_> {
    async fn decide(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        offer: Option<StoreServiceOffer>,
        standing: Standing,
    ) -> Outcome<ServiceCode> {
        let subject = self.subject;
        let Some(offer) = offer else {
            return Ok(Ok(ServiceCode::GrantUnknown));
        };
        if !standing.account_found {
            return Ok(Ok(ServiceCode::AccountNotFound));
        }
        let Some(customization) = Customization::reserved(tx, subject, &offer.effect).await? else {
            return Ok(Ok(ServiceCode::TargetIneligible));
        };
        let request = PurchaseRequest {
            purchase_request_id: *subject.purchase.as_bytes(),
            account_id: *subject.account.as_bytes(),
            character_id: *subject.character.as_bytes(),
            binding: customization.binding(offer.quote_binding)?,
        };
        match purchase::read_request(tx, &request).await {
            Ok(None) => return Ok(Ok(ServiceCode::TargetIneligible)),
            Ok(Some(PurchaseRequestState::Answered(answer))) => {
                if !same_answer(&answer, &subject.answer()) {
                    return Ok(Ok(ServiceCode::IntentInvalid));
                }
            }
            // The intent proves the answer that was lost on the way back.
            Ok(Some(PurchaseRequestState::Sent)) => {
                let history = StorePurchaseHistoryEntry {
                    order_id: *subject.order.as_bytes(),
                    offer_key: self.delivery.offer_key.clone(),
                    catalog_revision: self.delivery.catalog_revision.clone(),
                    price: offer.price,
                    currency: "TIBIA_COIN".into(),
                };
                purchase::store_answer(tx, &request, subject.answer().as_bytes(), Some(&history))
                    .await?;
            }
            Err(StoreDurabilityError::ConflictingBinding) => {
                return Ok(Ok(ServiceCode::IntentInvalid));
            }
            Err(error) => return Err(unsettled(error)),
        }
        if !standing.eligible {
            return Ok(Ok(ServiceCode::TargetIneligible));
        }
        let mut entitlement = None;
        let refusal = match (offer.effect, customization) {
            (StoreServiceEffect::PreyWildcards(count), _) => {
                let service = StoreService::PreyWildcards { count };
                return Ok(Ok(self.settle(tx, request, service).await?));
            }
            (StoreServiceEffect::XpBoost(tier), _) => {
                let service = StoreService::XpBoost { tier };
                return Ok(Ok(self.settle(tx, request, service).await?));
            }
            (StoreServiceEffect::Service(StoreService::WeeklyTaskExpansion), _) => {
                return self.await_expansion(tx, request).await;
            }
            (StoreServiceEffect::Service(service), _) => {
                return Ok(Ok(self.settle(tx, request, service).await?));
            }
            (StoreServiceEffect::DeathRedemption(policy), _) => {
                return self.redeem_death(tx, request, policy).await;
            }
            // The proof of the delivery row adds the copy.
            (StoreServiceEffect::Blessing(key), _) => {
                entitlement = Some(format!("store-blessing:{key}"));
                None
            }
            (StoreServiceEffect::CharmExpansion, _) => {
                entitlement = Some("charm-expansion".into());
                charm_expansion(tx, subject).await?
            }
            // The proof of the delivery row unlocks the slot.
            (StoreServiceEffect::PermanentPreySlot, _) => {
                entitlement = Some("permanent-prey-slot".into());
                prey_slot_refusal(tx, subject).await?
            }
            (_, Customization::Hireling(action)) => hireling(tx, subject, action).await?,
            (_, Customization::Character(action, sexes)) => {
                if self.presence == Presence::InSession {
                    return Ok(Err(StoreServiceWait::InSession));
                }
                entitlement = Some(ENTITLEMENT.into());
                change_character(tx, subject, &action, sexes).await?
            }
            (_, Customization::None) => return Err(DurabilityError::InvalidStoredState),
        };
        if let Some(refusal) = refusal {
            return Ok(Ok(refusal));
        }
        write_receipt(
            tx,
            self.recovery,
            *subject.operation.as_bytes(),
            &subject.identity(),
            ReceiptPayload {
                purchase_request_id: Some(*subject.purchase.as_bytes()),
                entitlement_key: entitlement.as_deref(),
                ..ReceiptPayload::default()
            },
        )
        .await
        .map_err(unsettled)?;
        // An entitlement is a row of the Character itself; a hireling is not.
        if entitlement.is_some() {
            raise_owner_revision(tx, subject.character.as_bytes()).await?;
        }
        close_outbox(tx, subject.operation).await?;
        Ok(Ok(ServiceCode::Ok))
    }

    /// Give back the experience of the last death. A purchase that waits longer than
    /// the death can be redeemed is refused, and Platform refunds it.
    async fn redeem_death(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: PurchaseRequest,
        policy: Option<Arc<dyn ExperienceRedemption>>,
    ) -> Outcome<ServiceCode> {
        let subject = self.subject;
        let delivery = StoreServiceDelivery {
            identity: subject.identity(),
            request,
            operation_id: *subject.operation.as_bytes(),
            service: StoreService::DeathRedemption,
        };
        if !self.holds_reservation(tx, &delivery).await? {
            return Ok(Ok(ServiceCode::TargetIneligible));
        }
        let death = death_redemption::last(tx, subject.character.as_bytes()).await?;
        let Some(death) = death.filter(|_| !self.restore) else {
            return Ok(Ok(ServiceCode::TargetIneligible));
        };
        let (Presence::Free, Some((node, fence)), Some(policy)) =
            (self.presence, &self.session, policy)
        else {
            return Ok(Err(StoreServiceWait::InSession));
        };
        if !policy
            .redeem(tx, node, *fence, delivery.operation_id, death.experience)
            .await?
        {
            return Ok(Err(StoreServiceWait::InSession));
        }
        services::settle_service(tx, self.recovery, &delivery, true)
            .await?
            .map_err(unsettled)?;
        death_redemption::redeemed(tx, death.occurrence, subject.purchase).await?;
        close_outbox(tx, subject.operation).await?;
        Ok(Ok(ServiceCode::Ok))
    }

    /// The Task Board of the buyer's session grants the expansion before it asks for
    /// this decision, so an open reservation waits for that session.
    async fn await_expansion(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: PurchaseRequest,
    ) -> Outcome<ServiceCode> {
        let service = StoreService::WeeklyTaskExpansion;
        let delivery = StoreServiceDelivery {
            identity: self.subject.identity(),
            request,
            operation_id: *self.subject.operation.as_bytes(),
            service,
        };
        if !self.holds_reservation(tx, &delivery).await? {
            return Ok(Ok(ServiceCode::TargetIneligible));
        }
        if let Some(refusal) = refusal(tx, self.subject, service).await? {
            return Ok(Ok(refusal));
        }
        Ok(if self.restore {
            Ok(ServiceCode::TargetIneligible)
        } else {
            Err(StoreServiceWait::InSession)
        })
    }

    /// Whether the reservation of this unit is still open. `false`: there is none.
    async fn holds_reservation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        delivery: &StoreServiceDelivery,
    ) -> Result<bool, DurabilityError> {
        match services::settlement_state(
            tx,
            &delivery.request,
            &delivery.identity,
            delivery.operation_id,
            delivery.service,
        )
        .await?
        {
            Some(false) => Ok(true),
            None => Ok(false),
            // Settled without its delivery row.
            Some(true) => Err(DurabilityError::InvalidStoredState),
        }
    }

    /// Apply a service that the ordinary Store reservation holds.
    async fn settle(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: PurchaseRequest,
        service: StoreService,
    ) -> Result<ServiceCode, DurabilityError> {
        let delivery = StoreServiceDelivery {
            identity: self.subject.identity(),
            request,
            operation_id: *self.subject.operation.as_bytes(),
            service,
        };
        if !self.holds_reservation(tx, &delivery).await? {
            return Ok(ServiceCode::TargetIneligible);
        }
        if let Some(refusal) = refusal(tx, self.subject, service).await? {
            return Ok(refusal);
        }
        services::settle_service(tx, self.recovery, &delivery, false)
            .await?
            .map_err(unsettled)?;
        close_outbox(tx, self.subject.operation).await?;
        Ok(ServiceCode::Ok)
    }
}

/// Apply the reserved change of a hireling, unless the stored state refuses it.
async fn hireling(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
    action: HirelingStoreAction,
) -> Result<Option<ServiceCode>, DurabilityError> {
    match &action {
        HirelingStoreAction::Unlock { entitlement_id } => {
            let (owned, employs): (bool, bool) = sqlx::query_as(
                "SELECT EXISTS(SELECT 1 FROM game_hireling_entitlements
                            WHERE character_id=$1 AND entitlement_id=$2::integer),
                        EXISTS(SELECT 1 FROM game_house_hirelings WHERE owner_character_id=$1)",
            )
            .bind(subject.character)
            .bind(i32::from(*entitlement_id))
            .fetch_one(&mut **tx)
            .await?;
            if owned {
                return Ok(Some(ServiceCode::AlreadyOwned));
            }
            if !employs {
                return Ok(Some(ServiceCode::TargetIneligible));
            }
        }
        HirelingStoreAction::Rename { hireling_id, .. }
        | HirelingStoreAction::SexChange { hireling_id } => {
            // An active hireling stands in a house and keeps its name and look there.
            let idle: Option<bool> = sqlx::query_scalar(
                "SELECT NOT active AND lamp_item_instance_id IS NOT NULL
                 FROM game_house_hirelings
                 WHERE hireling_id=$1 AND owner_character_id=$2 FOR UPDATE",
            )
            .bind(Uuid::from_bytes(*hireling_id))
            .bind(subject.character)
            .fetch_optional(&mut **tx)
            .await?;
            if idle != Some(true) {
                return Ok(Some(ServiceCode::TargetIneligible));
            }
        }
        HirelingStoreAction::Hire { .. } => return Err(DurabilityError::InvalidStoredState),
    }
    let purchase = HirelingStorePurchase {
        purchase_request_id: *subject.purchase.as_bytes(),
        // Not part of the effect. Only a session delivery proves its channel.
        origin_channel: *subject.world.as_bytes(),
        action,
    };
    apply_effect(
        tx,
        *subject.character.as_bytes(),
        *subject.operation.as_bytes(),
        None,
        &purchase,
    )
    .await
    .map_err(unsettled)?;
    Ok(None)
}

/// Apply the reserved name or sex to the Character, as the session delivery does.
async fn change_character(
    tx: &mut Transaction<'_, Postgres>,
    subject: &Subject,
    action: &StoreCharacterService,
    sexes: Option<(i16, i16)>,
) -> Result<Option<ServiceCode>, DurabilityError> {
    let root = root_facts(tx, subject.character).await?;
    let current: String = root.try_get("name")?;
    let (purpose, name) = match action {
        StoreCharacterService::Rename(name) => {
            // Platform refunds this refusal.
            if check_rename(tx, &root, name, Some(subject.purchase), RenameRule::NewName)
                .await?
                .is_err()
            {
                return Ok(Some(ServiceCode::NameUnavailable));
            }
            ("RENAME", name.as_str())
        }
        StoreCharacterService::SexChange => {
            let requested = sexes.map(|(_, new)| new);
            if sex_transition(&root, requested)? != sexes {
                return Ok(Some(ServiceCode::TargetIneligible));
            }
            ("SEX_CHANGE", current.as_str())
        }
    };
    let now = trusted_now(tx, Some(&subject.account.to_string())).await?;
    // This ends the hold on the new name before the Character takes it.
    let ended = sqlx::query(
        "UPDATE game_store_character_service_reservations SET state=2
         WHERE purchase_request_id=$1 AND state=1",
    )
    .bind(subject.purchase)
    .execute(&mut **tx)
    .await?;
    if ended.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    change(
        tx,
        Change {
            character: &subject.character.to_string(),
            operation: None,
            store_purchase: Some(subject.purchase),
            purpose,
            sex_change: sexes,
            revision: &root.try_get::<String, _>("character_revision")?,
            old_name: &current,
            new_name: name,
            old_lifecycle: 1,
            new_lifecycle: 1,
            worlds: None,
            now,
        },
    )
    .await?;
    if matches!(action, StoreCharacterService::Rename(_)) {
        lift_after_store_rename(
            tx,
            &subject.character.to_string(),
            &subject.operation.to_string(),
        )
        .await?;
    }
    Ok(None)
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
    operation: Uuid,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "UPDATE store_receipt_outbox SET acknowledged_at=statement_timestamp()
         WHERE operation_id=$1 AND acknowledged_at IS NULL",
    )
    .bind(operation)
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
        StoreService::MainCharacterChange => Ok(super::main_character::is_main(
            tx,
            subject.account.as_bytes(),
            subject.character.as_bytes(),
        )
        .await?
        .then_some(ServiceCode::AlreadyOwned)),
        StoreService::Blessings { count, .. } => {
            let keys = service.blessing_keys()?;
            let fits =
                service_blessings::can_reserve(tx, subject.character.as_bytes(), keys, count)
                    .await?;
            Ok((!fits).then_some(ServiceCode::LimitReached))
        }
        StoreService::InstantRewardAccess { count } => {
            let owned = reward_access::available(
                tx,
                subject.character.as_bytes(),
                subject.world.as_bytes(),
            )
            .await?;
            Ok((owned + i64::from(count) > reward_access::MOST_ACCESSES)
                .then_some(ServiceCode::LimitReached))
        }
        StoreService::TempleTeleport => Ok(temple_teleport::waiting(
            tx,
            subject.character.as_bytes(),
            subject.world.as_bytes(),
        )
        .await?
        .map(|_| ServiceCode::LimitReached)),
        StoreService::WeeklyTaskExpansion => {
            let owned: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_task_board_expansion_deliveries
                     WHERE character_id=$1)",
            )
            .bind(subject.character)
            .fetch_one(&mut **tx)
            .await?;
            Ok(owned.then_some(ServiceCode::AlreadyOwned))
        }
        StoreService::DeathRedemption | StoreService::PremiumTime { .. } => {
            Ok(Some(ServiceCode::Unsupported))
        }
    }
}

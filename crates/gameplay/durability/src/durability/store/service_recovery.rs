//! Purchases of a Store service whose reservation is still open: the answer was
//! lost, or the unit was refunded in a time that this store no longer remembers.
use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    db::{begin_semantic_transaction, commit_semantic_read},
};
use super::character_services::StoreCharacterService;
use super::hireling_model::HirelingStoreAction;
use super::{PurchaseRequest, StoreDurabilityError, StorePurchaseHistoryEntry};
use oteryn_gameplay_native_admission_source::store::service::ServiceCode;
use sqlx::{Row, types::Uuid};

/// The purchase whose decision a buyer asks for.
#[derive(Clone, Debug)]
pub struct StoreServicePurchase {
    pub purchase_id: [u8; 16],
    pub account_id: [u8; 16],
    pub character_id: [u8; 16],
    pub offer_key: String,
    pub catalog_revision: String,
    pub price: u64,
    /// The binding of the request with its customization, if it still has to be
    /// compared with the journal.
    pub binding: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreServiceOutcome {
    pub order_id: [u8; 16],
    pub operation_id: [u8; 16],
    pub code: ServiceCode,
    /// Platform accepted the receipt, or it refunded the unit itself.
    pub published: bool,
}

/// One purchase that holds a reservation and has no decision.
pub struct OpenStoreServicePurchase {
    pub purchase_id: [u8; 16],
    pub account_id: [u8; 16],
    pub character_id: [u8; 16],
    pub world_id: [u8; 16],
    pub state: OpenStoreServiceState,
}

pub enum OpenStoreServiceState {
    /// Sent more than a minute ago and never answered.
    Unanswered(UnansweredStoreService),
    /// Platform accepted it and named this delivery.
    Accepted {
        operation_id: String,
        offer_key: String,
        catalog_revision: String,
    },
    /// The stored reservation cannot be decoded.
    Unreadable,
}

/// The journal keeps only a digest of the offer that was bought.
pub struct UnansweredStoreService {
    binding_digest: Vec<u8>,
    customization: Customization,
}

enum Customization {
    None,
    Hireling(HirelingStoreAction),
    Character(StoreCharacterService),
}

impl OpenStoreServicePurchase {
    /// The journalled request, when `quote` is the binding of the offer that was
    /// bought. The reserved customization is added here.
    pub fn request(
        &self,
        unanswered: &UnansweredStoreService,
        quote: Vec<u8>,
    ) -> Option<PurchaseRequest> {
        let request = PurchaseRequest {
            purchase_request_id: self.purchase_id,
            account_id: self.account_id,
            character_id: self.character_id,
            binding: match &unanswered.customization {
                Customization::None => quote,
                Customization::Hireling(action) => action.purchase_binding(&quote)?,
                Customization::Character(action) => action.purchase_binding(&quote)?,
            },
        };
        (request.binding_digest().as_slice() == unanswered.binding_digest).then_some(request)
    }
}

impl DurabilityRoot {
    /// Page the open service purchases, 16 at a time, in the order of their
    /// purchase ids. `after` is the last one of the previous page.
    pub async fn open_store_service_purchases(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        after: [u8; 16],
    ) -> Result<Vec<OpenStoreServicePurchase>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let rows = sqlx::query(
                        "WITH reserved AS (
                             SELECT purchase_id AS id,NULL::bytea AS action,false AS customized,
                                    NULL::text AS name
                             FROM game_store_service_purchases
                             WHERE purchase_id>$1 AND operation_id IS NULL
                               AND kind IN ('PREY_WILDCARDS','XP_BOOST')
                             UNION ALL
                             SELECT purchase_id,NULL,false,NULL FROM game_charm_expansion_purchases
                             WHERE purchase_id>$1
                             UNION ALL
                             SELECT purchase_id,NULL,false,NULL FROM game_prey_expansion_purchases
                             WHERE purchase_id>$1 AND slot_account_id IS NOT NULL
                             UNION ALL
                             SELECT purchase_request_id,action,false,NULL
                             FROM game_hireling_store_reservations
                             WHERE purchase_request_id>$1 AND state=1 AND kind IN (2,3,4)
                             UNION ALL
                             SELECT purchase_request_id,NULL,true,requested_name
                             FROM game_store_character_service_reservations
                             WHERE purchase_request_id>$1 AND state=1)
                         SELECT p.purchase_request_id,p.account_id,p.character_id,p.binding_digest,
                                COALESCE(p.checkout_world_id,c.world_id) AS world_id,
                                r.action,r.customized,r.name,
                                game_store_accepted_operation(p.answer)::text AS operation,
                                h.offer_key,h.catalog_revision
                         FROM reserved r
                         JOIN store_purchase_requests p ON p.purchase_request_id=r.id
                         JOIN game_character_roots c ON c.character_id=p.character_id
                         LEFT JOIN game_store_purchase_history h
                             ON h.purchase_request_id=p.purchase_request_id
                         WHERE (p.state=1 AND p.created_at<statement_timestamp()-interval '1 minute')
                            OR (p.state=2 AND h.purchase_request_id IS NOT NULL
                                AND game_store_accepted_operation(p.answer) IS NOT NULL
                                AND NOT EXISTS (SELECT 1 FROM game_store_service_decisions d
                                    WHERE d.operation_id=game_store_accepted_operation(p.answer))
                                AND NOT EXISTS (SELECT 1 FROM store_delivery_receipts s
                                    WHERE s.operation_id=game_store_accepted_operation(p.answer))
                                AND NOT EXISTS (SELECT 1 FROM game_store_restore_conflicts x
                                    WHERE x.operation_id=game_store_accepted_operation(p.answer)))
                         ORDER BY p.purchase_request_id LIMIT 16",
                    )
                    .bind(Uuid::from_bytes(after))
                    .fetch_all(&mut *tx)
                    .await?;
                    let mut open = Vec::with_capacity(rows.len());
                    for row in rows {
                        let id = |column: &str| {
                            row.try_get::<Uuid, _>(column).map(|id| *id.as_bytes())
                        };
                        let state = match row.try_get::<Option<String>, _>("operation")? {
                            Some(operation_id) => OpenStoreServiceState::Accepted {
                                operation_id,
                                offer_key: row.try_get("offer_key")?,
                                catalog_revision: row.try_get("catalog_revision")?,
                            },
                            None => match customization(
                                row.try_get("action")?,
                                row.try_get("customized")?,
                                row.try_get("name")?,
                            ) {
                                Some(customization) => {
                                    OpenStoreServiceState::Unanswered(UnansweredStoreService {
                                        binding_digest: row.try_get("binding_digest")?,
                                        customization,
                                    })
                                }
                                None => OpenStoreServiceState::Unreadable,
                            },
                        };
                        open.push(OpenStoreServicePurchase {
                            purchase_id: id("purchase_request_id")?,
                            account_id: id("account_id")?,
                            character_id: id("character_id")?,
                            world_id: id("world_id")?,
                            state,
                        });
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(open)
                })
            })
            .await
    }

    /// Retain the answer to a repeated service purchase without a session. A
    /// refusal releases every reservation of the purchase in the same transaction.
    pub async fn record_store_service_answer(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        request: PurchaseRequest,
        answer: Vec<u8>,
        history: Option<StorePurchaseHistoryEntry>,
    ) -> Result<Vec<u8>, StoreDurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        self.retain_store_answer(request, answer, history, Some((recovery, None)))
            .await
    }

    /// The decision of a service purchase that this store already made. A request
    /// that was linked to an earlier purchase answers for that purchase.
    pub async fn read_store_service_outcome(
        &self,
        purchase: &StoreServicePurchase,
    ) -> Result<Option<StoreServiceOutcome>, DurabilityError> {
        let purchase = purchase.clone();
        let binding_digest = purchase.binding.clone().map(|binding| {
            PurchaseRequest {
                purchase_request_id: purchase.purchase_id,
                account_id: purchase.account_id,
                character_id: purchase.character_id,
                binding,
            }
            .binding_digest()
            .to_vec()
        });
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let row: Option<(Uuid, Uuid, String, bool)> = sqlx::query_as(
                        "SELECT h.order_id,d.operation_id,d.result_code,
                                d.local_only OR EXISTS (
                                    SELECT 1 FROM game_store_service_receipts r
                                    WHERE r.operation_id=d.operation_id
                                      AND r.acknowledged_at IS NOT NULL)
                         FROM store_purchase_requests p
                         JOIN game_store_purchase_history h
                             ON h.purchase_request_id=p.purchase_request_id
                         JOIN game_store_service_decisions d
                             ON d.operation_id=game_store_accepted_operation(p.answer)
                         WHERE p.purchase_request_id=COALESCE((
                                 SELECT original_id FROM game_store_purchase_retries
                                 WHERE retry_id=$1),$1)
                           AND p.state=2 AND p.account_id=$2 AND p.character_id=$3
                           AND h.offer_key=$4
                           AND (p.purchase_request_id<>$1
                                OR (h.catalog_revision=$5 AND h.price=$6
                                    AND ($7::bytea IS NULL OR p.binding_digest=$7)))",
                    )
                    .bind(Uuid::from_bytes(purchase.purchase_id))
                    .bind(Uuid::from_bytes(purchase.account_id))
                    .bind(Uuid::from_bytes(purchase.character_id))
                    .bind(&purchase.offer_key)
                    .bind(&purchase.catalog_revision)
                    // A price no column can hold matches no purchase; the read did not fail.
                    .bind(i64::try_from(purchase.price).ok())
                    .bind(binding_digest)
                    .fetch_optional(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    row.map(|(order, operation, code, published)| {
                        Ok(StoreServiceOutcome {
                            order_id: *order.as_bytes(),
                            operation_id: *operation.as_bytes(),
                            code: ServiceCode::parse(&code)
                                .ok_or(DurabilityError::InvalidStoredState)?,
                            published,
                        })
                    })
                    .transpose()
                })
            })
            .await
    }

    /// Whether this store decided a service, so that a restore must be able to
    /// decide a reopened one. The control role may read it.
    pub async fn has_store_service_decision(&self) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let found = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_store_service_decisions)",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(found)
                })
            })
            .await
    }
}

fn customization(
    action: Option<Vec<u8>>,
    character: bool,
    name: Option<String>,
) -> Option<Customization> {
    Some(match (action, character, name) {
        (Some(action), ..) => Customization::Hireling(serde_json::from_slice(&action).ok()?),
        (None, true, Some(name)) => Customization::Character(StoreCharacterService::Rename(name)),
        (None, true, None) => Customization::Character(StoreCharacterService::SexChange),
        (None, false, _) => Customization::None,
    })
}

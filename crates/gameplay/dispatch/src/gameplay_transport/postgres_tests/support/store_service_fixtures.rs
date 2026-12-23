//! A scripted Platform and Store service purchases for the SERVICE unit cases.
#![allow(clippy::expect_used)]

use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{platform_answer, platform_bytes, sha256, uuid};
use crate::gameplay_transport::store::active_catalogue_revision;
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

pub(super) const CHARACTER: u8 = 41;
pub(super) const OFFER: &str = "store:prey-wildcards-5";
pub(super) const PRICE: u64 = 25;

#[derive(Default)]
pub(super) struct Script {
    /// Exact intents in list order.
    pub(super) listed: Vec<Value>,
    /// Intents that Platform still answers but does not list.
    pub(super) unlisted: Vec<Value>,
    pub(super) refunded: BTreeSet<String>,
    pub(super) receipts: Vec<Value>,
    /// The units whose price went back to the buyer, with the code that caused it.
    pub(super) refunds: BTreeMap<String, String>,
    pub(super) purchases: Vec<Value>,
    /// The order and the operation of the next purchase; `None` is a conflict.
    pub(super) accept: Option<(String, String)>,
    /// Platform does not answer receipts. They are kept in `lost`.
    pub(super) lose_receipts: bool,
    pub(super) lost: Vec<Value>,
    /// The only receipt that Platform takes for an operation. With `None` every
    /// receipt conflicts.
    pub(super) held: BTreeMap<String, Option<Value>>,
}

#[derive(Clone, Default)]
pub(super) struct Platform(pub(super) Arc<Mutex<Script>>);

impl Platform {
    pub(super) fn client(&self) -> StoreClient {
        StoreClient::new(Box::new(self.clone()), "oteryn-game/store-consumer".into())
    }

    pub(super) fn receipts(&self) -> Vec<(Value, Value)> {
        let script = self.0.lock().expect("script");
        script
            .receipts
            .iter()
            .map(|receipt| {
                (
                    receipt["operation_id"].clone(),
                    receipt["result_code"].clone(),
                )
            })
            .collect()
    }
}

impl StoreTransport for Platform {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        let request: Value = serde_json::from_str(body).expect("request");
        let answer = self
            .0
            .lock()
            .expect("script")
            .answer(operation, &request, body);
        Box::pin(async move { answer })
    }
}

impl Script {
    /// Give a unit back once: after a refused delivery, or when it was taken back.
    fn refund(&mut self, receipt: &Value) {
        let revoked = receipt["operation_kind"] == "REVOKE_UNCLAIMED";
        if revoked != (receipt["outcome"] == "COMMITTED") {
            return;
        }
        let mut unit = &receipt["operation_id"];
        if revoked {
            let mut intents = self.listed.iter().chain(&self.unlisted);
            match intents.find(|intent| intent["operation_id"] == *unit) {
                Some(intent) => unit = &intent["delivery_operation_id"],
                None => return,
            }
        }
        let unit = unit.as_str().expect("unit").to_owned();
        let code = receipt["result_code"].as_str().expect("code").to_owned();
        self.refunds.entry(unit).or_insert(code);
    }

    fn answer(
        &mut self,
        operation: Operation,
        request: &Value,
        body: &str,
    ) -> Result<Vec<u8>, TransportFailure> {
        match operation {
            Operation::ListPendingStoreOperationsV1 | Operation::ListStoreOperationStatesV1 => {
                let states = operation == Operation::ListStoreOperationStatesV1;
                let after: u64 = request["after_source_revision"]
                    .as_str()
                    .expect("cursor")
                    .parse()
                    .expect("revision");
                let entries: Vec<_> = self
                    .listed
                    .iter()
                    .filter(|intent| {
                        intent["source_revision"]
                            .as_str()
                            .and_then(|revision| revision.parse().ok())
                            .is_some_and(|revision: u64| revision > after)
                    })
                    .map(|intent| {
                        let mut entry = json!({
                            "operation_kind": intent["operation_kind"],
                            "operation_id": intent["operation_id"],
                            "source_revision": intent["source_revision"],
                        });
                        if states {
                            entry["state"] = "REOPENED".into();
                            entry["receipt_digest"] = Value::Null;
                            entry["recovery_generation"] = Value::Null;
                        }
                        entry
                    })
                    .collect();
                let page = if states { "operations" } else { "pending" };
                Ok(platform_bytes(
                    &json!({"contract_version": 1, page: entries}),
                ))
            }
            Operation::ReadStoreOperationIntentV1 => {
                let id = request["operation_id"].as_str().expect("operation");
                if self.refunded.contains(id) {
                    return Err(TransportFailure::Conflict);
                }
                self.listed
                    .iter()
                    .chain(&self.unlisted)
                    .find(|intent| intent["operation_id"] == id)
                    .map(service_bytes)
                    .ok_or(TransportFailure::NotFound)
            }
            Operation::PublishStoreDeliveryReceiptV1 => {
                if self.lose_receipts {
                    self.lost.push(request.clone());
                    return Err(TransportFailure::Unavailable);
                }
                let id = &request["operation_id"];
                if let Some(held) = self.held.get(id.as_str().expect("operation"))
                    && held.as_ref() != Some(request)
                {
                    return Err(TransportFailure::Conflict);
                }
                if let Some(intent) = self
                    .listed
                    .iter()
                    .chain(&self.unlisted)
                    .find(|intent| intent["operation_id"] == *id)
                {
                    assert_eq!(request["binding_digest"], sha256(&service_bytes(intent)));
                }
                self.refund(request);
                // Platform hands out an operation only while it has no receipt.
                self.listed.retain(|intent| intent["operation_id"] != *id);
                self.receipts.push(request.clone());
                Ok(platform_bytes(
                    &json!({"contract_version": 1, "result": "accepted"}),
                ))
            }
            Operation::PurchaseStoreOfferV1 => {
                self.purchases.push(request.clone());
                let (order, operation) = self.accept.take().ok_or(TransportFailure::Conflict)?;
                let accepted = Some((order.as_str(), operation.as_str()));
                let mut answer = platform_answer(request, accepted, 1_000, body);
                answer["units"][0]["unit_kind"] = "SERVICE".into();
                Ok(platform_bytes(&answer))
            }
            _ => Err(TransportFailure::NotFound),
        }
    }
}

pub(super) fn service_bytes(intent: &Value) -> Vec<u8> {
    let fields = if intent["operation_kind"] == "DELIVER" {
        "contract_version operation_kind issuer_authority source_revision operation_id \
         order_id purchase_request_id entitlement_id account_id character_id world_id product_id \
         product_version unit_kind catalog_revision offer_key grant_key grant_revision quantity \
         issued_at_source audience"
    } else {
        "contract_version operation_kind issuer_authority source_revision operation_id \
         delivery_operation_id entitlement_id account_id product_id product_version unit_kind \
         reversal_reason issued_at_source audience"
    };
    let parts: Vec<_> = fields
        .split_whitespace()
        .map(|field| format!("\"{field}\":{}", intent[field]))
        .collect();
    format!("{{{}}}", parts.join(",")).into_bytes()
}

pub(super) fn revision() -> &'static str {
    active_catalogue_revision()
}

/// One purchase of the small Prey wildcard pack. Its ids derive from one seed.
pub(super) struct Unit<'a> {
    pub(super) h: &'a Harness,
    pub(super) account: [u8; 16],
    pub(super) world: [u8; 16],
    pub(super) seed: u8,
}

impl Unit<'_> {
    pub(super) fn purchase(&self) -> String {
        uuid(&id(self.seed))
    }

    pub(super) fn operation(&self) -> String {
        uuid(&id(self.seed + 1))
    }

    pub(super) fn order(&self) -> String {
        uuid(&id(self.seed + 2))
    }

    pub(super) fn intent(&self, revision: &str) -> Value {
        json!({
            "contract_version": 1, "operation_kind": "DELIVER",
            "issuer_authority": "OTERYN_PLATFORM_STORE_AUTHORITY",
            "source_revision": self.seed.to_string(), "operation_id": self.operation(),
            "order_id": self.order(), "purchase_request_id": self.purchase(),
            "entitlement_id": uuid(&id(self.seed + 3)), "account_id": uuid(&self.account),
            "character_id": uuid(&id(CHARACTER)), "world_id": uuid(&self.world),
            "product_id": "oteryn.store.character_service", "product_version": "1",
            "unit_kind": "SERVICE", "catalog_revision": revision, "offer_key": OFFER,
            "grant_key": OFFER, "grant_revision": "1", "quantity": 1,
            "issued_at_source": "1792756810", "audience": "OTERYN_GAME_STORE",
        })
    }

    /// The operation that takes the unit back.
    pub(super) fn refund(&self) -> String {
        uuid(&id(self.seed + 4))
    }

    pub(super) fn refund_intent(&self) -> Value {
        json!({
            "contract_version": 1, "operation_kind": "REVOKE_UNCLAIMED",
            "issuer_authority": "OTERYN_PLATFORM_STORE_AUTHORITY",
            "source_revision": (self.seed + 4).to_string(), "operation_id": self.refund(),
            "delivery_operation_id": self.operation(),
            "entitlement_id": uuid(&id(self.seed + 3)), "account_id": uuid(&self.account),
            "product_id": "oteryn.store.character_service", "product_version": "1",
            "unit_kind": "SERVICE", "reversal_reason": "REFUND",
            "issued_at_source": "1792756811", "audience": "OTERYN_GAME_STORE",
        })
    }

    /// Write a state that no writer of this store leaves behind.
    pub(super) async fn force(&self, sql: &str) -> TestResult {
        let sql = sql
            .replace("{p}", &self.purchase())
            .replace("{o}", &self.operation());
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&mut *tx)
            .await?;
        assert_eq!(changed.rows_affected(), 1);
        Ok(tx.commit().await?)
    }

    /// The journal, history and reservation of a confirmed purchase. Their own
    /// writers are proven elsewhere.
    pub(super) async fn reserve(&self, answered: bool) -> TestResult {
        use oteryn_gameplay_economy::store as rules;
        let quote = rules::PurchaseStoreOffer {
            purchase_request_id: rules::PurchaseRequestId::from_bytes(id(self.seed))
                .map_err(debug)?,
            account_id: crate::domain::AccountId::from_bytes(self.account).map_err(debug)?,
            character_id: crate::domain::CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
            offer_key: OFFER.into(),
            catalog_revision: revision().into(),
            price: PRICE,
            currency: rules::CurrencyKind::TibiaCoin,
        };
        let binding = sha256(&quote.binding_digest());
        let (p, a, c, w) = (
            self.purchase(),
            uuid(&self.account),
            uuid(&id(CHARACTER)),
            uuid(&self.world),
        );
        let (order, operation, revision) = (self.order(), self.operation(), revision());
        let (state, answer) = if answered {
            let answer = json!({
                "result": "ACCEPTED", "order_id": order, "operation_ids": [operation],
            });
            (2, format!("convert_to('{answer}','UTF8')"))
        } else {
            (1, "NULL".into())
        };
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer,created_at)
             VALUES ('{p}','{a}','{c}','\\x{binding}',{state},{answer},
                     statement_timestamp()-interval '1 hour');
             INSERT INTO game_store_service_purchases
                 (purchase_id,account_id,world_id,kind,amount,character_id,blessing_keys)
             VALUES ('{p}','{a}','{w}','PREY_WILDCARDS',5,'{c}','{{}}');"
        )))
        .execute(&mut *tx)
        .await?;
        if answered {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "INSERT INTO game_store_purchase_history
                     (purchase_request_id,account_id,character_id,order_id,offer_key,
                      catalog_revision,price,currency,purchased_at_ms)
                 VALUES ('{p}','{a}','{c}','{order}','{OFFER}','{revision}',{PRICE},'TIBIA_COIN',1)"
            )))
            .execute(&mut *tx)
            .await?;
        }
        Ok(tx.commit().await?)
    }

    pub(super) async fn check(&self, sql: &str) -> TestResult<bool> {
        let sql = sql
            .replace("{p}", &self.purchase())
            .replace("{o}", &self.operation());
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&self.h.pool)
            .await?)
    }

    pub(super) async fn reserved(&self) -> TestResult<bool> {
        self.check(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_purchases
             WHERE purchase_id='{p}' AND operation_id IS NULL)",
        )
        .await
    }

    pub(super) async fn decided(&self) -> TestResult<bool> {
        self.check(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_decisions WHERE operation_id='{o}')",
        )
        .await
    }
}

pub(super) async fn buyer(h: &Harness) -> TestResult<([u8; 16], [u8; 16])> {
    let (account, world): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT account_id,world_id FROM game_character_roots WHERE character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(CHARACTER)))
    .fetch_one(&h.pool)
    .await?;
    Ok((*account.as_bytes(), *world.as_bytes()))
}

pub(super) async fn wildcards(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(balance),0)::bigint FROM game_account_prey_wildcards",
    )
    .fetch_one(&h.pool)
    .await?)
}

/// Run one scenario on its own database, or nothing without PostgreSQL.
pub(super) fn case(
    tag: &'static str,
    exercise: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(tag, move || {
        run(async move |admin| {
            let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result = exercise(&harness).await;
            harness.cleanup().await?;
            result
        })
    })
}

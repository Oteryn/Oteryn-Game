//! Store services without a buyer session: the worker decides listed services,
//! closes refunded purchases and repeats a lost purchase, and the restore tool
//! settles what Platform reopened.
#![allow(clippy::expect_used)]

use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{platform_answer, platform_bytes, sha256, uuid};
use crate::gameplay_transport::store::PLATFORM_SERVICES;
use crate::gameplay_transport::store::service_worker::Worker;
use crate::gameplay_transport::{
    StoreServiceRestoreError, restore_store_services, run_store_receipt_outbox,
};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CHARACTER: u8 = 41;
const OFFER: &str = "store:prey-wildcards-5";
const PRICE: u64 = 25;

#[derive(Default)]
struct Script {
    /// Exact DELIVER intents in list order.
    listed: Vec<Value>,
    refunded: BTreeSet<String>,
    receipts: Vec<Value>,
    purchases: Vec<Value>,
    /// The order and the operation of the next purchase; `None` is a conflict.
    accept: Option<(String, String)>,
}

#[derive(Clone, Default)]
struct Platform(Arc<Mutex<Script>>);

impl Platform {
    fn client(&self) -> StoreClient {
        StoreClient::new(Box::new(self.clone()), "oteryn-game/store-consumer".into())
    }

    fn receipts(&self) -> Vec<(Value, Value)> {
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
                            "operation_kind": "DELIVER",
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
                    .find(|intent| intent["operation_id"] == id)
                    .map(service_bytes)
                    .ok_or(TransportFailure::NotFound)
            }
            Operation::PublishStoreDeliveryReceiptV1 => {
                let id = &request["operation_id"];
                if let Some(intent) = self
                    .listed
                    .iter()
                    .find(|intent| intent["operation_id"] == *id)
                {
                    assert_eq!(request["binding_digest"], sha256(&service_bytes(intent)));
                }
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

fn service_bytes(intent: &Value) -> Vec<u8> {
    let fields = "contract_version operation_kind issuer_authority source_revision operation_id \
         order_id purchase_request_id entitlement_id account_id character_id world_id product_id \
         product_version unit_kind catalog_revision offer_key grant_key grant_revision quantity \
         issued_at_source audience";
    let parts: Vec<_> = fields
        .split_whitespace()
        .map(|field| format!("\"{field}\":{}", intent[field]))
        .collect();
    format!("{{{}}}", parts.join(",")).into_bytes()
}

fn revision() -> &'static str {
    &PLATFORM_SERVICES.as_ref().expect("service catalogue").0
}

/// One purchase of the small Prey wildcard pack. Its ids derive from one seed.
struct Unit<'a> {
    h: &'a Harness,
    account: [u8; 16],
    world: [u8; 16],
    seed: u8,
}

impl Unit<'_> {
    fn purchase(&self) -> String {
        uuid(&id(self.seed))
    }

    fn operation(&self) -> String {
        uuid(&id(self.seed + 1))
    }

    fn order(&self) -> String {
        uuid(&id(self.seed + 2))
    }

    fn intent(&self, revision: &str) -> Value {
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

    /// The journal, history and reservation of a confirmed purchase. Their own
    /// writers are proven elsewhere.
    async fn reserve(&self, answered: bool) -> TestResult {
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

    async fn check(&self, sql: &str) -> TestResult<bool> {
        let sql = sql
            .replace("{p}", &self.purchase())
            .replace("{o}", &self.operation());
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&self.h.pool)
            .await?)
    }

    async fn reserved(&self) -> TestResult<bool> {
        self.check(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_purchases
             WHERE purchase_id='{p}' AND operation_id IS NULL)",
        )
        .await
    }

    async fn decided(&self) -> TestResult<bool> {
        self.check(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_decisions WHERE operation_id='{o}')",
        )
        .await
    }
}

async fn buyer(h: &Harness) -> TestResult<([u8; 16], [u8; 16])> {
    let (account, world): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT account_id,world_id FROM game_character_roots WHERE character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(CHARACTER)))
    .fetch_one(&h.pool)
    .await?;
    Ok((*account.as_bytes(), *world.as_bytes()))
}

async fn wildcards(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(balance),0)::bigint FROM game_account_prey_wildcards",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn settle(h: &Harness) -> TestResult {
    let (account, world) = buyer(h).await?;
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let platform = Platform::default();

    // A service of an unknown catalogue stays pending behind an alarm and does not
    // hold up the next one.
    let (unknown, known) = (unit(60), unit(65));
    known.reserve(true).await?;
    platform.0.lock().expect("script").listed =
        vec![unknown.intent(&"1".repeat(64)), known.intent(revision())];
    let delivered = async {
        while platform.receipts().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        () = run_store_receipt_outbox(&h.root, &authority, platform.client()) => {
            return Err("Store worker exited".into());
        }
        result = tokio::time::timeout(Duration::from_secs(20), delivered) => {
            result.map_err(|_| "Store worker did not deliver the service")?;
        }
    }
    assert_eq!(
        platform.receipts(),
        [(known.operation().into(), "STORE_OK".into())]
    );
    assert_eq!(wildcards(h).await?, 5);
    assert!(!unknown.decided().await?);
    platform.0.lock().expect("script").listed.clear();

    // Platform refunded an undelivered unit: only the reservation goes away.
    let refunded = unit(70);
    refunded.reserve(true).await?;
    platform
        .0
        .lock()
        .expect("script")
        .refunded
        .insert(refunded.operation());
    let mut client = platform.client();
    Worker::default()
        .settle_purchases(&h.root, &authority, &mut client)
        .await;
    assert!(!refunded.reserved().await?);
    assert_eq!(platform.receipts().len(), 1);

    // A conflict may hide an accepted purchase, so the reservation stays and the
    // same worker does not ask again.
    let lost = unit(75);
    lost.reserve(false).await?;
    let mut worker = Worker::default();
    for _ in 0..3 {
        worker
            .settle_purchases(&h.root, &authority, &mut client)
            .await;
    }
    assert_eq!(platform.0.lock().expect("script").purchases.len(), 1);
    assert!(lost.reserved().await?);

    // The answer of the repeated request is kept with its history.
    platform.0.lock().expect("script").accept = Some((lost.order(), lost.operation()));
    Worker::default()
        .settle_purchases(&h.root, &authority, &mut client)
        .await;
    {
        let script = platform.0.lock().expect("script");
        assert_eq!(script.purchases.len(), 2);
        assert_eq!(script.purchases[0], script.purchases[1]);
        assert_eq!(script.purchases[1]["offer_key"], OFFER);
        assert_eq!(script.purchases[1]["unit_price"], PRICE.to_string());
    }
    assert!(
        lost.check(
            "SELECT EXISTS (SELECT 1 FROM store_purchase_requests p
                 JOIN game_store_purchase_history h USING (purchase_request_id)
                 WHERE p.purchase_request_id='{p}' AND p.state=2)"
        )
        .await?
    );
    assert!(lost.reserved().await?);
    assert_eq!(wildcards(h).await?, 5);
    eprintln!("STORE_SERVICE_WORKER_CASE_COMPLETED");
    Ok(())
}

async fn restore(h: &Harness) -> TestResult {
    let (account, world) = buyer(h).await?;
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let previous = seal.record().recovery_generation;
    let issued_at = seal.record().issued_at + 1;
    drop(seal);
    let transition = h
        .recovery
        .begin_recovery(previous, id(181), issued_at)
        .map_err(debug)?;
    h.root
        .reconcile_character_recovery(&transition)
        .await
        .map_err(debug)?;
    drop(transition);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let platform = Platform::default();
    let mut client = platform.client();

    // One unknown catalogue stops the tool before its first decision.
    let (kept, forgotten, unknown) = (unit(60), unit(65), unit(70));
    kept.reserve(true).await?;
    platform.0.lock().expect("script").listed = vec![
        kept.intent(revision()),
        forgotten.intent(revision()),
        unknown.intent(&"1".repeat(64)),
    ];
    let refused = restore_store_services(&h.root, &authority, &mut client).await;
    assert!(
        matches!(&refused, Err(StoreServiceRestoreError::Unsettled { operation_id, .. })
            if *operation_id == unknown.operation()),
        "{refused:?}"
    );
    assert!(!kept.decided().await?);
    assert!(platform.receipts().is_empty());

    // The restored state still holds one purchase. It lost the other.
    platform.0.lock().expect("script").listed.pop();
    let settled = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(settled, 2);
    assert_eq!(
        platform.receipts(),
        [
            (kept.operation().into(), "STORE_OK".into()),
            (
                forgotten.operation().into(),
                "STORE_SERVICE_TARGET_INELIGIBLE".into()
            ),
        ]
    );
    let generation = (previous + 1).to_string();
    assert!(
        platform
            .0
            .lock()
            .expect("script")
            .receipts
            .iter()
            .all(|receipt| receipt["recovery_generation"] == generation.as_str())
    );
    assert_eq!(wildcards(h).await?, 5);
    // Nothing is left for a second run.
    let again = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(again, 0);
    assert_eq!(platform.receipts().len(), 2);
    eprintln!("STORE_SERVICE_RESTORE_CASE_COMPLETED");
    Ok(())
}

fn case(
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

#[test]
fn store_service_worker_settles_services_without_a_session() -> TestResult {
    case("store_service_worker", settle)
}

#[test]
fn store_service_restore_gives_every_reopened_service_a_receipt() -> TestResult {
    case("store_service_restore", restore)
}

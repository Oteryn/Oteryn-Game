use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::store_fixtures::{platform_bytes, sha256, uuid};
use crate::gameplay_transport::store::delivery_status::reconcile_delivery_status_page;
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{
    OperationCursor, StoreClient, StoreTransport, TransportFailure,
};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

const INTENT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/contracts/admin-control/v1/fixtures/gpo-13/intent.deliver-premium-time.json"
));
const PENDING: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/contracts/admin-control/v1/fixtures/gpo-13/state.pending.json"
));
const RECEIPT_ANSWER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/contracts/admin-control/v1/fixtures/gpo-13/receipt-answer.json"
));
type Exchanges = Arc<Mutex<Vec<(Operation, String)>>>;

struct Platform {
    intent: String,
    exchanges: Exchanges,
}

impl StoreTransport for Platform {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>> {
        Box::pin(async move {
            self.exchanges
                .lock()
                .map_err(|_| TransportFailure::Unavailable)?
                .push((operation, body.to_owned()));
            let answer = match operation {
                Operation::ListStoreOperationStatesV1 => PENDING,
                Operation::ReadStoreOperationIntentV1 => &self.intent,
                Operation::PublishStoreDeliveryReceiptV1 => RECEIPT_ANSWER,
                _ => return Err(TransportFailure::InvalidResponse),
            };
            Ok(answer.trim_end().as_bytes().to_vec())
        })
    }
}

#[derive(Clone, Copy)]
enum Case {
    Retained,
    NoDecision,
    IntentConflict,
    Obsolete,
}

fn check(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("gpo13-store-delivery-status", move || {
        run(async move |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "gpo13_store_status", true, false)
                    .await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let generation = seal.record().recovery_generation;
            let issued_at = seal.record().issued_at;
            drop(seal);

            let intent: Value = serde_json::from_str(INTENT)?;
            let operation_id = intent["operation_id"]
                .as_str()
                .ok_or("missing operation ID")?;
            let operation = *sqlx::types::Uuid::parse_str(operation_id)?.as_bytes();
            let binding = sha256(INTENT.trim_end().as_bytes());
            let registration = if matches!(case, Case::NoDecision) {
                None
            } else {
                Some(
                    harness
                        .root
                        .record_premium_store_registration(
                            operation,
                            binding.clone(),
                            Some(generation),
                        )
                        .await
                        .map_err(debug)?
                        .ok_or("Premium Time decision was not retained")?,
                )
            };
            if matches!(case, Case::Obsolete) {
                let transition = harness
                    .recovery
                    .begin_recovery(generation, id(181), issued_at + 1)
                    .map_err(debug)?;
                harness
                    .root
                    .reconcile_character_recovery(&transition)
                    .await
                    .map_err(debug)?;
            }

            let exchanges = Exchanges::default();
            let served_intent = if matches!(case, Case::IntentConflict) {
                let mut conflicting = intent.clone();
                let quantity = intent["quantity"].as_u64().ok_or("missing quantity")?;
                conflicting["quantity"] = quantity.checked_add(1).ok_or("invalid quantity")?.into();
                String::from_utf8(platform_bytes(&conflicting))?
            } else {
                INTENT.to_owned()
            };
            let mut client = StoreClient::new(
                Box::new(Platform {
                    intent: served_intent,
                    exchanges: Arc::clone(&exchanges),
                }),
                "oteryn-game/store-consumer".into(),
            );
            // Two full scans from the start cursor reproduce a lost acknowledgement.
            for _ in 0..2 {
                let next = reconcile_delivery_status_page(
                    &harness.root,
                    &mut client,
                    &OperationCursor::default(),
                )
                .await
                .map_err(debug)?;
                assert_eq!(next.after_operation_id, uuid(&operation));
                assert_eq!(next.after_source_revision, intent["source_revision"]);
            }
            {
                let history = exchanges
                    .lock()
                    .map_err(|_| "Store exchange history poisoned")?;
                let reads = history
                    .iter()
                    .filter(|(op, _)| *op == Operation::ReadStoreOperationIntentV1)
                    .count();
                let mut receipts = history.iter().filter_map(|(op, body)| {
                    (*op == Operation::PublishStoreDeliveryReceiptV1).then_some(body)
                });
                match case {
                    Case::Retained => {
                        assert_eq!(reads, 2);
                        let first = receipts.next().ok_or("no recovered receipt")?;
                        assert_eq!(Some(first), receipts.next());
                        assert!(receipts.next().is_none());
                        let receipt: Value = serde_json::from_str(first)?;
                        let (generation, decided_at) = registration.ok_or("missing decision")?;
                        assert_eq!(receipt["binding_digest"], binding);
                        assert_eq!(receipt["operation_id"], intent["operation_id"]);
                        assert_eq!(receipt["delivered_quantity"], intent["quantity"]);
                        assert_eq!(receipt["recovery_generation"], generation);
                        assert_eq!(receipt["decided_at"], decided_at.to_string());
                    }
                    Case::IntentConflict => {
                        assert_eq!(reads, 2);
                        assert!(receipts.next().is_none());
                    }
                    Case::NoDecision | Case::Obsolete => {
                        assert_eq!(reads, 0);
                        assert!(receipts.next().is_none());
                    }
                }
            }
            if matches!(case, Case::NoDecision) {
                assert!(
                    harness
                        .root
                        .read_current_premium_store_registration(operation)
                        .await
                        .map_err(debug)?
                        .is_none()
                );
            }
            harness.cleanup().await
        })
    })
}

#[test]
fn gpo13_periodic_reconciliation_republishes_a_retained_premium_decision_byte_identically()
-> TestResult {
    check(Case::Retained)
}

#[test]
fn gpo13_periodic_reconciliation_never_issues_a_premium_decision() -> TestResult {
    check(Case::NoDecision)
}

#[test]
fn gpo13_periodic_reconciliation_refuses_conflicting_immutable_intent_bytes() -> TestResult {
    check(Case::IntentConflict)
}

#[test]
fn gpo13_periodic_reconciliation_refuses_an_obsolete_local_registration() -> TestResult {
    check(Case::Obsolete)
}

struct LivenessPlatform {
    poison: String,
    valid: String,
    intent: Vec<u8>,
    exchanges: Arc<Mutex<DeliveryObservations>>,
}

#[derive(Default)]
struct DeliveryObservations {
    poison_reads: u64,
    sweep: u64,
    last_poison_sweep: Option<u64>,
    valid_receipt: bool,
}

impl StoreTransport for LivenessPlatform {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>> {
        Box::pin(async move {
            let request: Value = serde_json::from_str(body).map_err(|_| TransportFailure::InvalidResponse)?;
            let mut page: Value = serde_json::from_str(PENDING).map_err(|_| TransportFailure::InvalidResponse)?;
            let mut poison = page["operations"][0].clone();
            poison["operation_id"] = self.poison.as_str().into();
            poison["source_revision"] = "100".into();
            match operation {
                Operation::ListStoreOperationStatesV1 => {
                    if request["after_operation_id"] == self.valid {
                        page["operations"] = serde_json::json!([]);
                    } else if request["after_operation_id"] != self.poison {
                        self.exchanges.lock().map_err(|_| TransportFailure::Unavailable)?.sweep += 1;
                        page["operations"] = serde_json::json!([poison, page["operations"][0]]);
                    }
                    Ok(platform_bytes(&page))
                }
                Operation::ReadStoreOperationIntentV1 if request["operation_id"] == self.poison => {
                    let mut history = self.exchanges.lock().map_err(|_| TransportFailure::Unavailable)?;
                    history.poison_reads += 1;
                    history.last_poison_sweep = Some(history.sweep);
                    Err(TransportFailure::Conflict)
                }
                Operation::ReadStoreOperationIntentV1 if request["operation_id"] == self.valid => {
                    Ok(self.intent.clone())
                }
                Operation::PublishStoreDeliveryReceiptV1 if request["operation_id"] == self.valid => {
                    self.exchanges.lock().map_err(|_| TransportFailure::Unavailable)?.valid_receipt = true;
                    Ok(RECEIPT_ANSWER.trim_end().as_bytes().to_vec())
                }
                _ => Err(TransportFailure::InvalidResponse),
            }
        })
    }
}

#[test]
fn delivery_status_worker_liveness_parks_refused_intent_and_publishes_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "delivery_liveness", true, false).await?;
        scenario_thread::with_fixture(h, exercise_liveness).await
    })
}

async fn exercise_liveness(h: &Harness) -> TestResult {
    use super::worker_liveness::{self, Disposition, Item, Observation, Violations};

    let seal = h.recovery.seal_current().map_err(debug)?;
    let generation = seal.record().recovery_generation;
    drop(seal);
    let intent: Value = serde_json::from_str(INTENT)?;
    let valid = *sqlx::types::Uuid::parse_str(intent["operation_id"].as_str().ok_or("delivery ID")?)?.as_bytes();
    let poison = id(93);
    let exchanges = Arc::new(Mutex::new(DeliveryObservations::default()));
    let mut client = StoreClient::new(
        Box::new(LivenessPlatform {
            poison: uuid(&poison),
            valid: uuid(&valid),
            intent: INTENT.trim_end().as_bytes().to_vec(),
            exchanges: Arc::clone(&exchanges),
        }),
        "oteryn-game/store-consumer".into(),
    );
    let mut cursor = OperationCursor::default();
    let outcome = worker_liveness::exercise(
        4,
        async |item| {
            super::maintain_ready(&h.root).await?;
            let operation = match item { Item::Poison => poison, Item::Valid => valid };
            let bound = sha256(INTENT.trim_end().as_bytes());
            h.root.record_premium_store_registration(operation, bound, Some(generation))
                .await.map_err(debug)?.ok_or("retained delivery registration")?;
            Ok(())
        },
        async || {
            super::maintain_ready(&h.root).await?;
            cursor = reconcile_delivery_status_page(&h.root, &mut client, &cursor).await.map_err(debug)?;
            Ok(())
        },
        async || {
            let history = exchanges.lock().map_err(|_| "delivery exchange history")?;
            // Retained registrations are publication evidence. A refusal must
            // have its own terminal state before the next sweep starts.
            Ok(Observation {
                poison: match history.last_poison_sweep {
                    Some(last) if history.sweep > last => Disposition::Parked,
                    _ => Disposition::Pending,
                },
                valid: if history.valid_receipt { Disposition::Completed } else { Disposition::Pending },
                poison_attempts: history.poison_reads,
            })
        },
    ).await?;
    assert!(exchanges.lock().map_err(|_| "delivery exchange history")?.poison_reads > 0);
    worker_liveness::assert_allowlisted("delivery-status-intent", outcome, Violations::POISON_PENDING);
    Ok(())
}

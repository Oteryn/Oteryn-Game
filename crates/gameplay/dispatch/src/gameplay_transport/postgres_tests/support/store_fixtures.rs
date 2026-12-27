#![allow(clippy::expect_used)]

use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use super::fixture::{Harness, debug, id};

use super::TestResult;

use crate::foundation::{CommandStatus, MessageType, decode_wire_envelope};

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS,
    serve_admitted,
};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::native_admission_source::descriptor::Operation;

use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};

use oteryn_protocol_oteryn::store as wire;

use std::collections::BTreeMap;

use std::sync::{Arc, Mutex as SyncMutex};

use sha2::{Digest, Sha256};

#[derive(Default)]
pub(super) struct Ledger {
    pub(super) balance: u64,
    pub(super) fail_balance: bool,
    pub(super) fail_balance_after_receipt: bool,
    pub(super) world: String,
    pub(super) purchases: usize,
    pub(super) debits: Vec<u64>,
    pub(super) intents: BTreeMap<String, serde_json::Value>,
    pub(super) receipts: usize,
    /// The refused SERVICE operations whose price went back to the buyer, with the code.
    pub(super) refunds: BTreeMap<String, String>,
    /// Every unit of a pack names the first stack of the offer.
    pub(super) repeat_first_unit: bool,
    /// The answers to REVOKE_UNCLAIMED operations: the result code and the revoked count.
    pub(super) revocations: BTreeMap<String, (String, Option<u64>)>,
    pub(super) fail_receipt: bool,
    pub(super) lose_next_delivery_receipt_ack: bool,
    pub(super) recovery_generation: Option<String>,
    pub(super) advertise_claims: bool,
    pub(super) advertise_deliveries: bool,
    pub(super) claims: usize,
    pub(super) reopened: bool,
    pub(super) restore_conflicts: Vec<String>,
    pub(super) claim_reads: usize,
    pub(super) slow_claim_reads: Option<Arc<SlowClaimReads>>,
    pub(super) receipt_ready: Arc<tokio::sync::Notify>,
    pub(super) malformed: bool,
    pub(super) premium_days: Option<u16>,
    pub(super) service_grants: bool,
    pub(super) entitlement_override: Option<String>,
    pub(super) unit_kind_override: Option<&'static str>,
    pub(super) enforce_active_import: bool,
    pub(super) fail_before_debit: bool,
    /// Debit and record the Platform answer, then lose the reply once in transport.
    pub(super) lose_next_debit_answer: bool,
    pub(super) answers: BTreeMap<String, (String, serde_json::Value)>,
}

#[derive(Default)]
pub(super) struct SlowClaimReads {
    pub(super) first_started: tokio::sync::Notify,
    pub(super) release_first: tokio::sync::Notify,
    pub(super) second_started: tokio::sync::Notify,
}

/// The Platform side of the existing Store port: balance, debit, order and delivery intent.
pub(super) struct FakePlatform(pub(super) Arc<SyncMutex<Ledger>>);

impl StoreTransport for FakePlatform {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        let mut ledger = self.0.lock().expect("ledger");
        let request: serde_json::Value = serde_json::from_str(body).expect("json body");
        assert_eq!(request["source_authority"], "oteryn-game/store-consumer");
        if operation == Operation::PurchaseStoreOfferV1 { assert_eq!(request["world_id"], ledger.world); }
        let answer = match operation {
            Operation::ReadStoreBalanceV1 => {
                if ledger.fail_balance || (ledger.fail_balance_after_receipt && ledger.receipts > 0) {
                    return Box::pin(async { Err(TransportFailure::Unavailable) });
                }
                platform_balance(&request, ledger.balance)
            }
            Operation::PurchaseStoreOfferV1 => {
                if ledger.fail_before_debit {
                    return Box::pin(async { Err(TransportFailure::Unavailable) });
                }
                ledger.purchases += 1;
                let request_id = request["purchase_request_id"].as_str().expect("purchase id").to_owned();
                if let Some((original, answer)) = ledger.answers.get(&request_id) {
                    let result = if original == body { Ok(platform_bytes(answer)) }
                        else { Err(TransportFailure::Conflict) };
                    return Box::pin(async move { result });
                }
                let imported_unit = if ledger.enforce_active_import {
                    let bytes = include_bytes!(
                        "../../../../../../../rulesets/economy/store/platform-catalogue.json"
                    );
                    let imported: serde_json::Value = serde_json::from_slice(bytes).expect("Platform import");
                    let row = imported["offers"].as_array().expect("imported offers").iter()
                        .find(|row| row["offer_key"] == request["offer_key"]);
                    let unit = row.filter(|row| {
                        request["catalog_revision"] == sha256(bytes)
                            && request["currency"] == row["currency"]
                            && request["unit_price"] == row["unit_price"]
                    }).and_then(|row| row["units"].as_array()?.first());
                    let Some(unit) = unit else {
                        let mut answer = platform_answer(&request, None, ledger.balance, body);
                        answer["result"] = "STALE_QUOTE".into();
                        return Box::pin(async move { Ok(platform_bytes(&answer)) });
                    };
                    Some(unit.clone())
                } else {
                    None
                };
                let price = request["unit_price"].as_str().expect("price string").parse::<u64>().expect("price") * request["quantity"].as_u64().expect("quantity");
                if price > ledger.balance {
                    platform_answer(&request, None, ledger.balance, body)
                } else {
                    ledger.balance -= price;
                    ledger.debits.push(price);
                    let n = u8::try_from(ledger.debits.len()).expect("few orders");
                    let operation = uuid(&id(100 + n));
                    let order = uuid(&id(120 + n));
                    let mut intent = platform_intent(&request, &operation, &order);
                    let mut answer = platform_answer(&request, Some((&order, &operation)), ledger.balance, body);
                    if let Some(days) = ledger.premium_days {
                        intent["product_id"] = "oteryn.premium_time".into();
                        intent["unit_kind"] = "PREMIUM_TIME".into();
                        intent["grant_key"] = "premium_time".into();
                        intent["quantity"] = days.into();
                        answer["units"][0]["unit_kind"] = "PREMIUM_TIME".into();
                    } else if ledger.service_grants {
                        // Platform issues the unit its catalogue of the bound revision lists.
                        let revision = request["catalog_revision"].as_str().expect("revision");
                        let key = request["offer_key"].as_str().expect("offer key");
                        match crate::gameplay_transport::store::platform_unit(revision, key) {
                            Some(unit) => for field in ["product_id", "grant_key", "grant_revision"] {
                                intent[field] = unit[field].clone();
                            },
                            None => intent["grant_key"] = request["offer_key"].clone(),
                        }
                    }
                    if let Some(unit) = &imported_unit {
                        for field in ["product_id", "product_version", "grant_key", "grant_revision"] {
                            intent[field] = unit[field].clone();
                        }
                    }
                    let imported_kind = imported_unit.as_ref().and_then(|unit| unit["unit_kind"].as_str());
                    if let Some(kind) = imported_kind.or(ledger.unit_kind_override) {
                        intent["unit_kind"] = kind.into();
                        answer["units"][0]["unit_kind"] = kind.into();
                    }
                    if let Some(key) = &ledger.entitlement_override {
                        intent["entitlement_id"] = key.as_str().into();
                        answer["units"][0]["entitlement_id"] = key.as_str().into();
                    }
                    // A pack over one stack is one unit, and one operation, per stack.
                    let mut stacks = platform_stacks(&request);
                    if ledger.repeat_first_unit {
                        let first = stacks[0].clone();
                        stacks.fill(first);
                    }
                    if stacks.len() > 1 {
                        for field in ["grant_key", "quantity"] {
                            intent[field] = stacks[0][field].clone();
                        }
                        for (position, stack) in stacks.iter().enumerate().skip(1) {
                            let mut raw = id(100 + n);
                            // `id` itself has a 2 in this place.
                            raw[1] = 0x10 + u8::try_from(position).expect("few stacks");
                            let operation = uuid(&raw);
                            let mut further = intent.clone();
                            for field in ["operation_id", "entitlement_id"] {
                                further[field] = operation.as_str().into();
                            }
                            for field in ["grant_key", "quantity"] {
                                further[field] = stack[field].clone();
                            }
                            answer["units"].as_array_mut().expect("units").push(serde_json::json!({
                                "unit_kind":"ITEM","entitlement_id":operation,"delivery_operation_id":operation
                            }));
                            ledger.intents.insert(operation, further);
                        }
                    }
                    ledger.intents.insert(operation.clone(), intent);
                    ledger.answers.insert(request_id, (body.to_owned(), answer.clone()));
                    if std::mem::take(&mut ledger.lose_next_debit_answer) {
                        return Box::pin(async { Err(TransportFailure::Unavailable) });
                    }
                    if ledger.malformed {
                        let unit = answer["units"][0].clone();
                        answer["units"].as_array_mut().expect("units").push(unit);
                    }
                    answer
                }
            }
            Operation::ListPendingStoreOperationsV1 | Operation::ListStoreOperationStatesV1 => {
                let entries = ledger.intents.values().filter(|intent| {
                    (intent["operation_kind"] == "CLAIM" && ledger.claims == 0
                        || intent["operation_kind"] == "REVOKE_UNCLAIMED"
                            && intent["operation_id"].as_str().is_some_and(|id| !ledger.revocations.contains_key(id))
                        || intent["operation_kind"] == "DELIVER" && ledger.advertise_deliveries && ledger.receipts == 0)
                        && (intent["source_revision"].as_str().and_then(|value| value.parse::<u64>().ok()), intent["operation_id"].as_str())
                            > (request["after_source_revision"].as_str().and_then(|value| value.parse::<u64>().ok()), request["after_operation_id"].as_str())
                }).map(|intent| serde_json::json!({
                    "operation_kind":intent["operation_kind"], "operation_id":intent["operation_id"],
                    "source_revision":intent["source_revision"]
                })).collect::<Vec<_>>();
                if operation == Operation::ListStoreOperationStatesV1 {
                    let entries: Vec<_> = entries.into_iter().map(|mut entry| {
                        entry["state"] = if ledger.reopened { "REOPENED" } else { "PENDING" }.into();
                        entry["receipt_digest"] = serde_json::Value::Null;
                        entry["recovery_generation"] = serde_json::Value::Null;
                        entry
                    }).collect();
                    serde_json::json!({"contract_version":1,"operations":entries})
                } else {
                    serde_json::json!({"contract_version":1,"pending":entries})
                }
            }
            Operation::ReadStoreOperationIntentV1 => {
                let operation = request["operation_id"].as_str().expect("operation");
                let intent = ledger.intents[operation].clone();
                if intent["operation_kind"] == "CLAIM"
                    && let Some(slow) = ledger.slow_claim_reads.clone()
                {
                    ledger.claim_reads += 1;
                    let first = ledger.claim_reads == 1;
                    return Box::pin(async move {
                        if first {
                            slow.first_started.notify_one();
                            slow.release_first.notified().await;
                            Ok(platform_bytes(&intent))
                        } else {
                            slow.second_started.notify_one();
                            std::future::pending().await
                        }
                    });
                }
                intent
            }
            Operation::PublishStoreDeliveryReceiptV1 => {
                assert_eq!(request["binding_digest"], sha256(&platform_bytes(&ledger.intents[request["operation_id"].as_str().expect("operation")])));
                if ledger.fail_receipt {
                    return Box::pin(async { Err(TransportFailure::Unavailable) });
                }
                if let Some(generation) = &ledger.recovery_generation
                    && request["recovery_generation"] != generation.as_str()
                {
                    return Box::pin(async { Err(TransportFailure::Conflict) });
                }
                if request["operation_kind"] == "REVOKE_UNCLAIMED"
                    && ledger.intents[request["operation_id"].as_str().expect("operation")]["unit_kind"] == "ITEM"
                {
                    let answer = (
                        request["result_code"].as_str().expect("result code").to_owned(),
                        request["revoked_quantity"].as_u64(),
                    );
                    let operation = request["operation_id"].as_str().expect("operation").to_owned();
                    ledger.revocations.insert(operation, answer);
                    ledger.receipt_ready.notify_one();
                    return Box::pin(async { Ok(br#"{"contract_version":1,"result":"accepted"}"#.to_vec()) });
                }
                if request["outcome"] == "REJECTED"
                    && ledger.intents[request["operation_id"].as_str().expect("operation")]["unit_kind"] == "SERVICE"
                {
                    // A refused SERVICE unit is refunded once; it is not a delivery.
                    let operation = request["operation_id"].as_str().expect("operation");
                    let code = request["result_code"].as_str().expect("refusal code");
                    // The refusals that the contract gives a SERVICE delivery.
                    assert!(
                        [
                            "STORE_SERVICE_NAME_UNAVAILABLE", "STORE_SERVICE_ALREADY_OWNED",
                            "STORE_SERVICE_LIMIT_REACHED", "STORE_SERVICE_TARGET_INELIGIBLE",
                            "STORE_LINE_REVOKED",
                        ].contains(&code),
                        "{code}"
                    );
                    if ledger.refunds.insert(operation.into(), code.into()).is_none() {
                        let price: u64 = ledger.answers.values()
                            .find(|(_, answer)| answer["units"][0]["delivery_operation_id"] == operation)
                            .and_then(|(_, answer)| answer["total_price"].as_str()?.parse().ok())
                            .expect("the order of a refused unit");
                        ledger.balance += price;
                    }
                    ledger.receipt_ready.notify_one();
                    return Box::pin(async { Ok(br#"{"contract_version":1,"result":"accepted"}"#.to_vec()) });
                }
                if request["outcome"] == "REJECTED" {
                    assert!(ledger.reopened);
                    assert_eq!(request["result_code"], "STORE_OPERATION_CONFLICT");
                    ledger.restore_conflicts.push(request["operation_kind"].as_str().expect("kind").into());
                    ledger.receipt_ready.notify_one();
                    return Box::pin(async { Ok(br#"{"contract_version":1,"result":"accepted"}"#.to_vec()) });
                }
                assert_eq!(request["result_code"], "STORE_OK");
                if request["operation_kind"] == "CLAIM" {
                    assert_eq!(request["minted_quantity"], 1);
                    ledger.claims += 1;
                    ledger.receipt_ready.notify_one();
                } else {
                    ledger.receipts += 1;
                    if std::mem::take(&mut ledger.lose_next_delivery_receipt_ack) {
                        return Box::pin(async { Err(TransportFailure::Unavailable) });
                    }
                    if ledger.advertise_claims {
                        let mut claim = ledger.intents[request["operation_id"].as_str().expect("delivery")].clone();
                        let id = uuid(&id(112 + u8::try_from(ledger.receipts).expect("few receipts")));
                        claim["operation_id"] = id.clone().into();
                        claim["operation_kind"] = "CLAIM".into();
                        claim["source_revision"] = "2".into();
                        claim["delivery_operation_id"] = request["operation_id"].clone();
                        ledger.intents.insert(id, claim);
                    } else {
                        ledger.receipt_ready.notify_one();
                    }
                }
                serde_json::json!({"contract_version":1,"result":"accepted"})
            }
            _ => return Box::pin(async { Err(TransportFailure::NotFound) }),
        };
        Box::pin(async move { Ok(platform_bytes(&answer)) })
    }
}

pub(super) fn platform(world: &[u8; 16]) -> crate::gameplay_transport::store::StorePlatform {
    Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(Arc::new(SyncMutex::new(Ledger {
            balance: 60, world: uuid(world), ..Ledger::default()
        })))), "oteryn-game/store-consumer".into(),
    )))
}

pub(super) fn uuid(bytes: &[u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// One connection carrying `commands` from the session's next command id.
pub(super) async fn serve(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    serve_connection(owner, admitted, commands, true).await
}

pub(super) async fn serve_connection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    close_input: bool,
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    let mut input = Vec::new();
    for (command_id, (command_type, payload)) in
        (admitted.continuity.next_command_id..).zip(commands)
    {
        let bytes = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: *command_type,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(bytes.len())?.to_be_bytes());
        input.extend(bytes);
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(&input).await?;
    if close_input {
        client.shutdown().await?;
    }
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    let mut cursor = 0;
    let mut values = Vec::new();
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let envelope =
            decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
        cursor += length + 4;
        if envelope.message_type() == MessageType::CommandResult {
            let value =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            values.push((value.status, value.payload.to_vec()));
        }
    }
    Ok(values)
}

/// Hold the database lane at the dispatched lookup until the serve loop handles EOF.
pub(super) async fn disconnect_at_store_lookup(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: (u32, Vec<u8>),
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    use crate::durability::CheckoutOutcome;
    use crate::gameplay_transport::store::{STORE_LOOKUP_PROBE, StoreLookupProbe};
    use std::time::Duration;

    let probe = Arc::new(StoreLookupProbe::default());
    let commands = [command];
    let mut serving = std::pin::pin!(STORE_LOOKUP_PROBE.scope(
        probe.clone(),
        serve(owner, admitted, &commands),
    ));
    tokio::select! {
        result = &mut serving => return Err(format!("serve ended before lookup: {result:?}").into()),
        () = probe.actor_ended.notified() => return Err("actor ended before Store lookup".into()),
        result = tokio::time::timeout(Duration::from_secs(10), probe.at_lookup.notified()) => result?,
    }
    let held = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match owner.root.checkout_semantic_pass().checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => break Ok(pass),
                CheckoutOutcome::Busy(_) => super::maintain_authority_ready(owner).await,
                CheckoutOutcome::Failed(error) => break Err(error),
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    probe.continue_lookup.notify_one();
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            result = &mut serving => return Err(format!("serve skipped actor end: {result:?}").into()),
            () = probe.actor_ended.notified() => {}
        }
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        probe.continue_teardown.notify_one();
        serving.await
    })
    .await?
}

/// Probe the buyer lock taken by the answer writer's history foreign key.
pub(super) async fn assert_store_retry_lock_order<T: std::fmt::Debug>(
    pool: &sqlx::PgPool,
    purchase: [u8; 16],
    character: [u8; 16],
    retry: impl std::future::Future<Output = T>,
) -> TestResult<T> {
    let mut writer = pool.begin().await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *writer).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-purchase:'||encode($1,'hex'),0))")
        .bind(purchase.as_slice()).execute(&mut *writer).await?;
    tokio::pin!(retry);
    tokio::select! {
        result = &mut retry => return Err(format!("retry skipped purchase serialization: {result:?}").into()),
        result = wait_for_advisory_waiter(pool, pid) => result?,
    }
    let character_available = sqlx::query(
        "SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR KEY SHARE NOWAIT",
    ).bind(character.as_slice()).fetch_one(&mut *writer).await.is_ok();
    writer.rollback().await?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), &mut retry).await?;
    assert!(character_available, "Store reservation locked the buyer ahead of the purchase");
    Ok(result)
}

/// Wait until an actual PostgreSQL writer queues behind the transaction's advisory lock.
pub(super) async fn wait_for_advisory_waiter(pool: &sqlx::PgPool, holder: i32) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let queued: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                   SELECT 1 FROM pg_locks blocked
                   JOIN pg_locks held USING(locktype,database,classid,objid,objsubid)
                   WHERE held.pid=$1 AND held.locktype='advisory' AND held.granted AND NOT blocked.granted
                 )",
            )
            .bind(holder)
            .fetch_one(pool)
            .await?;
            if queued {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await.map_err(|_| "Store writer did not reach the advisory barrier")?
}

pub(super) fn purchase_request(seed: u8, offer: &str, price: u64) -> TestResult<(u32, Vec<u8>)> {
    let request = wire::StorePurchaseRequest {
        purchase_request_id: id(seed),
        offer_key: offer.into(),
        catalog_revision: crate::gameplay_transport::store::active_catalogue_revision().into(),
        price,
        currency: "TIBIA_COIN".into(),
        requested_name: None,
    };
    Ok((
        wire::COMMAND_TYPE_STORE_PURCHASE,
        wire::encode_purchase_request(&request).map_err(debug)?,
    ))
}

pub(super) async fn purchase(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: (u32, Vec<u8>),
) -> TestResult<wire::StorePurchaseResult> {
    let values = serve(owner, admitted, &[command]).await?;
    assert_eq!(values.len(), 1, "{values:?}");
    assert_eq!(values[0].0, CommandStatus::Accepted, "{values:?}");
    wire::decode_purchase_result(&values[0].1).map_err(debug)
}

// Shared test-only Platform wire builders. The ordered serializer mirrors the
// Platform fixture order, so these fakes exercise the strict production decoder.
pub(super) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn platform_balance(request: &serde_json::Value, balance: u64) -> serde_json::Value {
    serde_json::json!({"contract_version":1,"result":"OK","account_id":request["account_id"],"balances":[{"currency":"COINS","available":balance.to_string(),"reserved":"0"}],"read_at":"1"})
}

pub(super) fn platform_answer(request: &serde_json::Value, accepted: Option<(&str, &str)>, balance: u64, body: &str) -> serde_json::Value {
    let mut answer = serde_json::json!({"contract_version":1,"purchase_request_id":request["purchase_request_id"],"request_digest":sha256(body.as_bytes()),"result":"INSUFFICIENT_BALANCE","decided_at":"1"});
    if let Some((order, operation)) = accepted {
        answer["result"] = "ACCEPTED".into();
        answer["order_id"] = order.into();
        answer["currency"] = request["currency"].clone();
        answer["total_price"] = (request["unit_price"].as_str().expect("unit price").parse::<u64>().expect("amount") * request["quantity"].as_u64().expect("quantity")).to_string().into();
        answer["available_after"] = balance.to_string().into();
        answer["units"] = serde_json::json!([{"unit_kind":platform_intent(request, operation, order)["unit_kind"],"entitlement_id":operation,"delivery_operation_id":operation}]);
    }
    answer
}

/// The units that the Platform catalogue of the bound revision lists for the offer.
fn platform_stacks(request: &serde_json::Value) -> Vec<serde_json::Value> {
    let revision = request["catalog_revision"].as_str().expect("revision");
    crate::gameplay_transport::store::platform_document(revision)
        .and_then(|document| document["offers"].as_array())
        .and_then(|offers| offers.iter().find(|row| row["offer_key"] == request["offer_key"]))
        .and_then(|row| row["units"].as_array().cloned())
        .unwrap_or_default()
}

pub(super) fn platform_intent(request: &serde_json::Value, operation: &str, order: &str) -> serde_json::Value {
    let revision = request["catalog_revision"].as_str().expect("catalogue revision");
    let key = request["offer_key"].as_str().expect("offer key");
    let unit_kind = crate::gameplay_transport::store::platform_unit_kind(revision, key).unwrap_or("ITEM");
    let (product, grant) = match key {
        wire::CHARACTER_NAME_CHANGE_OFFER | crate::durability::store::CHARACTER_SEX_CHANGE_OFFER => {
            ("oteryn.store.character_service", key)
        }
        _ => ("oteryn.store.item_grant", "item:test"),
    };
    let mut intent = serde_json::json!({"contract_version":1,"operation_kind":"DELIVER","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"1","operation_id":operation,"order_id":order,"entitlement_id":operation,"account_id":request["account_id"],"product_id":product,"product_version":"1","unit_kind":unit_kind,"catalog_revision":request["catalog_revision"],"offer_key":request["offer_key"],"grant_key":grant,"grant_revision":"1","quantity":1,"issued_at_source":"1","audience":"OTERYN_GAME_STORE"});
    if unit_kind == "SERVICE" {
        // A SERVICE intent names its catalogue unit and the purchase it belongs to.
        let unit = crate::gameplay_transport::store::platform_unit(revision, key).expect("catalogue unit");
        for field in ["product_id", "product_version", "grant_key", "grant_revision"] {
            intent[field] = unit[field].clone();
        }
        for field in ["purchase_request_id", "character_id", "world_id"] {
            intent[field] = request[field].clone();
        }
    }
    intent
}

pub(super) fn platform_bytes(v: &serde_json::Value) -> Vec<u8> {
    let fields = if v.get("pending").is_some() {
        "contract_version pending"
    } else if v.get("operations").is_some() {
        "contract_version operations"
    } else if v.get("state").is_some() {
        "operation_kind operation_id source_revision state receipt_digest recovery_generation"
    } else if v["operation_kind"] == "CLAIM" && v.get("issuer_authority").is_some() {
        "contract_version operation_kind issuer_authority source_revision operation_id delivery_operation_id entitlement_id account_id product_id product_version unit_kind grant_key grant_revision quantity issued_at_source audience"
    } else if v["operation_kind"] == "REVOKE_UNCLAIMED" && v.get("issuer_authority").is_some() {
        "contract_version operation_kind issuer_authority source_revision operation_id delivery_operation_id entitlement_id account_id product_id product_version unit_kind reversal_reason issued_at_source audience"
    } else if v.get("operation_kind").is_some() && v.get("issuer_authority").is_none() {
        "operation_kind operation_id source_revision"
    } else if v["unit_kind"] == "SERVICE" && v.get("issuer_authority").is_some() {
        "contract_version operation_kind issuer_authority source_revision operation_id order_id purchase_request_id entitlement_id account_id character_id world_id product_id product_version unit_kind catalog_revision offer_key grant_key grant_revision quantity issued_at_source audience"
    } else if v.get("operation_kind").is_some() {
        "contract_version operation_kind issuer_authority source_revision operation_id order_id entitlement_id account_id product_id product_version unit_kind catalog_revision offer_key grant_key grant_revision quantity issued_at_source audience"
    } else if v["operation"] == "PurchaseStoreOfferV1" {
        "contract_version operation source_authority purchase_request_id account_id character_id world_id catalog_revision offer_key currency unit_price quantity"
    } else if v.get("balances").is_some() { "contract_version result account_id balances read_at" }
    else if v.get("purchase_request_id").is_some() {
        if v["result"] == "ACCEPTED" { "contract_version purchase_request_id request_digest result order_id currency total_price available_after units decided_at" }
        else { "contract_version purchase_request_id request_digest result decided_at" }
    } else if v.get("available").is_some() { "currency available reserved" }
    else if v.get("delivery_operation_id").is_some() { "unit_kind entitlement_id delivery_operation_id" }
    else { "contract_version result" };
    let parts: Vec<_> = fields.split_whitespace().map(|k| {
        let value = &v[k];
        let encoded = if let Some(array) = value.as_array() {
            format!("[{}]", array.iter().map(|v| String::from_utf8(platform_bytes(v)).expect("UTF8")).collect::<Vec<_>>().join(","))
        } else { value.to_string() };
        format!("\"{k}\":{encoded}")
    }).collect();
    format!("{{{}}}", parts.join(",")).into_bytes()
}

pub(super) async fn fresh_store_session(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    successor_seed: u8,
) -> TestResult<(
    AdmittedSession,
    crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
)> {
    use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
    use crate::gameplay_transport::connection::SessionContinuity;

    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let controller = admitted.controller.as_mut().ok_or("controller")?;
    let account = controller.account_id;
    assert!(matches!(
        store
            .release_logout_session(
                admitted.game_session_id,
                &uuid(&account),
                controller.transport,
            )
            .await?,
        ExpiredLossReleaseV1::Released { .. }
    ));
    let successor = id(successor_seed);
    let session = crate::foundation::GameSessionId::decode(&successor).map_err(debug)?;
    let request = if successor_seed == 110 {
        super::full_world_support::successor_request(
            &harness.pool,
            &harness.root,
            id(41),
            account,
            successor,
            None,
        )
        .await?
    } else {
        next_login(harness, session, account).await?
    };
    assert!(matches!(
        store.commit(&request).await?,
        crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)
    ));
    let current = store.current_session(session).await?;
    let previous_actor = admitted.runtime_actor.ok_or("previous actor")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .remove_terminal_session(admitted.game_session_id, previous_actor)
            .map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    controller.transport = current.current_transport().ok_or("successor transport")?;
    admitted.game_session_id = session;
    admitted.runtime_actor = Some(actor);
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity = SessionContinuity {
        selected_capabilities: admitted.continuity.selected_capabilities,
        ..SessionContinuity::FRESH
    };
    Ok((admitted, request))
}

async fn next_login(
    harness: &Harness,
    session: crate::foundation::GameSessionId,
    account: [u8; 16],
) -> TestResult<crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1> {
    use super::fresh_fixture::fresh::Source;
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1;

    let now = super::chat_world_fixture::clock(harness).await?;
    let mut current = Source::new(now)?.current;
    current.account_id = uuid(&account);
    let mut source = Source::with_current(now, current)?;
    let keys: Vec<_> = source.rows.iter().map(|row| row.key.clone()).collect();
    let guards = AdmissionGuardStore::from_root(harness.root.clone());
    source.rows = guards
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<_>>()
        .ok_or("current admission guards")?;
    super::full_world_support::refresh_login_security(&guards, &source, now).await?;
    source.rows = guards
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<_>>()
        .ok_or("refreshed admission guards")?;
    source.current.character_lease_generation = source
        .rows
        .iter()
        .find_map(|row| match row.state {
            AdmissionAuthorityGuardStateV1::Character {
                lease_generation, ..
            } => Some(lease_generation),
            _ => None,
        })
        .ok_or("current lease generation")?;
    // Logout leaves the previous transport reference reserved.
    let transport = crate::foundation::AuthenticatedTransportRefV1::decode(session.as_bytes())
        .map_err(debug)?;
    let mut nonce = [10; 32];
    nonce[..16].copy_from_slice(session.as_bytes());
    source.published_runtime_request(session, transport, nonce)
}

/// Drive the production outbox once after losing a delivery acknowledgement.
pub(super) async fn publish_pending_receipts(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    let mut client = owner.store.as_ref().ok_or("Store client")?.lock().await;
    crate::gameplay_transport::store::receipt_outbox::publish_pending(owner.root, &mut client).await;
    Ok(())
}

/// An uncertain command publishes no result and retains its original purchase owner.
pub(super) async fn serve_uncertain(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: (u32, Vec<u8>),
) -> TestResult {
    let reference = crate::foundation::CommandRef::new(
        admitted.game_session_id,
        crate::foundation::CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    assert!(serve(owner, admitted, &[command]).await?.is_empty());
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    let pending = owner
        .states
        .command_ingress
        .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
        .ok_or("pending receipt lookup")?
        .ok_or("pending purchase owner")?;
    assert_eq!(pending.0, reference);
    assert!(matches!(
        pending.2,
        crate::gameplay_transport::session_ingress::UseReceipt::StorePurchase(..)
    ));
    Ok(())
}

pub(super) async fn recover_store_result(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    reference: crate::foundation::CommandRef,
) -> TestResult<Vec<u8>> {
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if owner
            .recover_pending_use_receipt_at_loss(admitted, None)
            .await
            == Some(())
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Store command recovery deadline".into());
        }
        tokio::task::yield_now().await;
    }
    let ingress = &owner.states.command_ingress;
    assert!(!ingress.pending_reconciliation(reference));
    ingress
        .recover_trade_continuity(admitted)
        .ok_or("Store continuity")?;
    let mut resumed = SessionCommandStream::open(Some(ingress), admitted).ok_or("Store stream")?;
    let Ok(CommandAction::Replay(frame, _)) = resumed.begin(
        reference.command_id().get(),
        admitted.continuity.connection_generation,
        admitted.continuity.server_sequence,
        false,
    ) else {
        return Err("original Store command did not replay".into());
    };
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    admitted.continuity.server_sequence = envelope.server_sequence();
    let result =
        oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.status, CommandStatus::DuplicateReplay);
    Ok(result.payload.to_vec())
}

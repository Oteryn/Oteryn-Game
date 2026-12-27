#![allow(clippy::unwrap_used)]
use super::service::{PRODUCT, ServiceCode, ServiceIntent, ServiceRequest, receipt};
use super::{
    BoxFuture, Operation, OperationKind, ProtocolError, PurchaseStoreOffer, StoreClient,
    StoreTransport, TransportFailure, classify_response, digest, wire,
};
use serde_json::Value;

const SOURCE: &str = "oteryn-game/store-consumer";
const DELIVERY: &str = "0192b6a0-4c00-7000-8000-000000000724";
const REFUND: &str = "0192b6a0-4c00-7000-8000-000000000725";

fn text(name: &str) -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/store-service-v1")
            .join(name),
    )
    .unwrap()
}
fn compact(text: &str) -> Vec<u8> {
    let mut quoted = false;
    text.bytes()
        .filter(|b| {
            if *b == b'"' {
                quoted = !quoted;
            }
            quoted || !b.is_ascii_whitespace()
        })
        .collect()
}
fn fixture(name: &str) -> Vec<u8> {
    compact(&text(name))
}
fn manifest() -> Value {
    serde_json::from_str(&text("manifest.json")).unwrap()
}
fn code(raw: &[u8]) -> ServiceCode {
    let value: Value = serde_json::from_slice(raw).unwrap();
    ServiceCode::parse(value["result_code"].as_str().unwrap()).unwrap()
}

struct Reply(Option<Result<Vec<u8>, TransportFailure>>);
impl StoreTransport for Reply {
    fn exchange<'a>(
        &'a mut self,
        _operation: Operation,
        _body: &'a str,
    ) -> BoxFuture<'a, Result<Vec<u8>, TransportFailure>> {
        let reply = self
            .0
            .take()
            .unwrap_or(Err(TransportFailure::InvalidResponse));
        Box::pin(async move { reply })
    }
}
fn client(reply: Result<Vec<u8>, TransportFailure>) -> StoreClient {
    StoreClient::new(Box::new(Reply(Some(reply))), SOURCE.into())
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn every_platform_fixture_is_accepted_byte_for_byte() {
    let manifest = manifest();
    let valid = manifest["valid"].as_object().unwrap();
    assert!(!valid.is_empty());
    for (name, expected) in valid {
        let raw = fixture(name);
        assert_eq!(raw.len() as u64, expected["canonical_bytes"], "{name}");
        assert_eq!(digest(&raw), expected["sha256"].as_str().unwrap(), "{name}");
        if name.starts_with("intent.") {
            let intent = ServiceIntent::decode(&raw).unwrap();
            assert_eq!(intent.raw(), raw, "{name}");
            assert_eq!(intent.binding_digest(), digest(&raw), "{name}");
        } else if name.starts_with("purchase-answer.") {
            wire::decode("purchase-answer", &raw, 4096).unwrap();
        } else if name.starts_with("receipt.") {
            wire::decode("receipt", &raw, 1024).unwrap();
        } else if name.starts_with("purchase-request.") {
            let body = serde_json::from_slice(&raw).unwrap();
            assert_eq!(
                wire::encode("purchase-request", &body).unwrap().as_bytes(),
                raw
            );
        } else {
            // Game writes the price list and never reads one.
            assert_eq!(name, "price-list.valid.json");
        }
    }
}

#[test]
fn every_receipt_fixture_is_produced_from_its_intent() {
    let manifest = manifest();
    for (name, expected) in manifest["valid"].as_object().unwrap() {
        let Some(source) = expected["intent"].as_str() else {
            continue;
        };
        let intent = ServiceIntent::decode(&fixture(source)).unwrap();
        let raw = fixture(name);
        let encoded = receipt(SOURCE, &intent, code(&raw), "7", "1792756812").unwrap();
        assert_eq!(encoded, raw, "{name}");
        // A re-attestation is the same decision under a newer generation.
        let again = receipt(SOURCE, &intent, code(&raw), "8", "1792756812").unwrap();
        assert_eq!(
            String::from_utf8(again).unwrap(),
            String::from_utf8(raw).unwrap().replace(
                r#""recovery_generation":"7""#,
                r#""recovery_generation":"8""#
            ),
            "{name}"
        );
    }
}

#[test]
fn every_invalid_platform_case_is_refused() {
    let manifest = manifest();
    let cases = manifest["invalid_cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let shape = case["message"].as_str().unwrap();
        // The price list has no decoder here, so its refusal would prove nothing.
        if shape == "price-list" {
            continue;
        }
        assert!(
            wire::encode(shape, &case["body"]).is_err(),
            "{}",
            case["case"]
        );
    }
}

#[test]
fn an_intent_exposes_what_the_decision_needs() {
    let delivery = ServiceIntent::decode(&fixture("intent.deliver-hireling.json")).unwrap();
    assert_eq!(delivery.operation_id(), DELIVERY);
    let ServiceRequest::Deliver(request) = delivery.request() else {
        unreachable!("the fixture is a delivery");
    };
    assert_eq!(request.offer_key, "store:hireling:1001");
    assert_eq!(
        request.purchase_request_id,
        "0192b6a0-4c00-7000-8000-000000000424"
    );
    assert_eq!(request.character_id, "0192b6a0-4c00-7000-8000-000000000201");
    assert_eq!(request.world_id, "0192b6a0-4c00-7000-8000-000000000301");

    let refund = ServiceIntent::decode(&fixture("intent.revoke-hireling.json")).unwrap();
    assert_eq!(
        refund.request(),
        &ServiceRequest::Refund {
            delivery_operation_id: DELIVERY.into()
        }
    );
    assert_eq!(refund.entitlement_id(), delivery.entitlement_id());
}

#[test]
fn an_intent_with_another_product_or_kind_is_refused() {
    let deliver = String::from_utf8(fixture("intent.deliver-hireling.json")).unwrap();
    let revoke = String::from_utf8(fixture("intent.revoke-hireling.json")).unwrap();
    for (raw, from, to) in [
        (&deliver, PRODUCT, "oteryn.store.entitlement"),
        (
            &deliver,
            r#""unit_kind":"SERVICE""#,
            r#""unit_kind":"ITEM""#,
        ),
        (
            &deliver,
            r#""grant_revision":"1""#,
            r#""grant_revision":"2""#,
        ),
        (&revoke, PRODUCT, "oteryn.store.entitlement"),
        (&revoke, "REVOKE_UNCLAIMED", "CLAIM"),
        (&revoke, DELIVERY, REFUND),
    ] {
        assert!(raw.contains(from), "{from}");
        assert!(
            ServiceIntent::decode(raw.replace(from, to).as_bytes()).is_err(),
            "{from} -> {to}"
        );
    }
}

#[test]
fn a_receipt_code_must_fit_the_service_and_the_operation() {
    let encode = |name: &str, code| {
        let intent = ServiceIntent::decode(&fixture(name)).unwrap();
        receipt(SOURCE, &intent, code, "7", "1792756812")
    };
    for name in [
        "intent.deliver-blessing.json",
        "intent.deliver-hireling.json",
    ] {
        assert_eq!(
            encode(name, ServiceCode::NameUnavailable),
            Err(ProtocolError::InvalidInput)
        );
        assert_eq!(
            encode(name, ServiceCode::LineAlreadyClaimed),
            Err(ProtocolError::InvalidInput)
        );
    }
    assert_eq!(
        encode("intent.deliver-blessing.json", ServiceCode::AlreadyOwned),
        Err(ProtocolError::InvalidInput)
    );
    for code in ServiceCode::ALL {
        assert_eq!(
            encode("intent.revoke-hireling.json", code).is_ok(),
            matches!(
                code,
                ServiceCode::Ok | ServiceCode::LineAlreadyClaimed | ServiceCode::OperationConflict
            ),
            "{code:?}"
        );
        assert_eq!(ServiceCode::parse(code.as_str()), Some(code));
    }
}

#[test]
fn service_codes_stay_closed_for_other_products() {
    for name in [
        "receipt.hireling.rejected-already-owned.json",
        "receipt.hireling.rejected-revoked.json",
    ] {
        let raw = String::from_utf8(fixture(name)).unwrap();
        assert!(
            wire::decode(
                "receipt",
                raw.replace(PRODUCT, "oteryn.store.entitlement").as_bytes(),
                1024
            )
            .is_err(),
            "{name}"
        );
    }
}

#[test]
fn a_refunded_read_is_typed_for_a_delivery_and_its_refund() {
    assert_eq!(
        classify_response(Operation::ReadStoreOperationIntentV1, 409, vec![], None),
        Err(TransportFailure::Conflict)
    );
    assert_eq!(
        classify_response(
            Operation::ReadStoreOperationIntentV1,
            409,
            b"{}".to_vec(),
            None
        ),
        Err(TransportFailure::InvalidResponse)
    );
    for (kind, id, expected) in [
        (OperationKind::Deliver, DELIVERY, ProtocolError::Refunded),
        (
            OperationKind::RevokeUnclaimed,
            REFUND,
            ProtocolError::Refunded,
        ),
        (OperationKind::Claim, REFUND, ProtocolError::Malformed),
    ] {
        assert_eq!(
            block_on(client(Err(TransportFailure::Conflict)).read_intent(kind, id)),
            Err(expected)
        );
        assert_eq!(
            block_on(client(Err(TransportFailure::Conflict)).read_service(kind, id)),
            Err(expected)
        );
    }
}

#[test]
fn a_service_read_keeps_the_exact_platform_bytes() {
    let raw = fixture("intent.deliver-hireling.json");
    let read = block_on(client(Ok(raw.clone())).read_service(OperationKind::Deliver, DELIVERY))
        .unwrap()
        .unwrap();
    assert_eq!(read.raw(), raw);
    // The reader of the other kinds never hands out a service.
    assert_eq!(
        block_on(client(Ok(raw.clone())).read_intent(OperationKind::Deliver, DELIVERY)),
        Err(ProtocolError::UnknownResult)
    );
    // Another id than the one asked for is not this operation.
    assert_eq!(
        block_on(client(Ok(raw)).read_service(OperationKind::Deliver, REFUND)),
        Err(ProtocolError::Malformed)
    );
}

#[test]
fn the_accepted_answer_carries_the_digest_of_the_request_sent_here() {
    let body: Value =
        serde_json::from_slice(&fixture("purchase-request.name-change.json")).unwrap();
    let member = |name: &str| body[name].as_str().unwrap().to_owned();
    let request = PurchaseStoreOffer {
        purchase_request_id: member("purchase_request_id"),
        account_id: member("account_id"),
        character_id: member("character_id"),
        world_id: member("world_id"),
        catalog_revision: member("catalog_revision"),
        offer_key: member("offer_key"),
        currency: member("currency"),
        unit_price: member("unit_price"),
        quantity: 1,
    };
    // The client refuses an answer to other request bytes.
    let answer = fixture("purchase-answer.accepted.json");
    let result = block_on(client(Ok(answer)).purchase(&request, "SERVICE"));
    assert!(
        matches!(result, Ok(super::PurchaseResult::Accepted { .. })),
        "{result:?}"
    );
}

#[test]
fn a_service_purchase_is_one_unit() {
    let mut request = PurchaseStoreOffer {
        purchase_request_id: "0192b6a0-4c00-7000-8000-000000000424".into(),
        account_id: "0192b6a0-4c00-7000-8000-000000000101".into(),
        character_id: "0192b6a0-4c00-7000-8000-000000000201".into(),
        world_id: "0192b6a0-4c00-7000-8000-000000000301".into(),
        catalog_revision: "1f6ee35b3b46aa4e5e1a36d7eb0e0b76ce08fa78907a91e3aac5ad22bb11050d".into(),
        offer_key: "store:hireling:1001".into(),
        currency: "COINS".into(),
        unit_price: "50".into(),
        quantity: 1,
    };
    // The kind passes the client's own check and the request reaches Platform.
    assert_eq!(
        block_on(client(Err(TransportFailure::Unavailable)).purchase(&request, "SERVICE")),
        Err(ProtocolError::Transport)
    );
    request.quantity = 2;
    assert_eq!(
        block_on(client(Err(TransportFailure::Unavailable)).purchase(&request, "SERVICE")),
        Err(ProtocolError::InvalidInput)
    );
}

/// Platform's answer to the request it receives, with this many ITEM units.
struct Stacks(usize);
impl StoreTransport for Stacks {
    fn exchange<'a>(
        &'a mut self,
        _operation: Operation,
        body: &'a str,
    ) -> BoxFuture<'a, Result<Vec<u8>, TransportFailure>> {
        let request: Value = serde_json::from_str(body).unwrap();
        let units: Vec<String> = (0..self.0)
            .map(|unit| {
                let id = format!("0192b6a0-4c00-7000-8000-00000000080{unit}");
                format!(
                    "{{\"unit_kind\":\"ITEM\",\"entitlement_id\":\"{id}\",\"delivery_operation_id\":\"{id}\"}}"
                )
            })
            .collect();
        let answer = format!(
            "{{\"contract_version\":1,\"purchase_request_id\":{},\"request_digest\":\"{}\",\"result\":\"ACCEPTED\",\"order_id\":\"0192b6a0-4c00-7000-8000-000000000900\",\"currency\":\"COINS\",\"total_price\":{},\"available_after\":\"89\",\"units\":[{}],\"decided_at\":\"1\"}}",
            request["purchase_request_id"],
            digest(body.as_bytes()),
            request["unit_price"],
            units.join(",")
        );
        Box::pin(async move { Ok(answer.into_bytes()) })
    }
}

#[test]
fn an_offer_of_several_stacks_answers_with_that_many_units() {
    let request = PurchaseStoreOffer {
        purchase_request_id: "0192b6a0-4c00-7000-8000-000000000424".into(),
        account_id: "0192b6a0-4c00-7000-8000-000000000101".into(),
        character_id: "0192b6a0-4c00-7000-8000-000000000201".into(),
        world_id: "0192b6a0-4c00-7000-8000-000000000301".into(),
        catalog_revision: "1f6ee35b3b46aa4e5e1a36d7eb0e0b76ce08fa78907a91e3aac5ad22bb11050d".into(),
        offer_key: "store:health-potion-300".into(),
        currency: "COINS".into(),
        unit_price: "11".into(),
        quantity: 1,
    };
    for units in 1..=8 {
        let mut client = StoreClient::new(Box::new(Stacks(units)), SOURCE.into());
        let result = block_on(client.purchase_units(&request, "ITEM", units));
        assert!(
            matches!(&result, Ok(super::PurchaseResult::Accepted { operation_ids, .. }) if operation_ids.len() == units),
            "{units}: {result:?}"
        );
        assert_eq!(
            block_on(client.purchase_units(&request, "ITEM", units % 8 + 1)),
            Err(ProtocolError::Malformed)
        );
    }
}

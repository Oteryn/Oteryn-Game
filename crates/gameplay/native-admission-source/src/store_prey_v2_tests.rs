use super::prey_v2::{PreyStoreCodec, PurchaseDecision, ReceiptCode, Route};
use super::{OperationCursor, ProtocolError, PurchaseStoreOffer, digest};

const SOURCE: &str = "oteryn-game/store-consumer";
const OPERATION: &str = "0192b6a0-4c00-7000-8000-000000000701";
const INTENT: &str = concat!(
    r#"{"contract_version":2,"operation_kind":"DELIVER","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"101","#,
    r#""operation_id":"0192b6a0-4c00-7000-8000-000000000701","order_id":"0192b6a0-4c00-7000-8000-000000000501","entitlement_id":"0192b6a0-4c00-7000-8000-000000000601","#,
    r#""account_id":"0192b6a0-4c00-7000-8000-000000000101","character_id":"0192b6a0-4c00-7000-8000-000000000201","world_id":"0192b6a0-4c00-7000-8000-000000000301","#,
    r#""product_id":"oteryn.prey.wildcard","product_version":"1","unit_kind":"PREY_WILDCARD","catalog_revision":"1f6ee35b3b46aa4e5e1a36d7eb0e0b76ce08fa78907a91e3aac5ad22bb11050d","#,
    r#""offer_key":"store:prey-wildcard-pack-5","grant_key":"prey-wildcard","grant_revision":"1","quantity":5,"issued_at_source":"1792756800","audience":"OTERYN_GAME_STORE"}"#,
);

#[test]
fn prey_store_wire_binds_purchase_answer_to_exact_request() -> Result<(), ProtocolError> {
    let codec = PreyStoreCodec::new(SOURCE);
    let intent = codec.decode_intent(OPERATION, INTENT.as_bytes())?;
    let purchase = PurchaseStoreOffer {
        purchase_request_id: "0192b6a0-4c00-7000-8000-000000000401".into(),
        account_id: intent.account_id.clone(),
        character_id: intent.character_id.clone(),
        world_id: intent.world_id.clone(),
        catalog_revision: intent.catalog_revision.clone(),
        offer_key: intent.offer_key.clone(),
        currency: "COINS".into(),
        unit_price: "50".into(),
        quantity: 1,
    };
    let request = codec.purchase_request(&purchase)?;
    assert!(request.starts_with(br#"{"contract_version":2,"operation":"PurchaseStoreOfferV2","#));
    assert_eq!(
        Route::Purchase.path(),
        "/internal/v2/products-entitlements/store/purchases"
    );
    let raw = format!(
        r#"{{"contract_version":2,"purchase_request_id":"{}","request_digest":"{}","result":"ACCOUNT_RESTRICTED","decided_at":"1792756802"}}"#,
        purchase.purchase_request_id,
        digest(&request)
    );
    assert_eq!(
        codec.purchase_answer(&request, raw.as_bytes())?.decision,
        PurchaseDecision::AccountRestricted
    );
    let accepted = format!(
        concat!(
            r#"{{"contract_version":2,"purchase_request_id":"{}","request_digest":"{}","result":"ACCEPTED","#,
            r#""order_id":"{}","currency":"COINS","total_price":"50","available_after":"100","units":["#,
            r#"{{"unit_kind":"PREY_WILDCARD","entitlement_id":"{}","delivery_operation_id":"{}"}}],"decided_at":"1792756802"}}"#,
        ),
        purchase.purchase_request_id,
        digest(&request),
        intent.order_id,
        intent.entitlement_id,
        OPERATION,
    );
    let accepted = codec.purchase_answer(&request, accepted.as_bytes())?;
    assert!(matches!(
        accepted.decision,
        PurchaseDecision::Accepted { units: [unit], .. }
            if unit.entitlement_id == intent.entitlement_id && unit.delivery_operation_id == OPERATION
    ));
    let other_price = PurchaseStoreOffer {
        unit_price: "51".into(),
        ..purchase
    };
    assert_eq!(
        codec.purchase_answer(&codec.purchase_request(&other_price)?, raw.as_bytes()),
        Err(ProtocolError::Malformed),
    );
    Ok(())
}

#[test]
fn prey_store_wire_delivery_receipt_binds_target_and_decision() -> Result<(), ProtocolError> {
    let codec = PreyStoreCodec::new(SOURCE);
    let intent = codec.decode_intent(OPERATION, INTENT.as_bytes())?;
    let bytes = codec.receipt(&intent, ReceiptCode::Ok, "7", "1792756802")?;
    let expected = format!(
        concat!(
            r#"{{"contract_version":2,"operation":"PublishStoreDeliveryReceiptV2","source_authority":"{}","#,
            r#""issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","operation_kind":"DELIVER","operation_id":"{}","#,
            r#""binding_digest":"{}","outcome":"COMMITTED","result_code":"STORE_OK","account_id":"{}","#,
            r#""character_id":"{}","world_id":"{}","entitlement_id":"{}","product_id":"oteryn.prey.wildcard","#,
            r#""product_version":"1","delivered_quantity":5,"recovery_generation":"7","decided_at":"1792756802"}}"#,
        ),
        SOURCE,
        OPERATION,
        digest(INTENT.as_bytes()),
        intent.account_id,
        intent.character_id,
        intent.world_id,
        intent.entitlement_id,
    );
    assert_eq!(bytes, expected.as_bytes());
    let decision = codec.decision_digest(&intent, &bytes)?;
    assert_eq!(
        decision,
        digest(
            expected
                .replace(r#""recovery_generation":"7","#, "")
                .as_bytes()
        ),
    );
    let fresh = codec.reattest_receipt(&intent, &bytes, "8")?;
    assert_eq!(
        fresh,
        codec.receipt(&intent, ReceiptCode::Ok, "8", "1792756802")?,
    );
    assert_eq!(codec.decision_digest(&intent, &fresh)?, decision);
    let refused = codec.receipt(&intent, ReceiptCode::WildcardLimit, "8", "1792756802")?;
    assert_ne!(codec.decision_digest(&intent, &refused)?, decision);
    let altered = String::from_utf8(bytes)
        .map_err(|_| ProtocolError::Malformed)?
        .replace(&intent.character_id, &intent.account_id);
    assert_eq!(
        codec.decision_digest(&intent, altered.as_bytes()),
        Err(ProtocolError::Malformed),
    );
    Ok(())
}

#[test]
fn prey_store_wire_filters_operation_profile_and_requires_ordered_pages()
-> Result<(), ProtocolError> {
    let codec = PreyStoreCodec::new(SOURCE);
    let cursor = OperationCursor::default();
    let pending_request = codec.pending_request(&cursor)?;
    assert!(
        pending_request
            .starts_with(br#"{"contract_version":2,"operation":"ListPendingStoreOperationsV2","#,)
    );
    let pending = format!(
        r#"{{"contract_version":2,"pending":[{{"operation_kind":"DELIVER","operation_id":"{OPERATION}","source_revision":"101"}}]}}"#,
    );
    let page = codec.pending_response(&cursor, pending.as_bytes())?;
    assert_eq!(page.entries.len(), 1);
    let next = OperationCursor::from(&page.entries[0]);
    assert_eq!(
        codec.pending_response(&next, pending.as_bytes()),
        Err(ProtocolError::Malformed),
    );
    assert_eq!(
        codec.pending_response(&cursor, pending.replace("DELIVER", "CLAIM").as_bytes()),
        Err(ProtocolError::Malformed),
    );

    let read = codec.read_request(OPERATION)?;
    assert!(
        read.starts_with(br#"{"contract_version":2,"operation":"ReadStoreOperationIntentV2","#,)
    );
    assert_eq!(
        codec.decode_intent(OPERATION, INTENT.replacen(":2,", ":1,", 1).as_bytes()),
        Err(ProtocolError::Malformed),
    );

    let reconcile_request = codec.reconcile_request(&cursor)?;
    assert!(
        reconcile_request
            .starts_with(br#"{"contract_version":2,"operation":"ListStoreOperationStatesV2","#,)
    );
    let reconcile = format!(
        concat!(
            r#"{{"contract_version":2,"operations":[{{"operation_kind":"DELIVER","operation_id":"{}","#,
            r#""source_revision":"101","state":"PENDING","receipt_digest":null,"recovery_generation":null}}]}}"#,
        ),
        OPERATION,
    );
    assert_eq!(
        codec
            .reconcile_response(&cursor, reconcile.as_bytes())?
            .operations
            .len(),
        1
    );
    codec.receipt_ack(br#"{"contract_version":2,"result":"accepted"}"#)?;
    assert_eq!(
        codec.receipt_ack(br#"{"contract_version":1,"result":"accepted"}"#),
        Err(ProtocolError::Malformed),
    );
    Ok(())
}

#[test]
fn prey_store_receipt_publisher_sends_original_bytes_before_regenerating()
-> Result<(), Box<dyn std::error::Error>> {
    let run = tokio::runtime::Builder::new_current_thread().build()?;
    run.block_on(async {
        let codec = PreyStoreCodec::new(SOURCE);
        let intent = codec.decode_intent(OPERATION, INTENT.as_bytes())?;
        let original = codec.receipt(&intent, ReceiptCode::Ok, "7", "1792756802")?;
        let current = codec.receipt(&intent, ReceiptCode::Ok, "8", "1792756802")?;

        for first_status in [200, 409] {
            let events = std::cell::RefCell::new(Vec::new());
            codec
                .publish_saved_receipt(
                    &intent,
                    &original,
                    async |bytes: &[u8]| {
                        events.borrow_mut().push(Some(bytes.to_vec()));
                        let status = if bytes == original { first_status } else { 200 };
                        let acknowledgment = br#"{"contract_version":2,"result":"accepted"}"#;
                        let body: &[u8] = if status == 200 { acknowledgment } else { &[] };
                        match Route::Receipt.response_body(status, body, None) {
                            Ok(raw) => codec.receipt_ack(raw),
                            Err(super::TransportFailure::Conflict) => Err(ProtocolError::Conflict),
                            Err(_) => Err(ProtocolError::Transport),
                        }
                    },
                    async || {
                        events.borrow_mut().push(None);
                        codec.reattest_receipt(&intent, &original, "8").map(Some)
                    },
                )
                .await?;
            let expected = if first_status == 409 {
                vec![Some(original.clone()), None, Some(current.clone())]
            } else {
                vec![Some(original.clone())]
            };
            assert_eq!(events.into_inner(), expected);
        }
        Ok(())
    })
    .map_err(|error: ProtocolError| format!("receipt publisher failed: {error:?}").into())
}

#![allow(clippy::unwrap_used)]
use super::*;
fn uuid(n: u8) -> [u8; 16] {
    let mut v = [n; 16];
    v[6] = (v[6] & 15) | 0x70;
    v[8] = (v[8] & 63) | 0x80;
    v
}
#[test]
fn store_codecs_round_trip() {
    let q = StoreCatalogueRequest {
        category: "featured".into(),
        page_cursor: "page-2".into(),
    };
    assert_eq!(
        decode_catalogue_request(&encode_catalogue_request(&q).unwrap()).unwrap(),
        q
    );
    let page = StoreCataloguePage {
        catalog_revision: "rev-7".into(),
        offers: vec![StoreOffer {
            offer_key: "mount:lion".into(),
            title: "Lion".into(),
            price: 250,
            currency: "tibia_coin".into(),
        }],
        next_page_cursor: "next".into(),
        total_coins: 500,
        transferable_coins: 300,
    };
    assert_eq!(
        decode_catalogue_page(&encode_catalogue_page(&page).unwrap()).unwrap(),
        page
    );
    let h = StoreHistoryPage {
        total_pages: None,
        entries: vec![StoreHistoryEntry {
            order_id: uuid(1),
            offer_key: "mount:lion".into(),
            catalog_revision: "rev-7".into(),
            price: 250,
            currency: "tibia_coin".into(),
            purchased_at_unix_ms: 12,
        }],
        next_page_cursor: String::new(),
    };
    assert_eq!(
        decode_history_page(&encode_history_page(&h).unwrap()).unwrap(),
        h
    );
    let request = StoreHistoryRequest {
        page_cursor: "cursor".into(),
    };
    assert_eq!(
        decode_purchase_history_request(&encode_history_request(&request).unwrap()).unwrap(),
        (request.clone(), false)
    );
    let bytes = encode_purchase_history_request(&request).unwrap();
    assert_eq!(
        decode_purchase_history_request(&bytes).unwrap(),
        (request, true)
    );
    assert!(decode_coin_history_request(&bytes).is_err());
    let mut counted = h.clone();
    counted.total_pages = Some(2);
    let mut reply = encode_history_page(&counted).unwrap();
    assert_eq!(decode_history_page(&reply).unwrap(), counted);
    reply.extend([24, 2]);
    assert!(decode_history_page(&reply).is_err());
    counted.total_pages = Some(0);
    assert!(encode_history_page(&counted).is_err());
    let p = StorePurchaseRequest {
        purchase_request_id: uuid(2),
        offer_key: "mount:lion".into(),
        catalog_revision: "rev-7".into(),
        price: 250,
        currency: "tibia_coin".into(),
        requested_name: None,
    };
    assert_eq!(
        decode_purchase_request(&encode_purchase_request(&p).unwrap()).unwrap(),
        p
    );
    let r = StorePurchaseResult {
        code: StorePurchaseCode::Accepted,
        order_id: Some(uuid(3)),
        operation_id: Some(uuid(4)),
    };
    assert_eq!(
        decode_purchase_result(&encode_purchase_result(&r).unwrap()).unwrap(),
        r
    );
    let c = StoreClaimReceipt {
        operation_id: uuid(5),
        fulfilment_unit_id: "unit:1".into(),
        result: StoreClaimCode::Committed,
        recovery_generation: 9,
        decided_at_unix_ms: 42,
    };
    assert_eq!(
        decode_claim_receipt(&encode_claim_receipt(&c).unwrap()).unwrap(),
        c
    )
}
#[test]
fn personal_rename_purchase_preserves_the_name_and_rejects_inapplicable_fields() {
    let mut request = StorePurchaseRequest {
        purchase_request_id: uuid(3),
        offer_key: CHARACTER_NAME_CHANGE_OFFER.into(),
        catalog_revision: "revision".into(),
        price: 250,
        currency: "TIBIA_COIN".into(),
        requested_name: Some("Al Dric".into()),
    };
    let encoded = encode_purchase_request(&request).unwrap();
    assert_eq!(decode_purchase_request(&encoded), Ok(request.clone()));

    let mut duplicate = encoded.clone();
    crate::charm_wire::push_message_field(&mut duplicate, 7, b"Another Name");
    assert!(decode_purchase_request(&duplicate).is_err());

    let mut combined = encoded;
    crate::charm_wire::push_message_field(&mut combined, 6, b"\x12\x07Al Dric");
    assert!(decode_purchase_request_with_hireling(&combined).is_err());

    request.offer_key = "store:unrelated".into();
    assert!(encode_purchase_request(&request).is_err());
    request.requested_name = None;
    let mut wrong_offer = encode_purchase_request(&request).unwrap();
    crate::charm_wire::push_message_field(&mut wrong_offer, 7, b"Al Dric");
    assert!(decode_purchase_request(&wrong_offer).is_err());

    request.offer_key = CHARACTER_NAME_CHANGE_OFFER.into();
    request.requested_name = Some("a".repeat(MAX_NAME_INPUT_BYTES + 1));
    assert_eq!(
        encode_purchase_request(&request),
        Err(StoreWireError::LimitExceeded)
    );
}
#[test]
fn store_decoders_reject_bounds_before_allocating() {
    assert_eq!(
        decode_catalogue_request(&vec![0; MAX_STORE_REQUEST_BYTES + 1]),
        Err(StoreWireError::LimitExceeded)
    );
    assert_eq!(
        decode_catalogue_page(&vec![0; MAX_STORE_RESULT_BYTES + 1]),
        Err(StoreWireError::LimitExceeded)
    );
    let mut repeated = Vec::new();
    for _ in 0..=MAX_STORE_PAGE_ENTRIES {
        repeated.extend([10, 0])
    }
    assert_eq!(
        decode_history_page(&repeated),
        Err(StoreWireError::LimitExceeded)
    );
    let too_long = StoreCatalogueRequest {
        category: "x".repeat(MAX_STORE_KEY_BYTES + 1),
        page_cursor: String::new(),
    };
    assert!(encode_catalogue_request(&too_long).is_err());
    let mut invalid = uuid(1);
    invalid[6] = 0x40;
    let p = StorePurchaseRequest {
        purchase_request_id: invalid,
        offer_key: "a".into(),
        catalog_revision: "b".into(),
        price: 1,
        currency: "c".into(),
        requested_name: None,
    };
    assert!(encode_purchase_request(&p).is_err())
}
#[test]
fn purchase_results_are_closed_and_accepted_ids_are_required() {
    for code in [
        StorePurchaseCode::StaleQuote,
        StorePurchaseCode::OfferUnavailable,
        StorePurchaseCode::PurchaseDisabled,
        StorePurchaseCode::InsufficientBalance,
        StorePurchaseCode::AccountRestricted,
    ] {
        let r = StorePurchaseResult {
            code,
            order_id: None,
            operation_id: None,
        };
        assert_eq!(
            decode_purchase_result(&encode_purchase_result(&r).unwrap()).unwrap(),
            r
        )
    }
    assert!(decode_purchase_result(&[8, 7]).is_err());
    assert!(
        encode_purchase_result(&StorePurchaseResult {
            code: StorePurchaseCode::Accepted,
            order_id: None,
            operation_id: None
        })
        .is_err()
    )
}

#[test]
fn purchase_result_ids_match_acceptance_independently() {
    for code in [
        StorePurchaseCode::Accepted,
        StorePurchaseCode::StaleQuote,
        StorePurchaseCode::OfferUnavailable,
        StorePurchaseCode::PurchaseDisabled,
        StorePurchaseCode::InsufficientBalance,
        StorePurchaseCode::AccountRestricted,
    ] {
        for order_id in [None, Some(uuid(3))] {
            for operation_id in [None, Some(uuid(4))] {
                let result = StorePurchaseResult {
                    code,
                    order_id,
                    operation_id,
                };
                let mut wire = vec![8, code as u8];
                if let Some(id) = order_id {
                    wire.extend([18, 16]);
                    wire.extend(id);
                }
                if let Some(id) = operation_id {
                    wire.extend([26, 16]);
                    wire.extend(id);
                }
                let accepted = code == StorePurchaseCode::Accepted;
                let valid = order_id.is_some() == accepted && operation_id.is_some() == accepted;
                assert_eq!(decode_purchase_result(&wire).is_ok(), valid, "{result:?}");
                assert_eq!(encode_purchase_result(&result).is_ok(), valid, "{result:?}");
            }
        }
    }
}

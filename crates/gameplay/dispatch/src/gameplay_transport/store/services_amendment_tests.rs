//! The receipts of the services that Platform does not sell yet, byte for byte the fixtures of
//! `docs/contracts/protocol-oteryn/v1/store-services-amendment-v1.md`.
use crate::native_admission_source::store::service::{
    PRODUCT, ServiceCode, ServiceIntent, ServiceRequest, receipt,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A fixture's name and its text.
type Fixture = (&'static str, &'static str);

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("services_amendment_v1/", $name, ".json")),
        )
    };
}

/// Each service with the refusal that its own rule gives, its intent and both receipts.
const SERVICES: [(&str, ServiceCode, Fixture, Fixture, Fixture); 8] = [
    (
        "store:blessings:all-regular-1",
        ServiceCode::LimitReached,
        fixture!("intent.blessings-all-regular-1"),
        fixture!("receipt.blessings-all-regular-1.committed"),
        fixture!("receipt.blessings-all-regular-1.refused"),
    ),
    (
        "store:blessings:all-regular-5",
        ServiceCode::LimitReached,
        fixture!("intent.blessings-all-regular-5"),
        fixture!("receipt.blessings-all-regular-5.committed"),
        fixture!("receipt.blessings-all-regular-5.refused"),
    ),
    (
        "store:blessings:twist-of-fate-5",
        ServiceCode::LimitReached,
        fixture!("intent.blessings-twist-of-fate-5"),
        fixture!("receipt.blessings-twist-of-fate-5.committed"),
        fixture!("receipt.blessings-twist-of-fate-5.refused"),
    ),
    (
        "store:death-redemption",
        ServiceCode::TargetIneligible,
        fixture!("intent.death-redemption"),
        fixture!("receipt.death-redemption.committed"),
        fixture!("receipt.death-redemption.refused"),
    ),
    (
        "store:temple-teleport",
        ServiceCode::LimitReached,
        fixture!("intent.temple-teleport"),
        fixture!("receipt.temple-teleport.committed"),
        fixture!("receipt.temple-teleport.refused"),
    ),
    (
        "store:permanent-weekly-task-expansion",
        ServiceCode::AlreadyOwned,
        fixture!("intent.permanent-weekly-task-expansion"),
        fixture!("receipt.permanent-weekly-task-expansion.committed"),
        fixture!("receipt.permanent-weekly-task-expansion.refused"),
    ),
    (
        "store:instant-reward-access-30",
        ServiceCode::LimitReached,
        fixture!("intent.instant-reward-access-30"),
        fixture!("receipt.instant-reward-access-30.committed"),
        fixture!("receipt.instant-reward-access-30.refused"),
    ),
    (
        "store:main-character-change",
        ServiceCode::AlreadyOwned,
        fixture!("intent.main-character-change"),
        fixture!("receipt.main-character-change.committed"),
        fixture!("receipt.main-character-change.refused"),
    ),
];

/// The canonical bytes: no fixture value holds a space.
fn canonical(text: &str) -> String {
    text.split_whitespace().collect()
}

fn assert_receipt(
    intent: &ServiceIntent,
    code: ServiceCode,
    (name, expected): Fixture,
) -> TestResult {
    let written = receipt(
        "oteryn-game/store-consumer",
        intent,
        code,
        "7",
        "1792756812",
    )
    .map_err(|error| format!("{name}: {error:?}"))?;
    assert_eq!(String::from_utf8(written)?, canonical(expected), "{name}");
    Ok(())
}

fn intent((name, text): Fixture) -> Result<ServiceIntent, Box<dyn std::error::Error>> {
    ServiceIntent::decode(canonical(text).as_bytes())
        .map_err(|error| format!("{name}: {error:?}").into())
}

#[test]
fn the_receipts_of_the_amendment_are_the_ones_game_writes() -> TestResult {
    for (key, refusal, delivery, committed, refused) in SERVICES {
        let intent = intent(delivery)?;
        let ServiceRequest::Deliver(delivery) = intent.request() else {
            return Err(key.into());
        };
        assert_eq!((&*delivery.offer_key, &*delivery.grant_key), (key, key));
        assert_receipt(&intent, ServiceCode::Ok, committed)?;
        assert_receipt(&intent, refusal, refused)?;
    }
    Ok(())
}

#[test]
fn the_price_list_of_the_amendment_names_the_same_services() -> TestResult {
    let (_, text) = fixture!("price-list");
    let list: serde_json::Value = serde_json::from_str(text)?;
    let offers = list["offers"].as_array().ok_or("offers")?;
    assert_eq!(offers.len(), SERVICES.len());
    for (key, ..) in SERVICES {
        let offer = offers
            .iter()
            .find(|offer| offer["offer_key"] == key)
            .ok_or(key)?;
        assert_eq!(offer["max_quantity"], 1, "{key}");
        let [unit] = offer["units"].as_array().ok_or(key)?.as_slice() else {
            return Err(key.into());
        };
        assert_eq!(unit["grant_key"], key);
        assert_eq!(unit["product_id"], PRODUCT, "{key}");
        assert_eq!(unit["quantity"], 1, "{key}");
    }
    Ok(())
}

#[test]
fn the_refund_receipts_of_the_amendment_are_the_ones_game_writes() -> TestResult {
    let delivery = intent(fixture!("intent.temple-teleport"))?;
    let refund = intent(fixture!("intent.revoke-temple-teleport"))?;
    let ServiceRequest::Refund {
        delivery_operation_id,
    } = refund.request()
    else {
        return Err("refund".into());
    };
    assert_eq!(delivery_operation_id, delivery.operation_id());
    for (intent, code, name) in [
        (
            &delivery,
            ServiceCode::LineRevoked,
            fixture!("receipt.temple-teleport.revoked"),
        ),
        (
            &refund,
            ServiceCode::Ok,
            fixture!("receipt.revoke-temple-teleport.committed"),
        ),
        (
            &refund,
            ServiceCode::LineAlreadyClaimed,
            fixture!("receipt.revoke-temple-teleport.already-applied"),
        ),
    ] {
        assert_receipt(intent, code, name)?;
    }
    Ok(())
}

//! Store services bought in a session: the player learns that a service was applied,
//! refused with the coins returned, or is still being processed.
#![allow(clippy::expect_used)]

use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{serve, uuid};
use super::store_service_fixtures::{OFFER, PRICE, Platform, Unit, buyer, revision, wildcards};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::store::SELL_SERVICES;
use crate::gameplay_transport::store::service_worker::forget_conflict;
use crate::gameplay_transport::{ComposedFreshAdmission, run_store_receipt_outbox};
use crate::native_admission_source::store::prey_v2;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::Arc;
use std::time::Duration;

const CAPABILITIES: [u32; 4] = [
    wire::CAPABILITY_STORE_V1,
    wire::CAPABILITY_NAME_INPUT_V1,
    wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1,
    wire::CAPABILITY_STORE_REFUSAL_REASON_V1,
];

fn select(capabilities: &[u32]) -> TestResult<SelectedCapabilities> {
    let offered: Vec<_> = capabilities
        .iter()
        .map(|id| OfferedCapability {
            id: *id,
            requires: &[],
        })
        .collect();
    Ok(SelectedCapabilities::select(&offered, capabilities).ok_or("Store capabilities")?)
}

type Reply = (wire::StorePurchaseResult, Option<wire::StoreRefusalReason>);

struct Buyer<'a, 'b, 'c, 'd> {
    owner: ComposedFreshAdmission<'a, 'b, 'c>,
    admitted: AdmittedSession,
    platform: &'d Platform,
}

impl Buyer<'_, '_, '_, '_> {
    /// Confirm one purchase of the service catalogue.
    async fn buy(&mut self, seed: u8, offer: &str, price: u64) -> TestResult<Reply> {
        let name = (offer == wire::CHARACTER_NAME_CHANGE_OFFER).then(|| "Aldric Vale".to_owned());
        let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id(seed),
            offer_key: offer.into(),
            catalog_revision: revision().into(),
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: name,
        })
        .map_err(debug)?;
        let commands = [(wire::COMMAND_TYPE_STORE_PURCHASE, payload)];
        let sold = serve(&self.owner, &mut self.admitted, &commands);
        let values = SELL_SERVICES.scope((), sold).await?;
        let [(CommandStatus::Accepted, reply)] = values.as_slice() else {
            return Err(format!("purchase {seed}: {values:?}").into());
        };
        let selected = |id| self.admitted.continuity.selected_capabilities.contains(id);
        wire::decode_purchase_result_with_reason(
            selected(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
            selected(wire::CAPABILITY_STORE_REFUSAL_REASON_V1),
            reply,
        )
        .map_err(debug)
    }

    fn sent(&self) -> usize {
        self.platform.0.lock().expect("script").purchases.len()
    }

    /// Platform accepts the next purchase as this unit.
    fn accept(&self, unit: &Unit<'_>, intent: serde_json::Value) {
        let mut script = self.platform.0.lock().expect("script");
        script.accept = Some((unit.order(), unit.operation()));
        script.listed.push(intent);
    }
}

fn applied(unit: &Unit<'_>) -> Reply {
    let result = wire::StorePurchaseResult {
        code: wire::StorePurchaseCode::Accepted,
        order_id: Some(id(unit.seed + 2)),
        operation_id: Some(id(unit.seed + 1)),
    };
    (result, None)
}

fn answered(code: wire::StorePurchaseCode, reason: Option<wire::StoreRefusalReason>) -> Reply {
    let result = wire::StorePurchaseResult {
        code,
        order_id: None,
        operation_id: None,
    };
    (result, reason)
}

async fn exercise(h: &Harness) -> TestResult {
    use wire::StorePurchaseCode::{OfferUnavailable, PaidAwaitingDelivery};

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (controller, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        deps.admitted.world_id,
        None,
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let (account, world) = buyer(h).await?;
    assert_eq!(&world, admitted.world_id.as_bytes());
    admitted.controller.as_mut().ok_or("controller")?.account_id = account;
    admitted.continuity.selected_capabilities = select(&CAPABILITIES)?;

    let platform = Platform::default();
    let store = |prey: Option<prey_v2::Client>| {
        Arc::new(tokio::sync::Mutex::new(
            platform.client().with_prey_v2(prey),
        ))
    };
    owner.store = Some(store(None));
    let mut buyer = Buyer {
        owner,
        admitted,
        platform: &platform,
    };
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };

    // The service is applied once, and the same request gets the same answer.
    let bought = unit(60);
    buyer.accept(&bought, bought.intent(revision()));
    for _ in 0..2 {
        assert_eq!(buyer.buy(60, OFFER, PRICE).await?, applied(&bought));
        assert_eq!(wildcards(h).await?, 5);
        assert_eq!((buyer.sent(), platform.receipts().len()), (1, 1));
    }

    // Prey v2 sells the same goods in this World: a new purchase stops before its
    // reservation, and one that was already confirmed still finishes.
    let confirmed = unit(65);
    confirmed.reserve(true).await?;
    platform
        .0
        .lock()
        .expect("script")
        .listed
        .push(confirmed.intent(revision()));
    buyer.owner.store = Some(store(Some(prey_v2::Client::new(
        Box::new(platform.clone()),
        "oteryn-game/store-consumer".into(),
        uuid(&world),
        true,
    ))));
    assert_eq!(
        buyer.buy(70, OFFER, PRICE).await?,
        answered(OfferUnavailable, None)
    );
    assert!(!unit(70).reserved().await?);
    assert_eq!(buyer.sent(), 1);
    assert_eq!(buyer.buy(65, OFFER, PRICE).await?, applied(&confirmed));
    assert_eq!(buyer.buy(60, OFFER, PRICE).await?, applied(&bought));
    assert_eq!((buyer.sent(), wildcards(h).await?), (1, 10));
    buyer.owner.store = Some(store(None));

    // Platform refunded the unit before it was applied. An older client gets the
    // same answer without the reason.
    let refunded = unit(75);
    {
        let mut script = platform.0.lock().expect("script");
        script.accept = Some((refunded.order(), refunded.operation()));
        script.refunded.insert(refunded.operation());
    }
    for _ in 0..2 {
        assert_eq!(
            buyer.buy(75, OFFER, PRICE).await?,
            answered(OfferUnavailable, Some(wire::StoreRefusalReason::Refunded))
        );
    }
    buyer.admitted.continuity.selected_capabilities = select(&CAPABILITIES[..3])?;
    assert_eq!(
        buyer.buy(75, OFFER, PRICE).await?,
        answered(OfferUnavailable, None)
    );
    buyer.admitted.continuity.selected_capabilities = select(&CAPABILITIES)?;
    assert!(!refunded.reserved().await?);
    assert_eq!((buyer.sent(), wildcards(h).await?), (2, 10));

    // A refusal returns the coins with its receipt, so until Platform has it the
    // purchase is being processed.
    let refused = unit(80);
    let mut intent = refused.intent(revision());
    intent["grant_key"] = "store:prey-wildcards-20".into();
    buyer.accept(&refused, intent);
    platform.0.lock().expect("script").lose_receipts = true;
    for _ in 0..2 {
        assert_eq!(
            buyer.buy(80, OFFER, PRICE).await?,
            answered(PaidAwaitingDelivery, None)
        );
    }
    assert!(refused.decided().await?);
    platform.0.lock().expect("script").lose_receipts = false;
    let acknowledged = async {
        while !refused
            .check(
                "SELECT EXISTS (SELECT 1 FROM game_store_service_receipts
                 WHERE operation_id='{o}' AND acknowledged_at IS NOT NULL)",
            )
            .await?
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        TestResult::Ok(())
    };
    tokio::select! {
        () = run_store_receipt_outbox(&h.root, &authority, platform.client()) => {
            return Err("Store worker exited".into());
        }
        result = tokio::time::timeout(Duration::from_secs(20), acknowledged) => {
            result.map_err(|_| "Store worker did not publish the refusal")??;
        }
    }
    assert_eq!(
        platform.receipts().last(),
        Some(&(refused.operation().into(), "STORE_GRANT_UNKNOWN".into()))
    );
    assert_eq!(
        buyer.buy(80, OFFER, PRICE).await?,
        answered(OfferUnavailable, Some(wire::StoreRefusalReason::Other))
    );
    assert_eq!((buyer.sent(), wildcards(h).await?), (3, 10));

    // A conflict may hide an accepted purchase: it is kept and not sent again.
    let unknown = unit(85);
    for _ in 0..2 {
        assert_eq!(
            buyer.buy(85, OFFER, PRICE).await?,
            answered(PaidAwaitingDelivery, None)
        );
        assert!(unknown.reserved().await?);
        assert_eq!(buyer.sent(), 4);
    }
    forget_conflict(&id(85));

    // The session of the Character changes its name.
    let renamed = unit(90);
    let mut intent = renamed.intent(revision());
    for field in ["offer_key", "grant_key"] {
        intent[field] = wire::CHARACTER_NAME_CHANGE_OFFER.into();
    }
    buyer.accept(&renamed, intent);
    let offer = wire::CHARACTER_NAME_CHANGE_OFFER;
    for _ in 0..2 {
        assert_eq!(buyer.buy(90, offer, 250).await?, applied(&renamed));
        let name: String = sqlx::query_scalar("SELECT name FROM game_character_roots")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(name, "Aldric Vale");
        assert_eq!(buyer.sent(), 5);
    }
    eprintln!("STORE_SERVICE_SESSION_CASE_COMPLETED");
    Ok(())
}

#[test]
fn store_service_session_answers_with_the_outcome() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-session", || {
        run(async |admin| {
            let harness = Harness::create_appearance(admin, "store_service_session").await?;
            let result = exercise(&harness).await;
            harness.cleanup().await?;
            result
        })
    })
}

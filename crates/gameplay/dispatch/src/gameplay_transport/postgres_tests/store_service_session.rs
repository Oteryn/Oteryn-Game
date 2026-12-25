//! Store services bought in a session: the player learns that a service was applied,
//! finally refused, or is still being processed.
#![allow(clippy::expect_used)]

use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{serve, uuid};
use super::store_service_fixtures::{OFFER, PRICE, Platform, Unit, buyer, revision, wildcards};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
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

const BLESSING: &str = "store:blessing:the_spark_of_the_phoenix";
const PREY_SLOT: &str = "store:permanent-prey-slot";

type Reply = (wire::StorePurchaseResult, Option<wire::StoreRefusalReason>);

struct Buyer<'a, 'b, 'c, 'd> {
    owner: ComposedFreshAdmission<'a, 'b, 'c>,
    admitted: AdmittedSession,
    platform: &'d Platform,
}

impl Buyer<'_, '_, '_, '_> {
    /// Confirm one purchase.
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
        let values = serve(&self.owner, &mut self.admitted, &commands).await?;
        let [(status, reply)] = values.as_slice() else {
            return Err(format!("purchase {seed}: {values:?}").into());
        };
        let selected = |id| self.admitted.continuity.selected_capabilities.contains(id);
        let answer = wire::decode_purchase_result_with_reason(
            selected(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1),
            selected(wire::CAPABILITY_STORE_REFUSAL_REASON_V1),
            reply,
        )
        .map_err(debug)?;
        // Only a purchase that is still being processed comes with a rejected command.
        let open = answer.0.code == wire::StorePurchaseCode::PaidAwaitingDelivery;
        assert_eq!(*status == CommandStatus::Rejected, open, "purchase {seed}");
        Ok(answer)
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
    // The wire does not bound a price: one no column can hold is a miss, not a failed read.
    let unpriceable = crate::durability::store::StoreServicePurchase {
        purchase_id: id(91),
        account_id: id(92),
        character_id: id(93),
        offer_key: OFFER.to_owned(),
        catalog_revision: "1".repeat(64),
        price: u64::MAX,
        binding: None,
    };
    assert!(matches!(
        h.root.read_store_service_outcome(&unpriceable).await,
        Ok(None)
    ));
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

    // Platform refunds a refusal with its receipt, so until Platform has it the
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

    // A blessing adds its copy once.
    let blessed = unit(95);
    let mut intent = blessed.intent(revision());
    intent["offer_key"] = BLESSING.into();
    intent["grant_key"] = "store-blessing:oteryn:blessing.the_spark_of_the_phoenix".into();
    buyer.accept(&blessed, intent);
    for _ in 0..2 {
        assert_eq!(buyer.buy(95, BLESSING, 20).await?, applied(&blessed));
        let copies: (i64, i64) = sqlx::query_as(
            "SELECT count(*),coalesce(sum(copies),0)::bigint
             FROM game_character_store_blessing_copies
             WHERE blessing_key='oteryn:blessing.the_spark_of_the_phoenix'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((copies, buyer.sent()), ((1, 1), 5));
    }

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
        assert_eq!(buyer.sent(), 6);
    }

    // The request of the conflict was first sent from another World, which the
    // Character has left since. Its repeat names that World to Platform again.
    let origin = uuid(&id(99));
    assert!(
        unknown
            .check(&format!(
                "SELECT checkout_world_id='{}' FROM store_purchase_requests
                 WHERE purchase_request_id='{{p}}'",
                uuid(&world)
            ))
            .await?
    );
    unknown
        .force(&format!(
            "UPDATE store_purchase_requests SET checkout_world_id='{origin}'
             WHERE purchase_request_id='{{p}}'"
        ))
        .await?;
    assert_eq!(
        buyer.buy(85, OFFER, PRICE).await?,
        answered(PaidAwaitingDelivery, None)
    );
    {
        let script = platform.0.lock().expect("script");
        assert_eq!(script.purchases.len(), 7);
        assert_eq!(script.purchases[3]["world_id"], uuid(&world));
        assert_eq!(script.purchases[6]["world_id"], origin);
        assert_eq!(
            script.purchases[3]["purchase_request_id"],
            script.purchases[6]["purchase_request_id"]
        );
    }
    forget_conflict(&id(85));
    eprintln!("STORE_SERVICE_SESSION_CASE_COMPLETED");
    Ok(())
}

/// The permanent Prey slot has its first list as soon as the buyer learns of it, also
/// when the worker unlocked it.
async fn prey_slot(h: &Harness, by_worker: bool) -> TestResult {
    use oteryn_protocol_oteryn::prey;

    prepare_current_session(h).await?;
    super::daily_reward_fixtures::epoch(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let room = pin.qualified_room().clone();
    let (channel_pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = generation.active();
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let current = crate::gameplay_transport::character_gameplay_fence::current(
        &owner,
        admitted.game_session_id,
        false,
    )
    .await
    .ok_or("current character fence")?;
    admitted.item_fence = Some(current.item_fence());
    // Only a Character with a vocation has Prey slots.
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("training formula")?;
    let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
        crate::durability::character_build::BuildOccurrence::from_bytes(id(94)).map_err(debug)?,
        crate::durability::character_build::DurableBuildState::default(),
        "monk",
        formula,
        None,
    )
    .map_err(debug)?;
    owner
        .revision_sequencer
        .acquire(current.character_id)
        .await
        .commit_build(
            owner.root,
            owner.character,
            owner.holder,
            current,
            choice,
            formula,
            None,
        )
        .await
        .map_err(debug)?;
    let (account, world) = buyer(h).await?;
    admitted.controller.as_mut().ok_or("controller")?.account_id = account;
    let mut capabilities = CAPABILITIES.to_vec();
    capabilities.push(prey::CAPABILITY_PREY_V1);
    admitted.continuity.selected_capabilities = select(&capabilities)?;
    let platform = Platform::default();
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(platform.client())));
    assert!(owner.admit_prey(admitted).await);
    let mut buyer = Buyer {
        owner,
        admitted,
        platform: &platform,
    };
    let query = prey::encode_request(&prey::Request::Query).map_err(debug)?;
    let query = [(prey::COMMAND_TYPE_PREY, query)];

    let slot = Unit {
        h,
        account,
        world,
        seed: 60,
    };
    let mut intent = slot.intent(revision());
    intent["offer_key"] = PREY_SLOT.into();
    intent["grant_key"] = "permanent-prey-slot".into();
    if by_worker {
        // Platform hands out the operation only after the session asked for it.
        platform.0.lock().expect("script").accept = Some((slot.order(), slot.operation()));
        let open = answered(wire::StorePurchaseCode::PaidAwaitingDelivery, None);
        assert_eq!(buyer.buy(60, PREY_SLOT, 900).await?, open);
        platform.0.lock().expect("script").listed.push(intent);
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
                result.map_err(|_| "Store worker did not deliver the slot")?;
            }
        }
    } else {
        buyer.accept(&slot, intent);
    }
    let mut first = None;
    for _ in 0..2 {
        assert_eq!(buyer.buy(60, PREY_SLOT, 900).await?, applied(&slot));
        let values = serve(&buyer.owner, &mut buyer.admitted, &query).await?;
        let [(CommandStatus::Accepted, reply)] = values.as_slice() else {
            return Err(format!("Prey query: {values:?}").into());
        };
        let reply = prey::decode_reply(reply).map_err(debug)?;
        assert_eq!(reply.slots[2].state, 1);
        assert!(!reply.slots[2].creatures.is_empty());
        let list = format!("{:?}", reply.slots[2].creatures);
        assert_eq!(*first.get_or_insert(list.clone()), list);
    }
    assert_eq!((buyer.sent(), platform.receipts().len()), (1, 1));
    assert!(
        slot.check(&format!(
            "SELECT checkout_world_id='{}' FROM store_purchase_requests
             WHERE purchase_request_id='{{p}}'",
            uuid(&world)
        ))
        .await?
    );
    eprintln!("STORE_SERVICE_PREY_SLOT_CASE_COMPLETED");
    Ok(())
}

fn prey_slot_case(tag: &'static str, by_worker: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(tag, move || {
        run(async move |admin| {
            let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result = prey_slot(&harness, by_worker).await;
            harness.cleanup().await?;
            result
        })
    })
}

#[test]
fn store_service_session_gives_a_bought_prey_slot_its_first_list() -> TestResult {
    prey_slot_case("store_service_prey_slot", false)
}

#[test]
fn store_service_session_gives_a_slot_from_the_worker_its_first_list() -> TestResult {
    prey_slot_case("store_service_prey_worker", true)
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

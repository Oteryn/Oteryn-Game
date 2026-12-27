//! Two purchases of the Gold Pouch overlap for one Character: one debit and one pouch.
use super::fixture::{Harness, debug, join_two, run};
use super::store_fixtures::{FakePlatform, Ledger, purchase, purchase_request, uuid};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

const OFFER: &str = "store:gold-pouch";

/// Platform holds a debit until the other purchase has its answer, so the two overlap.
/// If the second one finds the first still open, it joins it: both ask for the same debit then,
/// so the wait ends without an answer and Platform takes the coins once.
struct SlowDebit {
    platform: FakePlatform,
    answered: Arc<Notify>,
    debit_started: Arc<Notify>,
}

impl StoreTransport for SlowDebit {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        Box::pin(async move {
            if operation == Operation::PurchaseStoreOfferV1 {
                self.debit_started.notify_one();
                let _ =
                    tokio::time::timeout(Duration::from_secs(3), self.answered.notified()).await;
            }
            self.platform.exchange(operation, body).await
        })
    }
}

#[test]
fn store_overlapping_gold_pouch_purchases_debit_and_deliver_once() -> TestResult {
    race(false)
}

#[test]
fn store_gold_pouch_retry_joins_the_pending_debit() -> TestResult {
    race(true)
}

fn race(join_pending: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-gold-pouch-race", move || {
        run(async |admin| scenario(admin, join_pending).await)
    })
}

async fn scenario(admin: String, join_pending: bool) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "store_gold_pouch_race", true, false).await?;
    let result = exercise(&harness, join_pending).await;
    harness.cleanup().await?;
    result
}

async fn attempt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    seed: u8,
    answered: &Notify,
) -> TestResult<wire::StorePurchaseResult> {
    let result = purchase(owner, admitted, purchase_request(seed, OFFER, 900)?).await;
    answered.notify_one();
    Ok(result?)
}

async fn exercise(harness: &Harness, join_pending: bool) -> TestResult {
    use sqlx::ConnectOptions as _;
    prepare_current_session(harness).await?;
    let options = harness
        .root
        .chat_relay_connect_options()
        .ok_or("database options")?;
    // Each attempt has its own database holder and its own runtime, like two processes.
    let other = DurabilityRoot::connect_test_runtime(options.to_url_lossy().as_str())?;
    maintain_ready(&other).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let first_authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let second_authority = other.open_character_authority(&seal).await.map_err(debug)?;
    let (first_deps, second_deps) = (Dependencies::new()?, Dependencies::new()?);
    let (generation, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        first_deps.admitted.world_id,
        None,
    );
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 5_000,
        world: uuid(first_deps.admitted.world_id.as_bytes()),
        ..Ledger::default()
    }));
    let debit_started = Arc::new(Notify::new());
    let answered = Arc::new(Notify::new());
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(first_deps.admitted.game_session_id)
        .await?
        .0;
    let mut first = first_deps.owner(harness, &first_authority);
    let mut second = second_deps.owner_from(&other, &harness.node, &second_authority);
    let (mut first_session, mut second_session) = (first_deps.admitted, second_deps.admitted);
    for (deps, owner, admitted) in [
        (&first_deps, &mut first, &mut first_session),
        (&second_deps, &mut second, &mut second_session),
    ] {
        owner.active_generation = generation.active();
        deps.initialize(owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(SlowDebit {
                platform: FakePlatform(Arc::clone(&ledger)),
                answered: Arc::clone(&answered),
                debit_started: Arc::clone(&debit_started),
            }),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_STORE_V1],
        )
        .ok_or("Store capability")?;
    }
    // Two commands of one session have different numbers. The second process answers its first
    // command before the race, so its stream knows where it stands.
    let unknown = purchase_request(82, "store:not-for-sale", 175)?;
    assert_eq!(
        purchase(&second, &mut second_session, unknown).await?.code,
        wire::StorePurchaseCode::OfferUnavailable
    );

    let (left, right) = join_two(attempt(&first, &mut first_session, 80, &answered), async {
        if join_pending {
            // The first request is journaled before Platform receives its debit.
            tokio::time::timeout(Duration::from_secs(3), debit_started.notified()).await?;
        }
        attempt(&second, &mut second_session, 81, &answered).await
    })
    .await;
    let results = [left?, right?];
    let codes = results.each_ref().map(|result| result.code);
    let answers = |code| codes.iter().filter(|answer| **answer == code).count();
    let accepted = answers(wire::StorePurchaseCode::Accepted);
    // The second purchase is refused, or it is a retry of the first and gets the same answer.
    assert!(accepted >= 1, "{codes:?}");
    assert_eq!(
        accepted + answers(wire::StorePurchaseCode::OfferUnavailable),
        2,
        "{codes:?}"
    );
    if join_pending {
        assert_eq!(accepted, 2, "the retry must join the open purchase");
    }
    if accepted == 2 {
        assert!(results[0].order_id.is_some());
        assert_eq!(results[0].order_id, results[1].order_id, "one order");
        assert!(results[0].operation_id.is_some());
        assert_eq!(
            results[0].operation_id, results[1].operation_id,
            "one delivery"
        );
    }
    {
        let platform = ledger.lock().map_err(|_| "ledger")?;
        assert!((1..=accepted).contains(&platform.purchases));
        assert_eq!(platform.debits, [900]);
        assert_eq!(platform.balance, 4_100);
    }
    let stored: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_instances
                 WHERE definition_production_key='oteryn:item.tibia.i23721' AND lifecycle=1),
                (SELECT count(*) FROM store_delivery_receipts),
                (SELECT count(*) FROM store_purchase_requests),
                (SELECT count(*) FROM game_store_item_reservations)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        stored,
        (1, 1, i64::try_from(accepted)?, 0),
        "pouches, deliveries, journals, reservations"
    );
    let case = if join_pending {
        "store_gold_pouch_retry_joins_the_pending_debit"
    } else {
        "store_overlapping_gold_pouch_purchases_debit_and_deliver_once"
    };
    eprintln!("POSTGRES_CASE_COMPLETED {case} accepted={accepted}");
    Ok(())
}

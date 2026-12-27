//! One purchase of several item units: no unit is delivered twice, and a unit that Platform
//! takes back is never delivered later.
use super::fixture::{Harness, debug, run};
use super::store_fixtures::{FakePlatform, Ledger, purchase, purchase_request, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REVOKED: &str = "0192b6a0-4c00-7000-8000-000000000704";
const KEPT: &str = "0192b6a0-4c00-7000-8000-000000000705";

#[test]
fn store_item_units_are_delivered_or_revoked_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-item-units", || run(scenario))
}

async fn scenario(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "store_item_units", true, false).await?;
    let result = exercise(&harness).await;
    harness.cleanup().await?;
    result
}

async fn potions(harness: &Harness) -> TestResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT i.quantity::bigint FROM game_item_instances i
         JOIN store_delivery_receipts r USING(item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i266' ORDER BY 1",
    )
    .fetch_all(&harness.pool)
    .await?)
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (generation, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        deps.admitted.world_id,
        None,
    );
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = generation.active();
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 100,
        world: uuid(admitted.world_id.as_bytes()),
        ..Ledger::default()
    }));
    let client = || {
        StoreClient::new(
            Box::new(FakePlatform(Arc::clone(&ledger))),
            "oteryn-game/store-consumer".into(),
        )
    };
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(client())));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[wire::CAPABILITY_STORE_V1])
            .ok_or("Store capability")?;

    // Three equal stacks are three units of the offer.
    let whole = purchase_request(80, "store:health-potion-300", 11)?;
    let bought = purchase(&owner, &mut admitted, whole).await?;
    assert_eq!(bought.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(potions(harness).await?, [100, 100, 100]);

    // The offer lists 100 and 25. Platform names the stack of 100 twice: one arrives.
    ledger.lock().map_err(|_| "ledger")?.repeat_first_unit = true;
    let pack = purchase_request(81, "store:health-potion-125", 6)?;
    for _ in 0..2 {
        serve(&owner, &mut admitted, std::slice::from_ref(&pack)).await?;
        assert_eq!(potions(harness).await?, [100; 4]);
    }

    // Platform takes back both units: the delivered one stays, the other is closed.
    let units: Vec<(sqlx::types::Uuid, bool)> = sqlx::query_as(
        "SELECT u.id::uuid,EXISTS(SELECT 1 FROM store_delivery_receipts r WHERE r.operation_id=u.id::uuid)
         FROM store_purchase_requests p,
              jsonb_array_elements_text(convert_from(p.answer,'UTF8')::jsonb->'operation_ids') u(id)
         WHERE jsonb_array_length(convert_from(p.answer,'UTF8')::jsonb->'operation_ids')=2",
    )
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(units.len(), 2);
    let open = units.iter().find(|unit| !unit.1).ok_or("open unit")?.0;
    let ready = {
        let mut platform = ledger.lock().map_err(|_| "ledger")?;
        for (delivery, delivered) in &units {
            let mut intent = platform.intents[&delivery.to_string()].clone();
            let operation = if *delivered { KEPT } else { REVOKED };
            intent["operation_kind"] = "REVOKE_UNCLAIMED".into();
            intent["operation_id"] = operation.into();
            intent["delivery_operation_id"] = delivery.to_string().into();
            intent["reversal_reason"] = "REFUND".into();
            platform.intents.insert(operation.into(), intent);
        }
        platform.receipt_ready = Arc::default();
        platform.receipt_ready.clone()
    };
    let answered = async {
        while ledger
            .lock()
            .is_ok_and(|platform| platform.revocations.len() < 2)
        {
            ready.notified().await;
        }
    };
    tokio::select! {
        () = crate::gameplay_transport::run_store_receipt_outbox(owner.root, owner.character, client()) => {
            return Err("Store worker exited".into());
        }
        done = tokio::time::timeout(Duration::from_secs(30), answered) => {
            done.map_err(|_| "the worker did not answer both revocations")?;
        }
    }
    {
        let platform = ledger.lock().map_err(|_| "ledger")?;
        assert_eq!(
            platform.revocations[REVOKED],
            ("STORE_OK".into(), Some(100))
        );
        assert_eq!(
            platform.revocations[KEPT],
            ("STORE_LINE_ALREADY_CLAIMED".into(), None)
        );
    }

    // The buyer repeats the request, now with the right unit: the closed operation stays closed.
    if let Some(intent) = ledger
        .lock()
        .map_err(|_| "ledger")?
        .intents
        .get_mut(&open.to_string())
    {
        intent["quantity"] = 25.into();
    }
    serve(&owner, &mut admitted, &[pack]).await?;
    assert_eq!(potions(harness).await?, [100; 4]);

    // A delivery that passed the early check still meets the stored decision.
    let late = sqlx::query(
        "INSERT INTO store_delivery_receipts
         SELECT (jsonb_populate_record(r,jsonb_build_object('operation_id',$1::uuid))).*
         FROM store_delivery_receipts r LIMIT 1",
    )
    .bind(open)
    .execute(&harness.pool)
    .await;
    assert!(
        matches!(&late, Err(sqlx::Error::Database(error)) if error.message().contains("revoked before its delivery")),
        "{late:?}"
    );

    // The reservation row of the closed purchase stays, but it claims no unique item any more:
    // had the revoked unit been the Gold Pouch, the player could buy one again.
    let claimed = sqlx::query(
        "UPDATE game_store_item_reservations SET unique_item='oteryn:item.tibia.i23721'",
    )
    .execute(&harness.pool)
    .await?;
    assert_eq!(claimed.rows_affected(), 1);
    {
        let mut platform = ledger.lock().map_err(|_| "ledger")?;
        platform.repeat_first_unit = false;
        platform.balance = 900;
    }
    let pouch = purchase_request(82, "store:gold-pouch", 900)?;
    assert_eq!(
        purchase(&owner, &mut admitted, pouch).await?.code,
        wire::StorePurchaseCode::Accepted
    );
    eprintln!("POSTGRES_CASE_COMPLETED store_item_units_are_delivered_or_revoked_once");
    Ok(())
}

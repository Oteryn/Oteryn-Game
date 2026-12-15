use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{FakePlatform, Ledger, purchase, purchase_request, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};

#[test]
fn store_refuses_second_delivery_operation_for_the_same_fulfilment_unit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-fulfilment-unit", || run(scenario))
}

async fn scenario(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "store_fulfilment_unit", true, false).await?;
    let result = exercise(&harness).await;
    harness.cleanup().await?;
    result
}

async fn exercise(harness: &Harness) -> TestResult {
    let offer = "store:exercise-sword";
    let unit = uuid(&id(101));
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
        balance: 60,
        world: uuid(admitted.world_id.as_bytes()),
        entitlement_override: Some(unit.clone()),
        fail_receipt: true,
        ..Ledger::default()
    }));
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(Arc::clone(&ledger))),
        "oteryn-game/store-consumer".into(),
    ))));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[wire::CAPABILITY_STORE_V1])
            .ok_or("Store capability")?;

    let first = purchase(&owner, &mut admitted, purchase_request(80, offer, 25)?).await?;
    assert_eq!(first.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(first.operation_id, Some(id(101)));
    let second = serve(&owner, &mut admitted, &[purchase_request(81, offer, 25)?]).await?;
    {
        let platform = ledger.lock().map_err(|_| "Store ledger")?;
        assert_eq!(
            platform.receipts, 0,
            "the first delivery acknowledgement was lost"
        );
        assert_eq!(platform.intents.len(), 2);
        for (operation, intent) in &platform.intents {
            assert_eq!(intent["operation_id"], operation.as_str());
            assert_eq!(intent["entitlement_id"], unit);
        }
    }

    let receipts: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT r.operation_id FROM store_delivery_receipts r
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE r.fulfilment_unit_id=$1 ORDER BY r.operation_id",
    )
    .bind(unit)
    .fetch_all(&harness.pool)
    .await?;
    let item_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i28552'",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        (receipts, item_count),
        (vec![sqlx::types::Uuid::from_bytes(id(101))], 1)
    );
    assert_eq!(second, [(CommandStatus::Rejected, Vec::new())]);
    eprintln!(
        "POSTGRES_CASE_COMPLETED store_refuses_second_delivery_operation_for_the_same_fulfilment_unit"
    );
    Ok(())
}

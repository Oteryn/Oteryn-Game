use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{
    FakePlatform, Ledger, fresh_store_session, platform_answer, platform_bytes, purchase,
    purchase_request, serve, uuid,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::store::StorePurchaseMode;
use crate::native_admission_source::{
    descriptor::Operation,
    store::{StoreClient, StoreTransport, TransportFailure},
};
use oteryn_protocol_oteryn::store as wire;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as SyncMutex};

const SWORD: &str = "store:exercise-sword";

#[test]
fn store_refusals_replay_exactly_without_debit_or_mint() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("e10-refusals", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "e10_refusals", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let account: sqlx::types::Uuid =
            sqlx::query_scalar("SELECT account_id FROM game_character_roots")
                .fetch_one(&harness.pool)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("fence")?);
        let mut controller_binding = admitted.controller.ok_or("controller")?;
        controller_binding.account_id = *account.as_bytes();
        admitted.controller = Some(controller_binding);
        let ledger = Arc::new(SyncMutex::new(Ledger {
            balance: 100,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(RestrictedAccount(FakePlatform(ledger.clone()))),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                wire::CAPABILITY_STORE_V1,
                wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
            ],
        )
        .ok_or("Store history selection")?;

        owner.store_purchases = StorePurchaseMode::DisabledRestoredBackup;
        let disabled = purchase_request(63, SWORD, 25)?;
        for _ in 0..2 {
            let result = purchase(&owner, &mut admitted, disabled.clone()).await?;
            assert_eq!(result, refusal(wire::StorePurchaseCode::PurchaseDisabled));
        }
        owner.store_purchases = StorePurchaseMode::Enabled;

        let unavailable = purchase_request(64, "store:unlisted", 25)?;
        for _ in 0..2 {
            let result = purchase(&owner, &mut admitted, unavailable.clone()).await?;
            assert_eq!(result, refusal(wire::StorePurchaseCode::OfferUnavailable));
        }

        let abandoned = admitted;
        admitted = fresh_store_session(&harness, &owner, admitted, 109)
            .await?
            .0;
        assert_ne!(abandoned.item_fence, admitted.item_fence);
        let restricted = purchase_request(65, SWORD, 25)?;
        let stale = owner
            .store_command(
                abandoned,
                abandoned.continuity.next_command_id,
                restricted.0,
                restricted.1.clone(),
            )
            .await;
        assert_eq!(stale, (CommandStatus::Rejected, Vec::new()));
        let stale_journal: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM store_purchase_requests WHERE purchase_request_id=$1)",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(65)))
        .fetch_one(&harness.pool)
        .await?;
        assert!(
            !stale_journal,
            "the abandoned generation must not reserve a checkout"
        );
        for _ in 0..2 {
            let result = purchase(&owner, &mut admitted, restricted.clone()).await?;
            assert_eq!(result, refusal(wire::StorePurchaseCode::AccountRestricted));
        }

        let (kind, payload) = purchase_request(66, SWORD, 25)?;
        let request = wire::decode_purchase_request(&payload).map_err(debug)?;
        let customized = wire::encode_hireling_purchase_request(
            &request,
            &wire::StoreHirelingCustomization {
                name: Some("Valid Name".into()),
                ..wire::StoreHirelingCustomization::default()
            },
        )
        .map_err(debug)?;
        let claim = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
            fulfilment_unit_id: uuid(&id(70)),
        })
        .map_err(debug)?;
        for command in [
            (kind, customized),
            (wire::COMMAND_TYPE_STORE_INBOX_CLAIM, claim),
        ] {
            for _ in 0..2 {
                let replies = serve(&owner, &mut admitted, std::slice::from_ref(&command)).await?;
                assert_eq!(
                    replies,
                    [(CommandStatus::Rejected, Vec::new())],
                    "{command:?}"
                );
            }
        }

        let (history, deliveries, items, claims): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_store_purchase_history),
                    (SELECT count(*) FROM store_delivery_receipts),
                    (SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i28552'),
                    (SELECT count(*) FROM game_depot_search_retrieve_receipts)",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!((history, deliveries, items, claims), (0, 0, 0, 0));
        {
            let ledger = ledger.lock().map_err(debug)?;
            assert_eq!(
                ledger.purchases, 1,
                "only the first restricted attempt reached Platform"
            );
            assert_eq!(ledger.balance, 100);
            assert!(ledger.debits.is_empty());
            assert_eq!(ledger.claims, 0);
        }
        eprintln!("POSTGRES_CASE_COMPLETED store_refusals_replay_exactly_without_debit_or_mint");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn refusal(code: wire::StorePurchaseCode) -> wire::StorePurchaseResult {
    wire::StorePurchaseResult {
        code,
        order_id: None,
        operation_id: None,
    }
}

struct RestrictedAccount(FakePlatform);

impl StoreTransport for RestrictedAccount {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>> {
        if operation != Operation::PurchaseStoreOfferV1 {
            return self.0.exchange(operation, body);
        }
        Box::pin(async move {
            let request = serde_json::from_str(body).map_err(|_| TransportFailure::Unavailable)?;
            self.0
                .0
                .lock()
                .map_err(|_| TransportFailure::Unavailable)?
                .purchases += 1;
            let mut answer = platform_answer(&request, None, 100, body);
            answer["result"] = "ACCOUNT_RESTRICTED".into();
            Ok(platform_bytes(&answer))
        })
    }
}

use super::fixture::{Harness, debug, id, run};
use super::guild_bank_fixtures::transport::exchange;
use super::store_fixtures::{FakePlatform, Ledger, purchase_request, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::{DurabilityRoot, IssuedSemanticPass};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, store as wire};
use std::sync::{Arc, Mutex};

#[test]
fn store_busy_before_debit_refuses_without_platform_or_journal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-before-debit", || {
        run(async |admin| scenario(admin, false).await)
    })
}

#[test]
fn store_busy_after_debit_replays_one_charge_receipt_and_inbox_item() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-after-debit", || {
        run(async |admin| scenario(admin, true).await)
    })
}

/// Take the real holder when the first delivery intent is read. At that point
/// the purchase reply is already journaled, and the next gameplay fence needs it.
struct HoldOnIntent {
    platform: FakePlatform,
    root: Option<DurabilityRoot>,
    pass: Arc<Mutex<Option<IssuedSemanticPass>>>,
}

impl StoreTransport for HoldOnIntent {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>> {
        if operation == Operation::ReadStoreOperationIntentV1
            && let Some(root) = self.root.take()
        {
            let pass = root.try_issue_semantic_pass().map_err(|_| TransportFailure::Unavailable);
            match (pass, self.pass.lock()) {
                (Ok(pass), Ok(mut slot)) => *slot = Some(pass),
                _ => return Box::pin(async { Err(TransportFailure::Unavailable) }),
            }
        }
        self.platform.exchange(operation, body)
    }
}

async fn scenario(admin: String, during_delivery: bool) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "store_holder_busy", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let deps = Dependencies::new()?;
    let (generation, _pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let mut owner = deps.owner(&h, &authority);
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
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let account: sqlx::types::Uuid = sqlx::query_scalar("SELECT account_id FROM game_character_roots")
        .fetch_one(&h.pool)
        .await?;
    admitted
        .controller
        .as_mut()
        .ok_or("Store controller")?
        .account_id = *account.as_bytes();

    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 60,
        world: uuid(admitted.world_id.as_bytes()),
        ..Ledger::default()
    }));
    let held = Arc::new(Mutex::new(None));
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(HoldOnIntent {
            platform: FakePlatform(Arc::clone(&ledger)),
            root: during_delivery.then(|| h.root.clone()),
            pass: Arc::clone(&held),
        }),
        "oteryn-game/store-consumer".into(),
    ))));

    let (kind, payload) = purchase_request(80, "store:exercise-sword", 25)?;
    let command_id = admitted.continuity.next_command_id;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[wire::CAPABILITY_STORE_V1])
            .ok_or("Store capability")?;
    let first = if during_delivery {
        let result = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
        let pass = held
            .lock()
            .map_err(debug)?
            .take()
            .ok_or("delivery did not hold the root")?;
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
        result
    } else {
        // Exercise the Store authority directly so the connection's own input
        // guards do not intercept the busy holder before Store sees the request.
        let pass = h.root.try_issue_background_semantic_pass()?;
        let result = owner
            .store_command(admitted, command_id, kind, payload.clone())
            .await;
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
        result
    };

    let journals: (i64, i64) =
        sqlx::query_as("SELECT count(*), count(answer) FROM store_purchase_requests")
            .fetch_one(&h.pool)
            .await?;
    if during_delivery {
        assert_eq!((ledger.lock().map_err(debug)?.purchases, journals), (1, (1, 1)));
        assert_eq!(counts(&h).await?, (0, 0));
        assert_eq!(first.0, CommandStatus::Accepted, "{first:?}");
        let first = wire::decode_purchase_result(&first.1).map_err(debug)?;
        assert_eq!(first.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(first.order_id, Some(id(121)));
        assert_eq!(first.operation_id, Some(id(101)));
        let replay = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
        assert_eq!(replay.0, CommandStatus::DuplicateReplay, "{replay:?}");
        assert_eq!(wire::decode_purchase_result(&replay.1).map_err(debug)?, first);
        // Further duplicates replay the terminal result after delivery has completed.
        assert_eq!(
            exchange(&owner, &mut admitted, command_id, kind, &payload).await?,
            replay
        );
        assert_eq!(counts(&h).await?, (1, 1));
        let ledger = ledger.lock().map_err(debug)?;
        assert_eq!((ledger.purchases, ledger.balance, ledger.receipts), (1, 35, 1));
        assert_eq!(ledger.debits, [25]);
    } else {
        assert_eq!(first, (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL.to_vec()));
        assert_eq!((ledger.lock().map_err(debug)?.purchases, journals), (0, (0, 0)));
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn counts(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM store_delivery_receipts),
                (SELECT count(*) FROM game_item_character_inbox_locations)",
    ).fetch_one(&h.pool).await?)
}

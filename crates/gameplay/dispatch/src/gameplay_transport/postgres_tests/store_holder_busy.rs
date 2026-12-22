use super::fixture::{Harness, debug, id, run};
use super::guild_bank_fixtures::transport::{exchange, exchange_with_reply};
use super::store_fixtures::{FakePlatform, Ledger, purchase_request, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::{DurabilityRoot, IssuedSemanticPass};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity,
};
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
        run(async |admin| scenario(admin, Contention::BeforeDebit).await)
    })
}

#[test]
fn store_busy_after_debit_replays_one_charge_receipt_and_inbox_item() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-after-debit", || {
        run(async |admin| scenario(admin, Contention::AfterDebit).await)
    })
}

#[test]
fn store_reconfirm_after_relog_refuses_busy_fence_then_delivers_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-reconfirm-busy-fence", || {
        run(async |admin| scenario(admin, Contention::Reconfirm).await)
    })
}

enum Contention {
    BeforeDebit,
    AfterDebit,
    Reconfirm,
}

/// Take the real holder when a delivery intent is read. At that point
/// the purchase reply is already journaled, and the next gameplay fence needs it.
struct HoldOnIntent {
    platform: FakePlatform,
    root: DurabilityRoot,
    remaining_holds: usize,
    pass: Arc<Mutex<Option<IssuedSemanticPass>>>,
}

impl StoreTransport for HoldOnIntent {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        if operation == Operation::ReadStoreOperationIntentV1 && self.remaining_holds > 0 {
            self.remaining_holds -= 1;
            let pass =
                crate::gameplay_transport::fixture_checkout(self.root.checkout_semantic_pass())
                    .expect("hold the fixture checkout before delivery");
            let Ok(mut slot) = self.pass.lock() else {
                return Box::pin(async { Err(TransportFailure::Unavailable) });
            };
            *slot = Some(pass);
        }
        self.platform.exchange(operation, body)
    }
}

async fn scenario(admin: String, contention: Contention) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "store_holder_busy", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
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
    let account: sqlx::types::Uuid =
        sqlx::query_scalar("SELECT account_id FROM game_character_roots")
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
            root: h.root.clone(),
            remaining_holds: match contention {
                Contention::BeforeDebit => 0,
                Contention::AfterDebit => 1,
                Contention::Reconfirm => 2,
            },
            pass: Arc::clone(&held),
        }),
        "oteryn-game/store-consumer".into(),
    ))));

    let (kind, payload) = purchase_request(80, "store:exercise-sword", 25)?;
    let command_id = admitted.continuity.next_command_id;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[wire::CAPABILITY_STORE_V1])
            .ok_or("Store capability")?;
    let during_delivery = !matches!(contention, Contention::BeforeDebit);
    let first = if during_delivery {
        exchange_with_reply(
            &owner,
            &mut admitted,
            command_id,
            kind,
            &payload,
            async || release_holder(&h.root, &held).await,
        )
        .await?
    } else {
        // Exercise the Store authority directly so the connection's own input
        // guards do not intercept the busy holder before Store sees the request.
        let pass = crate::gameplay_transport::fixture_checkout(
            h.root.checkout_background_semantic_pass(),
        )?;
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
        assert_eq!(
            (ledger.lock().map_err(debug)?.purchases, journals),
            (1, (1, 1))
        );
        assert_eq!(counts(&h).await?, (0, 0));
        let payload = if matches!(contention, Contention::Reconfirm) {
            let admission = FreshAdmissionStore::from_root(h.root.clone());
            let controller = admitted.controller.as_mut().ok_or("Store controller")?;
            let released = admission
                .release_logout_session(
                    admitted.game_session_id,
                    &uuid(account.as_bytes()),
                    controller.transport,
                )
                .await?;
            assert!(
                matches!(released, ExpiredLossReleaseV1::Released { .. }),
                "{released:?}"
            );
            let session =
                super::full_world_support::relogin_as(&h, id(41), *account.as_bytes(), id(111))
                    .await?;
            let current = admission.current_session(session).await?;
            let actor = {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .remove_terminal_session(admitted.game_session_id, deps.actor)
                    .map_err(debug)?;
                let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(actor, session, current.current_character_lease())
                    .map_err(debug)?;
                actor
            };
            deps.initialize_player(&owner, actor, session).await;
            controller.transport = current
                .current_transport()
                .ok_or("relogged Store transport")?;
            admitted.game_session_id = session;
            admitted.runtime_actor = Some(actor);
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            admitted.continuity = SessionContinuity {
                selected_capabilities: admitted.continuity.selected_capabilities,
                ..SessionContinuity::FRESH
            };

            let (_, reconfirm) = purchase_request(81, "store:exercise-sword", 25)?;
            let reconfirm_id = admitted.continuity.next_command_id;
            let reply = exchange_with_reply(
                &owner,
                &mut admitted,
                reconfirm_id,
                kind,
                &reconfirm,
                async || release_holder(&h.root, &held).await,
            )
            .await?;
            assert_eq!(
                reply,
                (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL.to_vec())
            );
            assert_eq!(counts(&h).await?, (0, 0));
            assert_eq!(ledger.lock().map_err(debug)?.purchases, 1);
            reconfirm
        } else {
            let replay = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
            assert_eq!(
                replay,
                (
                    CommandStatus::DuplicateReplay,
                    COMMAND_BUSY_REFUSAL.to_vec()
                )
            );
            assert_eq!(counts(&h).await?, (0, 0));
            payload
        };
        assert_eq!(
            first,
            (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL.to_vec())
        );
        let command_id = admitted.continuity.next_command_id;
        let delivered = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
        assert_eq!(delivered.0, CommandStatus::Accepted, "{delivered:?}");
        let delivered = wire::decode_purchase_result(&delivered.1).map_err(debug)?;
        assert_eq!(delivered.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(delivered.order_id, Some(id(121)));
        assert_eq!(delivered.operation_id, Some(id(101)));
        let replay = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
        assert_eq!(replay.0, CommandStatus::DuplicateReplay, "{replay:?}");
        assert_eq!(
            wire::decode_purchase_result(&replay.1).map_err(debug)?,
            delivered
        );
        // Further duplicates replay the terminal result after delivery has completed.
        assert_eq!(
            exchange(&owner, &mut admitted, command_id, kind, &payload).await?,
            replay
        );
        assert_eq!(counts(&h).await?, (1, 1));
        let matching: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_delivery_receipts r
             JOIN game_item_character_inbox_locations i USING(item_instance_id, character_id)
             WHERE r.operation_id=$1 AND r.purchase_request_id=$2",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(101)))
        .bind(sqlx::types::Uuid::from_bytes(id(80)))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(matching, 1);
        let ledger = ledger.lock().map_err(debug)?;
        assert_eq!(
            (ledger.purchases, ledger.balance, ledger.receipts),
            (1, 35, 1)
        );
        assert_eq!(ledger.debits, [25]);
    } else {
        // A Store refusal before the write has no payload; the connection adds its own detail.
        assert_eq!(first, (CommandStatus::Rejected, Vec::new()));
        assert_eq!(
            (ledger.lock().map_err(debug)?.purchases, journals),
            (0, (0, 0))
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn release_holder(
    root: &DurabilityRoot,
    held: &Mutex<Option<IssuedSemanticPass>>,
) -> TestResult {
    let pass = held
        .lock()
        .map_err(debug)?
        .take()
        .ok_or("delivery did not hold the root")?;
    // The held pass may outlive its own deadline while the command retries.
    drop(pass);
    root.await_ready().await?;
    Ok(())
}

async fn counts(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM store_delivery_receipts),
                (SELECT count(*) FROM game_item_character_inbox_locations)",
    )
    .fetch_one(&h.pool)
    .await?)
}

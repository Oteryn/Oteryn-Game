use super::fixture::{Harness, debug, id, join_two, run};
use super::guild_bank_fixtures::transport::exchange;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::store_fixtures::{FakePlatform, Ledger, purchase_request, recover_store_result, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::{DurabilityRoot, IssuedSemanticPass};
use crate::foundation::{CommandId, CommandRef, CommandStatus, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{
    ComposedFreshAdmission, ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration,
};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use oteryn_protocol_oteryn::{
    ClientCommandValue, decode_command_result, encode_client_command, store as wire,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[test]
fn store_busy_before_debit_refuses_without_platform_or_journal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-before-debit", || {
        run(async |admin| scenario(admin, Contention::BeforeDebit).await)
    })
}

/// The holder comes back within the command window: the open connection gets its answer.
#[test]
fn store_busy_after_debit_delivers_once_on_the_same_connection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-after-debit", || {
        run(async |admin| scenario(admin, Contention::AfterDebit).await)
    })
}

/// The holder stays away for the whole window: no answer, and receipt recovery delivers once.
#[test]
fn store_busy_past_the_window_leaves_delivery_to_recovery() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-past-window", || {
        run(async |admin| scenario(admin, Contention::PastWindow).await)
    })
}

/// The holder outlasts the wait and the stream closes; the player's own resume delivers once.
#[test]
fn store_busy_after_debit_replays_one_charge_receipt_and_inbox_item() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-resume", || {
        run(async |admin| scenario(admin, Contention::PastWindowResumed).await)
    })
}

#[test]
fn store_session_replaced_during_the_wait_delivers_nothing() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-replaced", || {
        run(async |admin| scenario(admin, Contention::Replaced).await)
    })
}

/// The second purchase waits behind the first one in the same connection.
#[test]
fn store_two_purchases_behind_a_busy_holder_keep_one_debit_per_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-busy-two", || {
        run(async |admin| scenario(admin, Contention::TwoPurchases).await)
    })
}

#[test]
fn store_reconfirm_after_relog_waits_for_a_busy_holder_then_delivers_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-reconfirm-busy-fence", || {
        run(async |admin| scenario(admin, Contention::Reconfirm).await)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Contention {
    BeforeDebit,
    AfterDebit,
    PastWindow,
    PastWindowResumed,
    Replaced,
    TwoPurchases,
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
    // The resumed case loses its connection and comes back through the production path.
    let recovery = if contention == Contention::PastWindowResumed {
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(recovery)
    } else {
        prepare_current_session(&h).await?;
        None
    };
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
    if let Some(recovery) = &recovery {
        const OFFERS: &[OfferedCapability] = &[OfferedCapability {
            id: wire::CAPABILITY_STORE_V1,
            requires: &[],
        }];
        let fence = admitted.item_fence.ok_or("Store item fence")?;
        owner.evidence = &recovery.evidence;
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[],
            fence.runtime_scope,
            fence.scope_ownership_generation.get(),
            "policy-1",
            OFFERS,
        )
        .map_err(debug)?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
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
                Contention::Reconfirm => 2,
                _ => 1,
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
    if contention != Contention::BeforeDebit {
        let mut commands = vec![(kind, payload.clone())];
        if contention == Contention::TwoPurchases {
            commands.push(purchase_request(81, "store:exercise-axe", 25)?);
        }
        // Past the window the connection parks the command; before that the purchase waits itself.
        let release_at = match contention {
            Contention::PastWindow | Contention::PastWindowResumed | Contention::Reconfirm => {
                RopeHolderRegistration::Command
            }
            _ => RopeHolderRegistration::Inner,
        };
        let session = admitted.game_session_id;
        let first = CommandRef::new(session, CommandId::new(command_id).map_err(debug)?);
        let replies = while_held(
            &owner,
            &held,
            release_at,
            async || {
                // The debit is saved, and nothing is delivered while the holder is away.
                assert_eq!(ledger.lock().map_err(debug)?.debits, [25]);
                assert_eq!(counts(&h).await?, (0, 0));
                if contention == Contention::Replaced {
                    let replaced = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions
                         SET current_generation=current_generation+1
                         WHERE game_session_id=$1",
                    )
                    .bind(sqlx::types::Uuid::from_bytes(*session.as_bytes()))
                    .execute(&h.pool)
                    .await?;
                    assert_eq!(replaced.rows_affected(), 1);
                }
                Ok(())
            },
            serve_until_replies(&owner, &mut admitted, &commands),
        )
        .await?;
        match contention {
            Contention::AfterDebit => {
                assert_delivered(&replies, &[(121, 101)])?;
                let replay = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
                assert_eq!(
                    replay,
                    (CommandStatus::DuplicateReplay, replies[0].1.clone())
                );
            }
            Contention::PastWindow => {
                assert!(replies.is_empty(), "{replies:?}");
                assert_eq!(counts(&h).await?, (0, 0));
                let recovered = recover_store_result(&owner, &mut admitted, first).await?;
                assert_delivered(&[(CommandStatus::Accepted, recovered)], &[(121, 101)])?;
            }
            Contention::PastWindowResumed => {
                assert!(replies.is_empty(), "{replies:?}");
                assert_eq!(counts(&h).await?, (0, 0));
                let ingress = &owner.states.command_ingress;
                assert!(ingress.pending_reconciliation(first));
                // Nothing here calls the recovery itself: only the real loss and resume may.
                assert_eq!(
                    owner.lose_control(admitted, Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                let resumed = resume_same_session(
                    &owner,
                    session,
                    &RecoverySource::token(92)?,
                    92,
                    &[wire::CAPABILITY_STORE_V1],
                )
                .await?;
                assert_eq!(
                    resumed.continuity.connection_generation,
                    admitted.continuity.connection_generation + 1
                );
                admitted = resumed;
                assert!(!ingress.pending_reconciliation(first));
                assert_eq!(counts(&h).await?, (1, 1), "the resume delivers the item");
                // The original command and its duplicate answer from the retained receipt.
                let replay = exchange(&owner, &mut admitted, command_id, kind, &payload).await?;
                assert_eq!(replay.0, CommandStatus::DuplicateReplay, "{replay:?}");
                assert_delivered(
                    &[(CommandStatus::Accepted, replay.1.clone())],
                    &[(121, 101)],
                )?;
                assert_eq!(
                    exchange(&owner, &mut admitted, command_id, kind, &payload).await?,
                    replay
                );
                let journals: (i64, i64) =
                    sqlx::query_as("SELECT count(*), count(answer) FROM store_purchase_requests")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(
                    (ledger.lock().map_err(debug)?.purchases, journals),
                    (1, (1, 1))
                );
            }
            Contention::Replaced => {
                assert!(replies.is_empty(), "{replies:?}");
                assert_eq!(
                    owner
                        .recover_pending_use_receipt_at_loss(&admitted, None)
                        .await,
                    None
                );
            }
            Contention::TwoPurchases => {
                assert_delivered(&replies, &[(121, 101), (122, 102)])?;
            }
            Contention::Reconfirm => {
                assert!(replies.is_empty(), "{replies:?}");
                assert_eq!(counts(&h).await?, (0, 0));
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
                let reconfirm = purchase_request(81, "store:exercise-sword", 25)?;
                let replies = while_held(
                    &owner,
                    &held,
                    RopeHolderRegistration::Inner,
                    async || {
                        assert_eq!(counts(&h).await?, (0, 0));
                        Ok(())
                    },
                    serve_until_replies(&owner, &mut admitted, &[reconfirm]),
                )
                .await?;
                assert_delivered(&replies, &[(121, 101)])?;
            }
            Contention::BeforeDebit => {}
        }
        let expected = match contention {
            Contention::Replaced => 0,
            Contention::TwoPurchases => 2,
            _ => 1,
        };
        assert_eq!(counts(&h).await?, (expected, expected));
        // An item receipt names its purchase through the journaled answer, not by its own column.
        let matching: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_delivery_receipts r
             JOIN game_item_character_inbox_locations i USING(item_instance_id, character_id)
             JOIN store_purchase_requests p USING(account_id, character_id)
             WHERE (r.operation_id, p.purchase_request_id) IN (($1, $2), ($3, $4))
               AND game_store_accepted_operation(p.answer)=r.operation_id",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(101)))
        .bind(sqlx::types::Uuid::from_bytes(id(80)))
        .bind(sqlx::types::Uuid::from_bytes(id(102)))
        .bind(sqlx::types::Uuid::from_bytes(id(81)))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(matching, expected);
        let ledger = ledger.lock().map_err(debug)?;
        assert_eq!(i64::try_from(ledger.receipts)?, expected);
        if contention == Contention::TwoPurchases {
            assert_eq!(
                (ledger.debits.as_slice(), ledger.balance),
                ([25, 25].as_slice(), 10)
            );
        } else {
            assert_eq!(
                (ledger.debits.as_slice(), ledger.balance),
                ([25].as_slice(), 35)
            );
        }
        eprintln!("STORE_HOLDER_BUSY_POSTGRES_EXECUTED");
    } else {
        // Exercise the Store authority directly so the connection's own input
        // guards do not intercept the busy holder before Store sees the request.
        let pass = crate::gameplay_transport::fixture_checkout(
            h.root.checkout_background_semantic_pass(),
        )?;
        let first = owner
            .store_command(admitted, command_id, kind, payload)
            .await;
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let journals: (i64, i64) =
            sqlx::query_as("SELECT count(*), count(answer) FROM store_purchase_requests")
                .fetch_one(&h.pool)
                .await?;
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

/// Runs `work`, returns the held pass once `release_at` registered while it was held, and
/// hands back the output. `while_waiting` runs before the return.
async fn while_held<T: std::fmt::Debug>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    held: &Mutex<Option<IssuedSemanticPass>>,
    release_at: RopeHolderRegistration,
    while_waiting: impl AsyncFnOnce() -> TestResult,
    work: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let (registered, mut registrations) = tokio::sync::mpsc::unbounded_channel();
    let mut work = std::pin::pin!(ROPE_HOLDER_REGISTRATIONS.scope(registered, work));
    let pass = loop {
        let registration = tokio::select! {
            result = &mut work => {
                return Err(format!("purchase ended before {release_at:?}: {result:?}").into());
            }
            registration = tokio::time::timeout(Duration::from_secs(10), registrations.recv()) => {
                registration?.ok_or("holder registrations closed")?
            }
        };
        if registration == release_at
            && let Some(pass) = held.lock().map_err(debug)?.take()
        {
            break pass;
        }
    };
    while_waiting().await?;
    // A pass that outlived its deadline retires the holder; readiness replaces it.
    let _ = pass.run(|_, _| Box::pin(async { Ok(()) })).await;
    super::maintain_authority_ready(owner).await;
    tokio::time::timeout(Duration::from_secs(30), work).await?
}

/// One connection carries `commands` and keeps its input open until each is answered or the
/// server closes it.
async fn serve_until_replies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    let before = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    for (command_id, (command_type, payload)) in (before.continuity.next_command_id..).zip(commands)
    {
        let frame = encode_client_command(
            before.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: *command_type,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
    }
    let serving = async move {
        let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let reading = async {
        let mut replies = Vec::new();
        while replies.len() < commands.len() {
            let Ok(frame) = read_frame(&mut client).await else {
                break;
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                replies.push((result.status, result.payload.to_vec()));
            }
        }
        // The server may already have closed the stream.
        let _ = client.shutdown().await;
        TestResult::Ok(replies)
    };
    let (end, replies) = join_two(serving, reading).await;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = end
    {
        *admitted = current;
    } else {
        return Err(format!("Store connection end: {end:?}").into());
    }
    replies
}

/// Each reply is an accepted purchase with its own Platform order and operation.
fn assert_delivered(replies: &[(CommandStatus, Vec<u8>)], orders: &[(u8, u8)]) -> TestResult {
    assert_eq!(replies.len(), orders.len(), "{replies:?}");
    for ((status, payload), (order, operation)) in replies.iter().zip(orders) {
        assert_eq!(*status, CommandStatus::Accepted, "{replies:?}");
        let result = wire::decode_purchase_result(payload).map_err(debug)?;
        assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(result.order_id, Some(id(*order)));
        assert_eq!(result.operation_id, Some(id(*operation)));
    }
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

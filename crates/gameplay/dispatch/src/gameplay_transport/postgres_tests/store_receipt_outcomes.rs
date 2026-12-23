//! RECEIPT-ALL R3: real COMMIT loss after a holder wake must retain the Store command.
use super::fixture::{Harness, debug};
use super::store_fixtures::{
    FakePlatform, Ledger, purchase, purchase_request, serve, serve_connection, uuid,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::store::claim::LOSE_RETRIEVAL_ACK;
use crate::gameplay_transport::{ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn store_claim_lost_commit_ack_after_holder_wake_resumes_once_postgres() -> TestResult {
    case(false, false)
}

#[test]
fn store_claim_read_failure_is_sequenced_and_stream_remains_usable_postgres() -> TestResult {
    case(true, false)
}

#[test]
fn store_claim_not_found_restore_race_lost_ack_replays_refusal_postgres() -> TestResult {
    case(false, true)
}

fn case(read_failure: bool, restore_race: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "store_receipt_outcomes", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (generation, pin) =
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
        let current = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        // Match the fixture's durable Account, rather than assuming the runtime controller seed.
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(
            admitted
                .item_fence
                .ok_or("fence")?
                .character_id
                .as_bytes()
                .as_slice(),
        )
        .fetch_one(&h.pool)
        .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            advertise_claims: true,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger)),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_STORE_V1],
        )
        .ok_or("Store selection")?;
        let bought = purchase(
            &owner,
            &mut admitted,
            purchase_request(80, "store:exercise-sword", 25)?,
        )
        .await?;
        assert_eq!(bought.code, wire::StorePurchaseCode::Accepted);
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
            .execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
            .execute(&h.pool).await?;
        let payload = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
            fulfilment_unit_id: uuid(&bought.operation_id.ok_or("delivery")?),
        })
        .map_err(debug)?;
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        if restore_race {
            use crate::gameplay_transport::store::claim::{
                CLAIM_RETRIEVAL_PROBE, ClaimRetrievalProbe,
            };
            let probe = Arc::new(ClaimRetrievalProbe::default());
            let commands = [(wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload.clone())];
            let replies = {
                let mut serving = std::pin::pin!(CLAIM_RETRIEVAL_PROBE.scope(
                    probe.clone(),
                    LOSE_RETRIEVAL_ACK.scope((), serve(&owner, &mut admitted, &commands))
                ));
                tokio::select! {
                    result = &mut serving => return Err(format!("claim ended before retrieval: {result:?}").into()),
                    result = tokio::time::timeout(Duration::from_secs(10),probe.before_retrieval.notified()) => result?,
                }
                let delivery = bought.operation_id.ok_or("delivery")?;
                sqlx::query("INSERT INTO game_store_restore_conflicts(operation_id,delivery_operation_id) VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid)")
                    .bind(delivery.as_slice()).execute(&h.pool).await?;
                probe.continue_retrieval.notify_one();
                tokio::time::timeout(Duration::from_secs(30), &mut serving).await??
            };
            assert!(replies.is_empty());
            let receipt: (bool,i64) = sqlx::query_as("SELECT found,retrieved FROM game_depot_search_retrieve_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_one(&h.pool).await?;
            assert_eq!(receipt, (false, 0));
            super::maintain_authority_ready(&owner).await;
            assert!(
                super::store_fixtures::recover_store_result(&owner, &mut admitted, command)
                    .await?
                    .is_empty()
            );
            assert!(
                owner
                    .root
                    .read_store_claim_source(bought.operation_id.ok_or("delivery")?)
                    .await
                    .map_err(debug)?
                    .is_none()
            );
        } else if read_failure {
            // A statement error preserves the holder and connection. Exhausting
            // a pass deadline instead retires the holder, which tests node recovery.
            sqlx::query("ALTER TABLE game_store_claim_operations RENAME TO store_claim_operations_unavailable")
                .execute(&h.pool).await?;
            let outcome = owner
                .store_command_receipt(
                    admitted,
                    command.command_id().get(),
                    wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                    payload.clone(),
                )
                .await;
            assert!(
                matches!(
                    outcome,
                    crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(_)
                ),
                "pre-issue database error must retain its read-failure classification"
            );
            let page = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                category: "consumables.exercise-weapons".into(),
                page_cursor: String::new(),
            })
            .map_err(debug)?;
            let replies = serve(
                &owner,
                &mut admitted,
                &[
                    (wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload),
                    (wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page),
                ],
            )
            .await?;
            sqlx::query("ALTER TABLE store_claim_operations_unavailable RENAME TO game_store_claim_operations")
                .execute(&h.pool).await?;
            assert_eq!(replies.len(), 2, "read refusal must preserve the stream");
            assert_eq!(replies[0].0, CommandStatus::Rejected);
            assert_eq!(replies[1].0, CommandStatus::Accepted);
            assert!(!owner.states.command_ingress.pending_reconciliation(command));
        } else {
            // Park the actual Channel serve loop before dispatch, then wake its holder ticket.
            let held =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            let commands = [(wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload.clone())];
            let reply = {
                // A live peer keeps the dispatch wait open while the fixture owns the holder.
                let mut serving = std::pin::pin!(LOSE_RETRIEVAL_ACK.scope(
                    (),
                    serve_connection(&owner, &mut admitted, &commands, false),
                ));
                tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        tokio::select! {
                            result = &mut serving => return Err(format!("serve ended before holder park: {result:?}").into()),
                            _ = tokio::task::yield_now() => {}
                        }
                        if h.root.has_holder_waiter() { return Ok::<_, Box<dyn std::error::Error>>(()); }
                    }
                }).await??;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                tokio::time::timeout(Duration::from_secs(30), &mut serving).await??
            };
            assert!(
                reply.is_empty(),
                "uncertain COMMIT must send no terminal Rejected"
            );
            assert!(owner.states.command_ingress.pending_reconciliation(command));
            let pending = owner
                .states
                .command_ingress
                .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
                .ok_or("read pending owner")?
                .ok_or("Store recovery owner")?;
            assert_eq!(pending.0, command);
            assert_eq!(pending.1, payload);
            assert!(matches!(
                pending.2,
                crate::gameplay_transport::session_ingress::UseReceipt::StoreClaim(..)
            ));
            assert_eq!(
                owner
                    .recover_pending_use_receipt_at_loss(&admitted, None)
                    .await,
                Some(())
            );
            assert!(!owner.states.command_ingress.pending_reconciliation(command));
            owner
                .states
                .command_ingress
                .recover_trade_continuity(&mut admitted)
                .ok_or("resume continuity")?;
            // The resumed stream replays the same delivery without another item move.
            let replay = serve(&owner, &mut admitted, &commands).await?;
            assert_eq!(replay.len(), 1);
            assert_eq!(
                wire::decode_claim_receipt(&replay[0].1)
                    .map_err(debug)?
                    .result,
                wire::StoreClaimCode::Committed
            );
            let moves: i64 = sqlx::query_scalar("SELECT count(*) FROM game_depot_search_retrieve_receipts WHERE game_session_id=encode($1,'hex')::uuid AND retrieved>0")
                .bind(command.game_session_id().as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(moves, 1);
            let inbox: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_character_inbox_locations")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(inbox, 0);
        }
        eprintln!("STORE_RECEIPT_OUTCOMES_POSTGRES_EXECUTED read_failure={read_failure}");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[derive(Clone, Copy)]
enum PurchaseFault {
    DebitResponse,
    RecoveryAnswer,
    ForegroundAnswer,
    RetainedIntent,
    FirstReservationRollback,
    RetryLinkRollback,
}

#[test]
fn store_purchase_lost_platform_debit_response_keeps_owner_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::DebitResponse)
}

#[test]
fn store_purchase_recovery_answer_commit_lost_ack_keeps_owner_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::RecoveryAnswer)
}

#[test]
fn store_purchase_answer_commit_lost_ack_resumes_item_delivery_once_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::ForegroundAnswer)
}

#[test]
fn store_purchase_retained_acceptance_intent_read_failure_keeps_owner_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::RetainedIntent)
}

#[test]
fn store_purchase_never_debits_after_first_reservation_rolled_back_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::FirstReservationRollback)
}

#[test]
fn store_purchase_never_debits_after_retry_link_rolled_back_postgres() -> TestResult {
    purchase_fault_case(PurchaseFault::RetryLinkRollback)
}

/// Drop a response only after the real Platform double has debited and saved its idempotent answer.
struct PurchaseResponseLoss {
    inner: FakePlatform,
    lose_debit: Arc<std::sync::atomic::AtomicBool>,
    lose_intent: Arc<std::sync::atomic::AtomicBool>,
}
impl crate::native_admission_source::store::StoreTransport for PurchaseResponseLoss {
    fn exchange<'a>(
        &'a mut self,
        operation: crate::native_admission_source::descriptor::Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<u8>,
                        crate::native_admission_source::store::TransportFailure,
                    >,
                > + Send
                + 'a,
        >,
    > {
        use crate::native_admission_source::{descriptor::Operation, store::TransportFailure};
        let lose_debit = self.lose_debit.clone();
        let lose_intent = self.lose_intent.clone();
        let response = self.inner.exchange(operation, body);
        Box::pin(async move {
            let bytes = response.await?;
            if (operation == Operation::PurchaseStoreOfferV1
                && lose_debit.swap(false, std::sync::atomic::Ordering::SeqCst))
                || (operation == Operation::ReadStoreOperationIntentV1
                    && lose_intent.swap(false, std::sync::atomic::Ordering::SeqCst))
            {
                return Err(TransportFailure::Unavailable);
            }
            Ok(bytes)
        })
    }
}

fn purchase_fault_case(fault: PurchaseFault) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let lose_debit = Arc::new(std::sync::atomic::AtomicBool::new(matches!(
            fault,
            PurchaseFault::DebitResponse | PurchaseFault::RecoveryAnswer
        )));
        let lose_intent = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let h = Harness::create_with_admission_seed(
            admin,
            "store_purchase_receipt_repair",
            true,
            false,
        )
        .await?;
        eprintln!("Store purchase recovery fixture database created");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (generation, pin) =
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
        let current = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        // Match the fixture's durable Account, rather than assuming the runtime controller seed.
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(
            admitted
                .item_fence
                .ok_or("fence")?
                .character_id
                .as_bytes()
                .as_slice(),
        )
        .fetch_one(&h.pool)
        .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            advertise_claims: true,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(PurchaseResponseLoss {
                inner: FakePlatform(ledger.clone()),
                lose_debit: lose_debit.clone(),
                lose_intent: lose_intent.clone(),
            }),
            "oteryn-game/store-consumer".into(),
        ))));
        // The negotiated extension must also keep an unresolved paid attempt open.
        let mut capabilities = vec![wire::CAPABILITY_STORE_V1];
        if matches!(fault, PurchaseFault::ForegroundAnswer) {
            capabilities.push(wire::CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1);
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
                .ok_or("Store selection")?;

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let commands = [purchase_request(81, "store:exercise-sword", 25)?];
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        let retry_rollback = matches!(fault, PurchaseFault::RetryLinkRollback);
        if retry_rollback {
            use crate::durability::store::{PurchaseRequest, PurchaseRequestState};
            use oteryn_gameplay_economy::store as rules;

            let request = wire::decode_purchase_request(&commands[0].1).map_err(debug)?;
            let character_id = admitted.item_fence.ok_or("Store fence")?.character_id;
            let purchase_request_id = super::fixture::id(80);
            let binding = rules::PurchaseStoreOffer {
                purchase_request_id: rules::PurchaseRequestId::from_bytes(purchase_request_id).map_err(debug)?,
                account_id: crate::domain::AccountId::from_bytes(*account.as_bytes()).map_err(debug)?,
                character_id,
                offer_key: request.offer_key,
                catalog_revision: request.catalog_revision,
                price: request.price,
                currency: rules::CurrencyKind::TibiaCoin,
            };
            let previous = PurchaseRequest {
                purchase_request_id, account_id: *account.as_bytes(), character_id: *character_id.as_bytes(),
                binding: binding.binding_digest().into(),
            };
            assert_eq!(owner.root.record_purchase_request(previous).await.map_err(debug)?, PurchaseRequestState::Sent);
        }
        let reservation_rollback = retry_rollback || matches!(fault, PurchaseFault::FirstReservationRollback);
        let response = if reservation_rollback {
            let (enter, entered) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel();
            let terminate = async {
                let pid = entered.await?;
                let relation = if retry_rollback {
                    "game_store_purchase_retries"
                } else {
                    "game_store_item_reservations"
                };
                let writer_holds_relation = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE pid=$1 AND relation=to_regclass($2)
                                    AND mode='RowExclusiveLock' AND granted)",
                ).bind(pid).bind(relation).fetch_one(&h.pool).await?;
                assert!(writer_holds_relation, "the paused writer must have staged its reservation or retry link");
                assert!(sqlx::query_scalar::<_, bool>("SELECT pg_terminate_backend($1, 1000)")
                    .bind(pid).fetch_one(&h.pool).await?);
                release.send(()).map_err(|_| "Store writer left the COMMIT barrier")?;
                eprintln!("STORE_PG reservation writer reached its COMMIT barrier");
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let write = crate::durability::with_store_write_commit_barrier(
                enter, released, serve(&owner, &mut admitted, &commands),
            );
            let (response, ()) = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::try_join!(write, terminate)
            }).await??;
            response
        } else if matches!(
            fault,
            PurchaseFault::ForegroundAnswer | PurchaseFault::RetainedIntent
        ) {
            crate::gameplay_transport::store::purchase_recovery::STALL_ANSWER_WRITE
                .scope((), serve(&owner, &mut admitted, &commands))
                .await?
        } else {
            serve(&owner, &mut admitted, &commands).await?
        };
        assert!(
            response.is_empty(),
            "issued purchase must withhold terminal Rejected"
        );
        let ingress = &owner.states.command_ingress;
        assert!(ingress.pending_reconciliation(command));
        let original_owner =
            assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
        assert_eq!(
            store_item_count(&h).await?,
            0,
            "foreground stopped before delivery"
        );
        if reservation_rollback {
            super::maintain_authority_ready(&owner).await;
            assert!(ledger.lock().map_err(debug)?.debits.is_empty());
            let previous_requests = i64::from(retry_rollback);
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM store_purchase_requests").fetch_one(&h.pool).await?, previous_requests);
            sqlx::query("ALTER TABLE store_purchase_requests RENAME TO unreadable_purchase_requests").execute(&h.pool).await?;
            let failed = owner.recover_pending_use_receipt_at_loss(&admitted, None).await;
            sqlx::query("ALTER TABLE unreadable_purchase_requests RENAME TO store_purchase_requests").execute(&h.pool).await?;
            assert_eq!(failed, None);
            assert!(ingress.pending_reconciliation(command));
            assert_eq!(owner.recover_pending_use_receipt_at_loss(&admitted, None).await, Some(()));
            assert!(!ingress.pending_reconciliation(command));
            assert!(ledger.lock().map_err(debug)?.debits.is_empty(), "receipt absence must not submit a first debit");
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM store_purchase_requests").fetch_one(&h.pool).await?, previous_requests);
            assert_eq!(store_item_count(&h).await?, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(ledger.lock().map_err(debug)?.debits, [25]);
        if matches!(
            fault,
            PurchaseFault::RecoveryAnswer | PurchaseFault::DebitResponse
        ) {
            // On the repaired tree recovery now sends the exact idempotent request,
            // then really COMMITs its answer; lose only that successful response.
            let recovered = crate::gameplay_transport::store::purchase_recovery::STALL_ANSWER_WRITE
                .scope(
                    (),
                    owner.recover_pending_use_receipt_at_loss(&admitted, None),
                )
                .await;
            assert_eq!(
                recovered, None,
                "answer writer failure is not proof of absence"
            );
            assert!(ingress.pending_reconciliation(command));
            assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
            let answered: i64 =
                sqlx::query_scalar("SELECT count(*) FROM store_purchase_requests WHERE state=2")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(
                answered, 1,
                "fault must follow the successful answer COMMIT"
            );
            assert_eq!(store_item_count(&h).await?, 0);
        }
        if matches!(fault, PurchaseFault::RetainedIntent) {
            // The lost answer COMMIT retired its holder. Finish the direct
            // fixture's maintenance before arming the next remote-read fault,
            // otherwise a root refusal can leave that one-shot unconsumed.
            super::maintain_authority_ready(&owner).await;
            assert!(!lose_intent.load(std::sync::atomic::Ordering::SeqCst));
            lose_intent.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(
                owner
                    .recover_pending_use_receipt_at_loss(&admitted, None)
                    .await,
                None
            );
            assert!(
                !lose_intent.load(std::sync::atomic::Ordering::SeqCst),
                "the retained-purchase retry must reach the injected intent read failure"
            );
            assert!(ingress.pending_reconciliation(command));
            assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
            assert_eq!(store_item_count(&h).await?, 0);
        }
        let retained_owner =
            assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
        assert!(
            original_owner.same_owner(&retained_owner),
            "recovery must keep the original receipt owner"
        );
        // Record real control loss: fulfilment must use the original generations
        // through the native reconnectable fence, without granting live control.
        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let lost = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        assert_eq!(
            lost.session_state(),
            crate::foundation::GameSessionState::Reconnectable
        );
        assert_eq!(
            owner
                .recover_pending_use_receipt_at_loss(&admitted, None)
                .await,
            Some(())
        );
        assert!(!ingress.pending_reconciliation(command));
        assert_eq!(
            store_item_count(&h).await?,
            1,
            "purchase accepts only after its item exists"
        );
        assert_eq!(
            owner
                .recover_pending_use_receipt_at_loss(&admitted, None)
                .await,
            Some(())
        );
        assert_eq!(store_item_count(&h).await?, 1);
        assert_eq!(ledger.lock().map_err(debug)?.debits, [25]);
        ingress
            .recover_trade_continuity(&mut admitted)
            .ok_or("resume continuity")?;
        let mut resumed = crate::gameplay_transport::session_ingress::SessionCommandStream::open(
            Some(ingress),
            &admitted,
        )
        .ok_or("resumed command stream")?;
        let action = resumed.begin(
            command.command_id().get(),
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        );
        let Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(frame, _)) =
            action
        else {
            return Err("original purchase did not replay".into());
        };
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        let result =
            oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.status, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::decode_purchase_result(result.payload)
                .map_err(debug)?
                .code,
            wire::StorePurchaseCode::Accepted
        );
        drop(resumed);
        eprintln!("STORE_PURCHASE_REPAIR_POSTGRES_EXECUTED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn assert_purchase_owner(
    ingress: &crate::gameplay_transport::session_ingress::SessionCommands,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    command: CommandRef,
    command_type: u32,
    payload: &[u8],
) -> TestResult<crate::gameplay_transport::store::purchase_recovery::Recovery> {
    assert!(ingress.pending_reconciliation(command));
    let (reference, bytes, receipt) = ingress
        .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
        .ok_or("pending receipt read")?
        .ok_or("purchase owner missing")?;
    assert_eq!(reference, command);
    assert_eq!(bytes, payload);
    let crate::gameplay_transport::session_ingress::UseReceipt::StorePurchase(fence, owner) =
        receipt
    else {
        return Err("retained receipt is not owned by Store purchase".into());
    };
    assert_eq!(Some(fence), admitted.item_fence);
    assert!(owner.matches(command, fence, command_type, payload));
    assert!(
        owner.was_issued(),
        "retained owner must retain its issuance facts"
    );
    Ok(owner)
}

async fn store_item_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_item_character_inbox_locations x JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i28552' AND i.lifecycle=1")
        .fetch_one(&h.pool).await?)
}

#[test]
fn store_claim_house_read_failure_after_holder_wake_keeps_stream_usable_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        use super::house_transfer_fixtures::{
            RecoverySource, TRANSFER_TEST_HOUSE, initialize_transfer_source, prepare_owned_session,
            prepare_transfer_scene,
        };
        use oteryn_protocol_oteryn::house_transfer as house_wire;

        let h =
            Harness::create_with_admission_seed(admin, "store_house_receipt", true, false).await?;
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (content, cells, deps) = prepare_transfer_scene(&h).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = content.active();
        owner.movement_cells = (&cells).into();
        owner.evidence = &evidence.evidence;
        owner.store = Some(super::store_fixtures::platform(
            deps.admitted.world_id.as_bytes(),
        ));
        let mut admitted =
            initialize_transfer_source(&h, &owner, &deps, cells.scope().generation_digest).await?;
        bind_store_house_boot(&mut owner, admitted)?;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(
                &owner,
                &[
                    house_wire::CAPABILITY_HOUSE_TRANSFER_V1,
                    wire::CAPABILITY_STORE_V1,
                ],
            )
            .await
            .ok_or("House Store selection")?;

        // Enter through the production framed handoff before exercising its House loop.
        let mut enter = vec![8, 1, 18, u8::try_from(TRANSFER_TEST_HOUSE.len())?];
        enter.extend_from_slice(TRANSFER_TEST_HOUSE.as_bytes());
        let entered = store_house_serve(
            &owner,
            &mut admitted,
            &[(house_wire::COMMAND_TYPE_HOUSE_TRANSFER, enter)],
        )
        .await?;
        assert_eq!(entered.len(), 1);
        assert_eq!(entered[0].0, CommandStatus::Accepted);
        let fence = admitted.item_fence.ok_or("House item fence")?;
        assert!(matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ));
        let house = owner
            .runtime
            .lock()
            .await
            .house_actor_state(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id,
            )
            .map_err(debug)?;
        assert_eq!(house.house, TRANSFER_TEST_HOUSE);
        assert_eq!(house.scope, fence.runtime_scope);

        let payload = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
            fulfilment_unit_id: uuid(&super::fixture::id(201)),
        })
        .map_err(debug)?;
        let page = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
            category: "consumables.exercise-weapons".into(),
            page_cursor: String::new(),
        })
        .map_err(debug)?;
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        // A real statement failure preserves the holder. A pass deadline
        // intentionally retires the root/node and cannot prove stream reuse.
        sqlx::query("ALTER TABLE game_store_claim_operations RENAME TO store_house_claim_operations_unavailable")
            .execute(&h.pool).await?;
        let outcome = owner
            .store_command_receipt(
                admitted,
                command.command_id().get(),
                wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                payload.clone(),
            )
            .await;
        assert!(
            matches!(
                outcome,
                crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(_)
            ),
            "House claim lookup failure must retain its pre-issue read classification"
        );
        let commands = [
            (wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload),
            (wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page),
        ];
        let probe = Arc::new(crate::gameplay_transport::store::claim::ClaimLookupProbe::default());
        let replies = {
            let mut serving = std::pin::pin!(
                crate::gameplay_transport::store::claim::CLAIM_LOOKUP_PROBE.scope(
                    probe.clone(),
                    store_house_serve(&owner, &mut admitted, &commands)
                )
            );
            // Startup and House readiness finish before we occupy the holder.
            tokio::select! {
                result = &mut serving => return Err(format!("House stream ended before claim lookup: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.lookup.notified()) => result?,
            }
            let held =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            probe.continue_lookup.notify_one();
            tokio::select! {
                result = &mut serving => return Err(format!("House stream skipped real Busy checkout: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.refused.notified()) => result?,
            }
            // The actual Busy result is retained at the handler boundary; return
            // promptly, before polling any House maintenance with this holder.
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            probe.continue_refused.notify_one();
            tokio::select! {
                result = &mut serving => return Err(format!("House stream skipped buffered redispatch: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.redispatched.notified()) => result?,
            }
            // After actual buffered redispatch the claim SELECT fails naturally;
            // the next catalogue command must succeed on this same connection.
            tokio::time::timeout(Duration::from_secs(30), &mut serving).await??
        };
        sqlx::query("ALTER TABLE store_house_claim_operations_unavailable RENAME TO game_store_claim_operations")
            .execute(&h.pool).await?;
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0], (CommandStatus::Rejected, Vec::new()));
        assert_eq!(replies[1].0, CommandStatus::Accepted);
        assert!(!owner.states.command_ingress.pending_reconciliation(command));
        assert_eq!(admitted.item_fence, Some(fence));
        eprintln!("STORE_RECEIPT_OUTCOMES_POSTGRES_EXECUTED house_claim_read_failure");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// These scopes really transfer, unlike Dependencies' gameplay-only default.
// Boot must retain the configured Store selection when authenticating handoff.
fn bind_store_house_boot(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::OfferedCapability;
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            requires: &[],
        },
        OfferedCapability {
            id: wire::CAPABILITY_STORE_V1,
            requires: &[],
        },
    ];
    let fence = admitted.item_fence.ok_or("House source fence")?;
    owner.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], fence.runtime_scope, fence.scope_ownership_generation.get(), "policy-1", OFFERS,
        ).map_err(debug)?;
    Ok(())
}

// House handoff advances the connection generation; encode each stream with
// its real admitted generation rather than the Channel-only fixture's seed.
async fn store_house_serve(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    commands: &[(u32, Vec<u8>)],
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let first_command = admitted.continuity.next_command_id;
    let mut input = Vec::new();
    for (command_id, (command_type, payload)) in (first_command..).zip(commands) {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: *command_type,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(frame.len())?.to_be_bytes());
        input.extend(frame);
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    // Keep input open while a command is parked. EOF is a real cancellation
    // event for the House loop, so send it only after its expected replies.
    let serving = async {
        let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let exchanging = async {
        client.write_all(&input).await?;
        let mut output = Vec::new();
        let mut received = 0;
        while received < commands.len() {
            let mut header = [0; 4];
            client.read_exact(&mut header).await?;
            let mut frame = vec![0; u32::from_be_bytes(header) as usize];
            client.read_exact(&mut frame).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                received += 1;
            }
            output.extend(header);
            output.extend(frame);
        }
        client.shutdown().await?;
        client.read_to_end(&mut output).await?;
        Ok::<_, Box<dyn std::error::Error>>(output)
    };
    let (end, output) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, exchanging)
    })
    .await?;
    *admitted = match end {
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) => current,
        _ => return Err(format!("House Store connection end: {end:?}").into()),
    };
    let output = output?;
    let mut cursor = 0;
    let mut replies = Vec::new();
    let mut previous_sequence = None;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let envelope =
            decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
        cursor += length + 4;
        if envelope.message_type() == MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                result.command_id,
                first_command + u64::try_from(replies.len())?
            );
            if let Some(previous) = previous_sequence {
                assert!(envelope.server_sequence() > previous);
            }
            previous_sequence = Some(envelope.server_sequence());
            replies.push((result.status, result.payload.to_vec()));
        }
    }
    Ok(replies)
}

#[test]
fn store_token_recovery_transaction_timeout_completes_original_postgres() -> TestResult {
    store_token_noncommit_case(true)
}

#[test]
fn store_token_recovery_refuses_a_rolled_back_purchase_postgres() -> TestResult {
    store_token_noncommit_case(false)
}

fn store_token_noncommit_case(timeout: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let lose_debit = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lose_intent = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let h = Harness::create_with_admission_seed(admin, "store_token_noncommit", true, false)
            .await?;
        eprintln!("Store token recovery fixture database created");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (generation, pin) =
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
        let current = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        // Match the fixture's durable Account, rather than assuming the runtime controller seed.
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(
            admitted
                .item_fence
                .ok_or("fence")?
                .character_id
                .as_bytes()
                .as_slice(),
        )
        .fetch_one(&h.pool)
        .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            advertise_claims: true,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(PurchaseResponseLoss {
                inner: FakePlatform(ledger.clone()),
                lose_debit: lose_debit.clone(),
                lose_intent: lose_intent.clone(),
            }),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_STORE_V1, wire::cosmetic_tokens::CAPABILITY],
        )
        .ok_or("Store selection")?;

        let _ = pin;
        let offer = crate::content::store_cosmetics::offer("store:outfit:field-surgeon")
            .ok_or("token offer")?;
        let request_id = super::fixture::id(83);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_cosmetic_tokens(character_id,world_id,balance,last_claim_id) VALUES($1,$2,$3,uuidv7())")
            .bind(sqlx::types::Uuid::from_bytes(*admitted.item_fence.ok_or("token fence")?.character_id.as_bytes()))
            .bind(sqlx::types::Uuid::from_bytes(*admitted.world_id.as_bytes()))
            .bind(i64::try_from(offer.price)?).execute(&mut *tx).await?;
        tx.commit().await?;
        let request = wire::StorePurchaseRequest {
            purchase_request_id: request_id,
            offer_key: offer.key.clone(),
            catalog_revision: crate::gameplay_transport::store::active_catalogue_revision().into(),
            price: offer.price,
            currency: wire::cosmetic_tokens::CURRENCY.into(),
            requested_name: None,
        };
        let commands = [(
            wire::cosmetic_tokens::PURCHASE,
            wire::encode_purchase_request(&request).map_err(debug)?,
        )];
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        let replies = if timeout {
            let mut blocker = h.pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock(842001)")
                .execute(&mut *blocker).await?;
            // The deferred trigger runs after staging the token debit and answer.
            // Arm PostgreSQL's own transaction timer and wait on the held lock.
            sqlx::raw_sql("
                CREATE SEQUENCE store_token_timeout_entered;
                CREATE FUNCTION store_token_commit_timeout() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    IF NEW.state=2 THEN
                        PERFORM nextval('store_token_timeout_entered');
                        PERFORM set_config('transaction_timeout','0',true);
                        PERFORM set_config('transaction_timeout','1ms',true);
                        PERFORM pg_advisory_xact_lock(842001);
                    END IF;
                    RETURN NEW;
                END $$;
                CREATE CONSTRAINT TRIGGER store_token_commit_timeout AFTER INSERT OR UPDATE
                    ON store_purchase_requests DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
                    EXECUTE FUNCTION store_token_commit_timeout();")
                .execute(&h.pool).await?;
            use crate::gameplay_transport::store::purchase_recovery::NONCOMMIT_PROBE_BARRIER;
            let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let probe = async {
                barrier.0.notified().await;
                let renamed = sqlx::query("ALTER TABLE store_purchase_requests RENAME TO unreadable_purchase_requests")
                    .execute(&h.pool).await;
                if let Err(error) = renamed {
                    return error;
                }
                // The purchase repeats a proof read that met a busy holder, so every turn passes.
                loop {
                    barrier.1.notify_one();
                    barrier.0.notified().await;
                }
            };
            let serving = NONCOMMIT_PROBE_BARRIER.scope(
                Arc::clone(&barrier), serve(&owner, &mut admitted, &commands),
            );
            let replies = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::select! {
                    replies = serving => replies,
                    error = probe => Err(error.into()),
                }
            }).await??;
            sqlx::query("ALTER TABLE unreadable_purchase_requests RENAME TO store_purchase_requests")
                .execute(&h.pool).await?;
            blocker.rollback().await?;
            assert!(sqlx::query_scalar::<_, bool>("SELECT is_called FROM store_token_timeout_entered")
                .fetch_one(&h.pool).await?, "the original token write must reach the deferred COMMIT timeout");
            eprintln!("STORE_PG token writer reached the deferred COMMIT timeout");
            replies
        } else {
            crate::gameplay_transport::store::purchase_recovery::LOSE_TOKEN_COMMIT
                .scope((), serve(&owner, &mut admitted, &commands))
                .await?
        };
        assert!(replies.is_empty());
        assert_purchase_owner(
            &owner.states.command_ingress,
            admitted,
            command,
            commands[0].0,
            &commands[0].1,
        )?;
        super::maintain_authority_ready(&owner).await;
        if !timeout {
            sqlx::query("ALTER TABLE store_purchase_requests RENAME TO unreadable_purchase_requests").execute(&h.pool).await?;
            let failed = owner.recover_pending_use_receipt_at_loss(&admitted, None).await;
            sqlx::query("ALTER TABLE unreadable_purchase_requests RENAME TO store_purchase_requests").execute(&h.pool).await?;
            assert_eq!(failed, None);
            assert!(owner.states.command_ingress.pending_reconciliation(command));
        }
        let completed = crate::gameplay_transport::AdmissionRetryBudget::for_command(owner.root)
            .retry_until(async || {
                owner
                    .recover_pending_use_receipt_at_loss(&admitted, None)
                    .await
                    == Some(())
            })
            .await;
        assert!(
            completed,
            "serialized absence following real 25P04 must finish the original"
        );
        assert!(!owner.states.command_ingress.pending_reconciliation(command));
        owner
            .states
            .command_ingress
            .recover_trade_continuity(&mut admitted)
            .ok_or("token continuity")?;
        assert_eq!(
            admitted.continuity.next_command_id,
            command.command_id().get() + 1
        );
        let mut resumed = crate::gameplay_transport::session_ingress::SessionCommandStream::open(
            Some(&owner.states.command_ingress),
            &admitted,
        )
        .ok_or("token resumed stream")?;
        let Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(frame, _)) =
            resumed.begin(
                command.command_id().get(),
                admitted.continuity.connection_generation,
                admitted.continuity.server_sequence,
                false,
            )
        else {
            return Err("rolled-back token command did not retain its result".into());
        };
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        let result =
            oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.command_id, command.command_id().get());
        // Duplicate replay rewrites the Foundation status for every terminal
        // result. The empty retained refusal has no accepted Store payload.
        assert_eq!(result.status, CommandStatus::DuplicateReplay);
        assert!(result.payload.is_empty());
        drop(resumed);
        let balance: i64 = sqlx::query_scalar(
            "SELECT balance FROM game_character_cosmetic_tokens WHERE character_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(
            *admitted.item_fence.ok_or("fence")?.character_id.as_bytes(),
        ))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(balance, i64::try_from(offer.price)?);
        let answers: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_purchase_requests WHERE purchase_request_id=$1 AND state=2",
        )
        .bind(sqlx::types::Uuid::from_bytes(request_id))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(answers, 0);
        let debits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_cosmetic_token_purchases WHERE purchase_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(request_id))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(debits, 0);
        let spent: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(spent),0)::bigint FROM game_character_cosmetic_token_spends WHERE character_id=$1",
        ).bind(sqlx::types::Uuid::from_bytes(*admitted.item_fence.ok_or("token fence")?.character_id.as_bytes()))
            .fetch_one(&h.pool).await?;
        assert_eq!(spent, 0);
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_store_cosmetics WHERE purchase_id=$1 AND operation_id IS NOT NULL",
        ).bind(sqlx::types::Uuid::from_bytes(request_id)).fetch_one(&h.pool).await?;
        assert_eq!(grants, 0);
        eprintln!("STORE_TOKEN_DEFINITIVE_NONCOMMIT_POSTGRES_EXECUTED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn store_purchase_issued_holder_redispatch_preserves_owner_after_fence_read_failure_postgres()
-> TestResult {
    // Keep input open while the buffered original parks and wakes. Queuing EOF
    // up front can disconnect an issued command before its intended redispatch.
    async fn serve_open(
        owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
        commands: &[(u32, Vec<u8>)],
    ) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
        use crate::foundation::{MessageType, decode_wire_envelope};
        use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut input = Vec::new();
        for (command_id, (command_type, payload)) in
            (admitted.continuity.next_command_id..).zip(commands)
        {
            let frame = oteryn_protocol_oteryn::encode_client_command(
                admitted.continuity.connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id,
                    command_type: *command_type,
                    payload,
                },
            )
            .map_err(debug)?;
            input.extend(u32::try_from(frame.len())?.to_be_bytes());
            input.extend(frame);
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        client.write_all(&input).await?;
        let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        if let ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) = end
        {
            *admitted = current;
        } else {
            return Err(format!("Store redispatch connection end: {end:?}").into());
        }
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        let mut cursor = 0;
        let mut replies = Vec::new();
        while cursor < output.len() {
            let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
            let envelope =
                decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
            cursor += length + 4;
            if envelope.message_type() == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                replies.push((result.status, result.payload.to_vec()));
            }
        }
        Ok(replies)
    }

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            "store_issued_holder_redispatch",
            true,
            false,
        )
        .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (generation, pin) =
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
        let current = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        // Match the fixture's durable Account, rather than assuming the runtime controller seed.
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(
            admitted
                .item_fence
                .ok_or("fence")?
                .character_id
                .as_bytes()
                .as_slice(),
        )
        .fetch_one(&h.pool)
        .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            advertise_claims: true,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_STORE_V1],
        )
        .ok_or("Store selection")?;

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;

        let commands = [purchase_request(82, "store:exercise-sword", 25)?];
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        let probe = Arc::new(crate::gameplay_transport::store::StoreRedispatchProbe::default());
        let (registered, mut registrations) = tokio::sync::mpsc::unbounded_channel();
        let replies = {
            let mut serving = std::pin::pin!(ROPE_HOLDER_REGISTRATIONS.scope(
                registered,
                crate::gameplay_transport::store::STORE_REDISPATCH_PROBE
                    .scope(probe.clone(), serve_open(&owner, &mut admitted, &commands)),
            ));
            tokio::select! {
                result = &mut serving => return Err(format!("purchase ended before send barrier: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.answer_issued.notified()) => result?,
            }
            assert_eq!(ledger.lock().map_err(debug)?.debits, [25]);
            // The direct fixture has no maintenance cadence. Establish readiness
            // before retaining its pass, never while the pass is checked out.
            super::maintain_authority_ready(&owner).await;
            // The failed checkout occurs after the actual remote debit.
            let held =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            probe.continue_answer.notify_one();
            tokio::select! {
                result = &mut serving => return Err(format!("issued command ended before refused checkout: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.answer_refused.notified()) => result?,
            }
            probe.continue_refused.notify_one();
            // The purchase itself waits one command window for the holder. Keep the pass
            // until that window ends and the connection parks the command. On wake, the
            // shared Channel gate sends issued non-item commands to receipt recovery
            // instead of invoking the foreground Store handler again.
            loop {
                tokio::select! {
                    result = &mut serving => return Err(format!("issued command ended before it parked: {result:?}").into()),
                    registration = tokio::time::timeout(Duration::from_secs(10), registrations.recv()) => {
                        if registration?.ok_or("holder registrations closed")? == RopeHolderRegistration::Command {
                            break;
                        }
                    }
                }
            }
            // A pass that outlived its deadline retires the holder; readiness replaces it.
            let _ = held.run(|_, _| Box::pin(async { Ok(()) })).await;
            super::maintain_authority_ready(&owner).await;
            tokio::time::timeout(Duration::from_secs(30), &mut serving).await??
        };
        assert!(
            replies.is_empty(),
            "issued redispatch sent a terminal result"
        );
        let ingress = &owner.states.command_ingress;
        assert!(ingress.pending_reconciliation(command));
        assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
        assert_eq!(store_item_count(&h).await?, 0);
        // Inject the pre-journal failure where production actually retries an
        // issued Store owner: receipt recovery after the holder wake. Requiring
        // another foreground fence barrier would contradict the shared safe gate.
        {
            let mut recovering = std::pin::pin!(
                crate::gameplay_transport::store::STORE_REDISPATCH_PROBE.scope(
                    probe.clone(),
                    owner.recover_pending_use_receipt_at_loss(&admitted, None),
                )
            );
            tokio::select! {
                result = &mut recovering => return Err(format!("recovery ended before original-owner fence read: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), probe.retry_fence.notified()) => result?,
            }
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
            probe.continue_fence.notify_one();
            let waiting = async {
                loop {
                    let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))")
                        .bind(blocker_pid).fetch_one(&h.pool).await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            };
            tokio::select! {
                result = &mut recovering => return Err(format!("recovery skipped actual fence SELECT: {result:?}").into()),
                result = tokio::time::timeout(Duration::from_secs(10), waiting) => result??,
            }
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(30), &mut recovering).await?,
                None
            );
            blocker.rollback().await?;
        }
        assert!(ingress.pending_reconciliation(command));
        assert_purchase_owner(ingress, admitted, command, commands[0].0, &commands[0].1)?;
        assert_eq!(store_item_count(&h).await?, 0);
        // A real SQL deadline can retire the holder; the direct fixture must
        // replace it only after the failed read has returned and the lock is gone.
        super::maintain_authority_ready(&owner).await;
        assert_eq!(
            owner
                .recover_pending_use_receipt_at_loss(&admitted, None)
                .await,
            Some(())
        );
        assert!(!ingress.pending_reconciliation(command));
        assert_eq!(store_item_count(&h).await?, 1);
        assert_eq!(ledger.lock().map_err(debug)?.debits, [25]);
        assert_eq!(
            owner
                .recover_pending_use_receipt_at_loss(&admitted, None)
                .await,
            Some(())
        );
        assert_eq!(store_item_count(&h).await?, 1);
        eprintln!("STORE_ISSUED_HOLDER_REDISPATCH_POSTGRES_EXECUTED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn store_claim_committed_in_channel_replays_original_source_in_house_postgres() -> TestResult {
    store_house_case(false)
}

#[test]
fn store_house_inbox_disconnect_during_prewrite_read_replays_refusal_postgres() -> TestResult {
    store_house_case(true)
}

fn store_house_case(disconnect_at_inbox_read: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        use super::house_transfer_fixtures::{
            RecoverySource, TRANSFER_TEST_HOUSE, initialize_transfer_source, prepare_owned_session,
            prepare_transfer_scene,
        };
        use oteryn_protocol_oteryn::house_transfer as house_wire;

        let h =
            Harness::create_with_admission_seed(admin, "store_house_replay", true, false).await?;
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (content, cells, deps) = prepare_transfer_scene(&h).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = content.active();
        owner.movement_cells = (&cells).into();
        owner.evidence = &evidence.evidence;
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            advertise_claims: true,
            world: uuid(deps.admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        let mut admitted =
            initialize_transfer_source(&h, &owner, &deps, cells.scope().generation_digest).await?;
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(
            admitted
                .item_fence
                .ok_or("Channel fence")?
                .character_id
                .as_bytes()
                .as_slice(),
        )
        .fetch_one(&h.pool)
        .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        bind_store_house_boot(&mut owner, admitted)?;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(
                &owner,
                &[
                    house_wire::CAPABILITY_HOUSE_TRANSFER_V1,
                    wire::CAPABILITY_STORE_V1,
                ],
            )
            .await
            .ok_or("House Store selection")?;
        let bought = store_house_serve(
            &owner,
            &mut admitted,
            &[purchase_request(80, "store:exercise-sword", 25)?],
        )
        .await?;
        assert_eq!(bought.len(), 1);
        assert_eq!(bought[0].0, CommandStatus::Accepted);
        let bought = wire::decode_purchase_result(&bought[0].1).map_err(debug)?;
        assert_eq!(bought.code, wire::StorePurchaseCode::Accepted);
        let delivery = bought.operation_id.ok_or("Store delivery")?;
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        let claim = (
            wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
            wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
                fulfilment_unit_id: uuid(&delivery),
            })
            .map_err(debug)?,
        );
        // The actual item move remains under its accepted Channel authority.
        let original =
            store_house_serve(&owner, &mut admitted, std::slice::from_ref(&claim)).await?;
        assert_eq!(original.len(), 1);
        assert_eq!(original[0].0, CommandStatus::Accepted);
        assert_eq!(
            wire::decode_claim_receipt(&original[0].1)
                .map_err(debug)?
                .result,
            wire::StoreClaimCode::Committed
        );
        let moved_before: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_depot_search_retrieve_receipts WHERE retrieved>0",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(moved_before, 1);

        // The framed transfer installs the genuine House actor and Instance fence.
        let mut enter = vec![8, 1, 18, u8::try_from(TRANSFER_TEST_HOUSE.len())?];
        enter.extend_from_slice(TRANSFER_TEST_HOUSE.as_bytes());
        let entered = store_house_serve(
            &owner,
            &mut admitted,
            &[(house_wire::COMMAND_TYPE_HOUSE_TRANSFER, enter)],
        )
        .await?;
        assert_eq!(entered.len(), 1);
        assert_eq!(entered[0].0, CommandStatus::Accepted);
        let fence = admitted.item_fence.ok_or("House fence")?;
        assert!(matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ));
        let house = owner
            .runtime
            .lock()
            .await
            .house_actor_state(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id,
            )
            .map_err(debug)?;
        assert_eq!(house.house, TRANSFER_TEST_HOUSE);
        assert_eq!(house.scope, fence.runtime_scope);

        if disconnect_at_inbox_read {
            let command = (
                wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                wire::encode_inbox_query(None),
            );
            let reference = CommandRef::new(
                admitted.game_session_id,
                CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
            );
            let replies = super::store_fixtures::disconnect_at_store_lookup(
                &owner,
                &mut admitted,
                command.clone(),
            )
            .await?;
            assert!(replies.is_empty(), "EOF cannot publish a live Inbox result");
            let ingress = &owner.states.command_ingress;
            assert!(
                !ingress.pending_reconciliation(reference),
                "an unissued House read must release its ordinal at EOF"
            );
            assert!(
                super::store_fixtures::recover_store_result(&owner, &mut admitted, reference)
                    .await?
                    .is_empty()
            );
            assert!(ingress.resumable(&admitted));
            let next = store_house_serve(&owner, &mut admitted, &[command]).await?;
            assert_eq!(next.len(), 1);
            assert_eq!(next[0].0, CommandStatus::Accepted);
            assert!(wire::decode_inbox_page(&next[0].1).map_err(debug)?.claims_require_channel);
        }

        // A new House command may replay historical committed claim evidence;
        // it does not authorize an ordinary item retrieval inside the House.
        let replay = store_house_serve(&owner, &mut admitted, &[claim]).await?;
        assert_eq!(
            replay, original,
            "House replay must preserve the immutable claim source"
        );
        let moved_after: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_depot_search_retrieve_receipts WHERE retrieved>0",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(moved_after, moved_before);
        let inbox: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_item_character_inbox_locations")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(inbox, 0);
        assert_eq!(ledger.lock().map_err(debug)?.debits, vec![25]);
        let calls_before = ledger.lock().map_err(debug)?.purchases;
        for (seed,key,price) in [(99,"store:exercise-sword",25),(100,"store:blessing:the_spiritual_shielding",15)] {
            let fresh = purchase_request(seed,key,price)?;
            let reply = store_house_serve(&owner,&mut admitted,&[fresh]).await?;
            assert_eq!(reply.len(),1);
            assert_eq!(wire::decode_purchase_result(&reply[0].1).map_err(debug)?.code,wire::StorePurchaseCode::OfferUnavailable);
            assert_eq!(ledger.lock().map_err(debug)?.purchases,calls_before,"fresh House purchase must not send a Platform debit");
            assert_eq!(ledger.lock().map_err(debug)?.debits,vec![25]);
        }
        eprintln!("STORE_RECEIPT_OUTCOMES_POSTGRES_EXECUTED house_claim_committed_replay");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

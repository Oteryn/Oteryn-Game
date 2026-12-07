//! RECEIPT-ALL R3: real COMMIT loss after a holder wake must retain the Store command.
use super::fixture::{Harness, debug};
use super::store_fixtures::{FakePlatform, Ledger, purchase, purchase_request, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::store::claim::LOSE_RETRIEVAL_ACK;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn store_claim_lost_commit_ack_after_holder_wake_resumes_once_postgres() -> TestResult {
    case(false)
}

#[test]
fn store_claim_read_failure_is_sequenced_and_stream_remains_usable_postgres() -> TestResult {
    case(true)
}

fn case(read_failure: bool) -> TestResult {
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
        if read_failure {
            // A real pre-issue PostgreSQL refusal, after fence admission succeeded.
            let mut blocker = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_store_claim_operations IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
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
            blocker.rollback().await?;
            assert_eq!(replies.len(), 2, "read refusal must preserve the stream");
            assert_eq!(replies[0].0, CommandStatus::Rejected);
            assert_eq!(replies[1].0, CommandStatus::Accepted);
            assert!(!owner.states.command_ingress.pending(command));
        } else {
            // Park the actual Channel serve loop before dispatch, then wake its holder ticket.
            let held =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            let commands = [(wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload.clone())];
            let reply = {
                let mut serving = std::pin::pin!(
                    LOSE_RETRIEVAL_ACK.scope((), serve(&owner, &mut admitted, &commands))
                );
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
            assert!(owner.states.command_ingress.pending(command));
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
            assert!(!owner.states.command_ingress.pending(command));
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

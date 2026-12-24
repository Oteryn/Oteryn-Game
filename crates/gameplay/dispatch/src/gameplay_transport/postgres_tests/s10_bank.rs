//! Source-bound bank population through NPC_TALK and the fenced bank writer.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, GameSessionId, MessageType, MovementFacing, NpcPlacement, NpcPlacementTable,
    NpcPlacements, decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::npc_command::BANK_CONFIRMATION_SETTLE;
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
    STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation, decode_npc_intent_result,
    encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::{io::AsyncWriteExt, sync::Notify};

#[derive(Clone, Copy)]
enum BankCase {
    DepositAndWithdraw,
    BusyEnqueue,
    LostAckUnreadableReceipt,
    CoinExchangeLostAck,
    CoinExchangeAcceptanceLostAck,
    TradeOfferAfterEnqueue,
    RootLockAfterEnqueue,
    BusyHolderAfterEnqueue,
}

#[test]
fn s10_eva_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("eva")
}

#[test]
fn crystal_adrian_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("adrian")
}

#[test]
fn crystal_flavius_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("flavius")
}

#[test]
fn bank_confirmation_yields_trade_lane_and_retries_first_busy_checkout() -> TestResult {
    run_bank("eva", BankCase::BusyEnqueue)
}

#[test]
fn bank_deposit_settles_on_same_socket_with_incoming_trade_offer() -> TestResult {
    run_bank("eva", BankCase::TradeOfferAfterEnqueue)
}

#[test]
fn bank_deposit_settles_on_same_socket_after_root_row_lock() -> TestResult {
    run_bank("eva", BankCase::RootLockAfterEnqueue)
}

#[test]
fn bank_deposit_settles_on_same_socket_after_a_busy_command_window() -> TestResult {
    run_bank("eva", BankCase::BusyHolderAfterEnqueue)
}

#[test]
fn bank_parked_confirmation_resumes_after_lost_ack_and_unreadable_receipt() -> TestResult {
    run_bank("eva", BankCase::LostAckUnreadableReceipt)
}

#[test]
fn npc_coin_exchange_recovers_after_commit_and_unreadable_receipt_postgres() -> TestResult {
    run_bank("paulie", BankCase::CoinExchangeLostAck)
}

#[test]
fn npc_coin_exchange_resume_finalizes_a_durably_accepted_request_postgres() -> TestResult {
    run_bank("paulie", BankCase::CoinExchangeAcceptanceLostAck)
}

fn run_bank_case(stem: &'static str) -> TestResult {
    run_bank(stem, BankCase::DepositAndWithdraw)
}

fn run_bank(stem: &'static str, case: BankCase) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(stem, case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "S10 bank PostgreSQL thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {stem}_bank duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn scenario(stem: &str, case: BankCase) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, &format!("s10_{stem}_bank"), true, false)
                .await?;
        let exchange = matches!(case, BankCase::CoinExchangeLostAck | BankCase::CoinExchangeAcceptanceLostAck);
        let combined_fault = exchange || matches!(case, BankCase::LostAckUnreadableReceipt);
        let recovery = if combined_fault {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            eprintln!("BANK_PG fixture database created");
            Some(source)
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
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                pin.qualified_room().map_revision_digest(),
                (2, 0, 7),
            ),
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
            super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
        } else {
            deps.initialize(&owner).await;
            deps.bind_current_lease(&owner).await?;
        }
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            if !combined_fault {
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
            }
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            let placed = runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: format!("oteryn:npc.{stem}"),
                            placements: vec![NpcPlacement {
                                x: u16::try_from(at.x + 1)?,
                                y: u16::try_from(at.y)?,
                                floor: -i8::try_from(at.floor)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            EntityRef {
                identity: placed.actors[0].placement_identity(),
                generation: placed.actors[0].actor_local_generation(),
            }
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 100)])
            .await?;
        if combined_fault {
            if exchange {
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
                    .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
                    .execute(&h.pool).await?;
            }
            deposit_after_lost_ack(&h, &owner, &deps, npc, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(
            case,
            BankCase::TradeOfferAfterEnqueue
                | BankCase::RootLockAfterEnqueue
                | BankCase::BusyHolderAfterEnqueue
        ) {
            settle_on_socket(&h, &owner, &deps, npc, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        use super::npc_paid_travel_fixtures::{line, talk};
        talk(&owner, &deps, npc, 1, "hi").await?;
        if matches!(case, BankCase::BusyEnqueue) {
            use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
            use crate::gameplay_transport::npc_command::BANK_CONFIRMATION_ENQUEUE;
            use crate::gameplay_transport::{HOLDER_TICKET_REGISTERED, fixture_checkout};
            // The reads before the prompt meet a holder that stays busy for the whole command
            // window: the request is refused and its outcome is known, so nothing disconnects.
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "current fence")?
                .ok_or("live session")?
                .item_fence();
            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            let busy = tokio::time::timeout(
                Duration::from_secs(5),
                owner.npc_talk(
                    deps.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: 2,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: "deposit 20".into(),
                    },
                ),
            )
            .await?;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            assert!(!busy.unknown, "a busy read has no unknown outcome");
            assert_eq!(busy.disposition, NpcIntentDisposition::RateLimited);
            owner.clock_origin -= Duration::from_secs(1);
            talk(&owner, &deps, npc, 3, "deposit 20").await?;
            let entered = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let queued = Arc::new(Notify::new());
            let confirmation = BANK_CONFIRMATION_ENQUEUE.scope(
                (Arc::clone(&entered), Arc::clone(&resume)),
                HOLDER_TICKET_REGISTERED
                    .scope(Arc::clone(&queued), talk(&owner, &deps, npc, 4, "yes")),
            );
            let contention = async {
                entered.notified().await;
                let held = fixture_checkout(h.root.checkout_semantic_pass())?;
                resume.notify_one();
                queued.notified().await;
                assert!(
                    owner.spell_lane.try_acquire().is_some(),
                    "Bank queued with the spell lane held"
                );
                held.run(|_, _| Box::pin(async { Ok(()) })).await
            };
            let (result, returned) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(confirmation, contention)
            })
            .await?;
            returned?;
            assert_eq!(line(&result?), "You have deposited 20 gold.");
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_npc_bank_confirmations WHERE completed",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(count, 1);
            let balance: i64 = sqlx::query_scalar(
                "SELECT COALESCE(sum(balance),0)::bigint FROM game_account_bank_balances",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(balance, 20);
            let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_bank_entries")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(entries, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if stem == "eva" {
            talk(&owner, &deps, npc, 2, "deposit 20").await?;
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar(
                "SELECT pg_backend_pid() FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
            )
            .bind(id(41).as_slice())
            .fetch_one(&mut *blocker)
            .await?;
            let waiting = tokio::time::timeout(
                Duration::from_secs(5),
                wait_for_bank_root_lock(&h, blocker_pid),
            );
            let confirmation = talk(&owner, &deps, npc, 3, "yes");
            tokio::pin!(confirmation);
            tokio::select! {
                result = &mut confirmation => {
                    return Err(format!("confirmation finished before the row-lock wait: {}", line(&result?)).into());
                }
                result = waiting => result??,
            }
            let runtime_available = deps.runtime.try_lock().is_ok();
            blocker.rollback().await?;
            assert_eq!(line(&confirmation.await?), "You have deposited 20 gold.");
            assert!(
                runtime_available,
                "enqueue held the channel runtime during the Character row-lock wait"
            );
        } else {
            for (command, text, expected) in [
                (2, "deposit 0", "You do not have enough gold."),
                (3, "deposit", "How much gold would you like to deposit?"),
                (4, "0", "You do not have enough gold."),
                (5, "20", "Do you want to deposit 20 gold?"),
                (6, "yes", "You have deposited 20 gold."),
            ] {
                owner.clock_origin -= Duration::from_secs(1);
                assert_eq!(
                    line(&talk(&owner, &deps, npc, command, text).await?),
                    expected,
                    "{text}"
                );
            }
        }
        let balance = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COALESCE(sum(balance),0)::bigint FROM game_account_bank_balances",
            )
            .fetch_one(&h.pool)
            .await
        };
        assert_eq!(balance().await?, 20);
        if stem != "eva" {
            owner.clock_origin -= Duration::from_secs(1);
            assert_eq!(
                line(&talk(&owner, &deps, npc, 7, "withdraw 0").await?),
                "There is not enough gold on your account."
            );
        }
        owner.clock_origin -= Duration::from_secs(1);
        assert_eq!(
            line(&talk(&owner, &deps, npc, 8, "withdraw").await?),
            "How much gold would you like to withdraw?"
        );
        if stem != "eva" {
            assert_eq!(
                line(&talk(&owner, &deps, npc, 9, "0").await?),
                "There is not enough gold on your account."
            );
        }
        assert_eq!(
            line(&talk(&owner, &deps, npc, 10, "5").await?),
            "Do you want to withdraw 5 gold?"
        );
        assert_eq!(balance().await?, 20);
        owner.clock_origin -= Duration::from_secs(1);
        talk(&owner, &deps, npc, 11, "yes").await?;
        assert_eq!(balance().await?, 15);
        let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_bank_entries")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(entries, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn settle_on_socket(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    npc: EntityRef,
    case: BankCase,
) -> TestResult {
    let inject_trade = matches!(case, BankCase::TradeOfferAfterEnqueue);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "current fence")?
        .ok_or("live session")?
        .item_fence();
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_NPC_SERVICE_V1],
    )
    .ok_or("NPC capabilities")?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let entered = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let serving =
        BANK_CONFIRMATION_SETTLE.scope((Arc::clone(&entered), Arc::clone(&resume)), async move {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        });
    let contention = async {
        entered.notified().await;
        let completed: bool =
            sqlx::query_scalar("SELECT completed FROM game_npc_bank_confirmations")
                .fetch_one(&h.pool)
                .await?;
        assert!(!completed);
        if inject_trade {
            let binding = deps.runtime.lock().await.binding();
            let peer = GameSessionId::decode(&id(84)).map_err(debug)?;
            owner
                .states
                .player_trades
                .seed_offered_for_test(binding, peer, session, id(72))
                .ok_or("incoming trade offer")?;
            assert!(owner.spell_lane.try_acquire().is_none());
            resume.notify_one();
        } else if matches!(case, BankCase::BusyHolderAfterEnqueue) {
            // The accepted deposit meets a holder that stays busy past the whole command window.
            let held =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            resume.notify_one();
            tokio::time::sleep(Duration::from_millis(2_000)).await;
            assert!(owner.spell_lane.try_acquire().is_some());
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        } else {
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar(
                "SELECT pg_backend_pid() FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_one(&mut *blocker)
            .await?;
            // Age the enqueue budget while the row is locked, then release it
            // only after settlement reaches the lock.
            tokio::time::sleep(Duration::from_millis(1_100)).await;
            resume.notify_one();
            wait_for_bank_root_lock(h, blocker_pid).await?;
            blocker.rollback().await?;
        }
        Ok(())
    };
    let driving = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        for (command_id, text, expected) in [
            (1, "hi", None),
            (2, "deposit 20", Some("Do you want to deposit 20 gold?")),
            (3, "yes", Some("You have deposited 20 gold.")),
        ] {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            let mut accepted = false;
            let mut reply = None;
            while !accepted || reply.is_none() {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok,
                        );
                        accepted = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                            reply = Some(decode_npc_conversation(delta.payload).map_err(debug)?);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(expected) = expected {
                assert_eq!(reply.ok_or("bank dialogue")?.lines, [expected]);
            }
        }
        if inject_trade {
            assert!(owner.states.player_trades.open(session));
        }
        client.shutdown().await?;
        Ok(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serving, async {
            let result: TestResult<((), ())> = tokio::try_join!(driving, contention);
            result
        }),
    )
    .await?;
    result?;
    let (completed, balance, entries): (bool, i64, i64) = sqlx::query_as(
        "SELECT (SELECT completed FROM game_npc_bank_confirmations),
                (SELECT COALESCE(sum(balance), 0)::bigint FROM game_account_bank_balances),
                (SELECT count(*) FROM game_account_bank_entries)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((completed, balance, entries), (true, 20, 1));
    Ok(())
}

async fn wait_for_bank_root_lock(h: &Harness, blocker_pid: i32) -> Result<(), sqlx::Error> {
    loop {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
             WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
             AND query LIKE 'SELECT account_id::text, world_id::text FROM game_character_roots%')",
        )
        .bind(blocker_pid)
        .fetch_one(&h.pool)
        .await?;
        if blocked {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn deposit_after_lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    npc: EntityRef,
    case: BankCase,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        HOLDER_TICKET_REGISTERED,
        connection::{ConnectionEnd, ControlLossResult},
        fixture_checkout,
        npc_command::{BANK_CONFIRMATION_ENQUEUE, BANK_ENQUEUE_ACK_LOST},
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    let acceptance = matches!(case, BankCase::CoinExchangeAcceptanceLostAck);
    let exchange = acceptance || matches!(case, BankCase::CoinExchangeLostAck);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "current fence")?
            .ok_or("live session")?
            .item_fence(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_NPC_SERVICE_V1],
    )
    .ok_or("NPC capabilities")?;

    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let parked = Arc::new(Notify::new());
    let ack_lost = Arc::new(AtomicBool::new(false));
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if exchange {
            let (end, reached) = if acceptance {
                crate::durability::coin_exchange::with_stalled_coin_acceptance(serve).await
            } else {
                crate::durability::coin_exchange::with_stalled_coin_finalization(serve).await
            };
            ack_lost.store(reached, Ordering::Release);
            end
        } else { BANK_CONFIRMATION_ENQUEUE
            .scope(
                (entered.clone(), release.clone()),
                HOLDER_TICKET_REGISTERED.scope(
                    parked.clone(),
                    BANK_ENQUEUE_ACK_LOST.scope(
                        ack_lost.clone(),
                        serve,
                    ),
                ),
            )
            .await };
        drop(server);
        end
    };
    let contention = async {
        if exchange {
            return Ok(());
        }
        entered.notified().await;
        let held = fixture_checkout(h.root.checkout_semantic_pass())?;
        release.notify_one();
        parked.notified().await;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        eprintln!("BANK_PG confirmation parked and woke");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let commands: &[_] = if exchange { &["hi", "change gold", "1", "yes"] } else { &["hi", "deposit 20", "yes"] };
    let ordinal = u64::try_from(commands.len())?;
    let driving = async move {
        loop {
            let bytes = read_frame(&mut client).await?;
            if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        for (command_id, &text) in (1..).zip(commands) {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            if command_id == ordinal {
                loop {
                    match read_frame(&mut client).await {
                        Ok(bytes) => assert_ne!(
                            decode_wire_envelope(&bytes).map_err(debug)?.message_type(),
                            MessageType::CommandResult
                        ),
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                            return Ok(payload);
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            loop {
                let bytes = read_frame(&mut client).await?;
                let frame = decode_wire_envelope(&bytes).map_err(debug)?;
                if frame.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(frame.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_npc_intent_result(result.payload).map_err(debug)?,
                        NpcIntentDisposition::Ok
                    );
                    break;
                }
            }
        }
        Err::<Vec<u8>, Box<dyn std::error::Error>>("missing bank confirmation".into())
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, async { tokio::try_join!(driving, contention) })
    })
    .await?;
    let (wire, ()) = result?;
    assert!(
        ack_lost.load(Ordering::Acquire),
        "enqueue reached PostgreSQL COMMIT"
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("bank connection ended with {end:?}").into());
    };
    let command = CommandRef::new(lost.game_session_id, CommandId::new(ordinal).map_err(debug)?);
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    if exchange {
        assert_eq!(owner.states.command_ingress.pending_use_receipt(lost.game_session_id, lost.item_fence)
            .flatten().map(|pending| pending.0), Some(command), "NPC exchange must retain an owner before COMMIT");
    }
    if acceptance {
        let result = sqlx::query_scalar::<_, i16>("SELECT result FROM game_coin_exchange_receipts")
            .fetch_one(&h.pool).await?;
        assert_eq!(result, 0, "only the accepted request survived the lost COMMIT acknowledgement");
    }
    let table = if exchange { "game_coin_exchange_receipts" } else { "game_npc_bank_confirmations" };
    use sqlx::AssertSqlSafe;
    sqlx::query(AssertSqlSafe(format!("ALTER TABLE {table} RENAME TO unreadable_bank_receipts")))
        .execute(&h.pool)
        .await?;
    let unavailable = owner.recover_pending_use_receipt(&lost).await;
    sqlx::query(AssertSqlSafe(format!("ALTER TABLE unreadable_bank_receipts RENAME TO {table}")))
        .execute(&h.pool)
        .await?;
    assert_eq!(unavailable, None);
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    let (resumed, payload) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        command,
        COMMAND_TYPE_NPC_TALK_INTENT,
        &wire,
        lost.continuity.server_sequence,
    )
    .await?;
    assert_eq!(resumed.continuity.next_command_id, ordinal + 1);
    assert_eq!(
        decode_npc_intent_result(&payload).map_err(debug)?,
        NpcIntentDisposition::Ok
    );
    if exchange {
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_coin_exchange_receipts WHERE result=1").fetch_one(&h.pool).await?, 1);
        let counts = sqlx::query_as::<_, (i64, i64)>(
            "SELECT COALESCE(sum(quantity) FILTER (WHERE definition_production_key = 'oteryn:item.tibia.i3031'), 0)::bigint,
                    COALESCE(sum(quantity) FILTER (WHERE definition_production_key = 'oteryn:item.tibia.i3035'), 0)::bigint
             FROM game_item_instances WHERE world_id=encode($1,'hex')::uuid",
        ).bind(id(42).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(counts, (0, 1), "one platinum replaces the original 100 gold");
        return Ok(());
    }
    let balances: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COALESCE(sum(balance), 0)::bigint FROM game_account_bank_balances),
                (SELECT count(*) FROM game_account_bank_entries)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(balances, (20, 1));
    Ok(())
}

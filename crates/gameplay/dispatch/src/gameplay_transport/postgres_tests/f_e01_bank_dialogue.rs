use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{
    ChannelContentPin, ConnectionGeneration, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, UseCommand, serve_admitted,
};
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
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";

#[derive(Clone, Copy)]
enum Case {
    Shop,
    Ledger,
    Refusals,
    ReplacedDuringConfirmation,
    LostWithdrawalReply,
}

#[test]
fn shop_refuses_invalid_purchases_and_charges_the_source_price_with_exact_change() -> TestResult {
    run_case(
        "shop_refuses_invalid_purchases_and_charges_the_source_price_with_exact_change",
        Case::Shop,
    )
}

#[test]
fn bank_dialogue_deposits_change_withdraws_and_transfers_in_ledger_order() -> TestResult {
    run_case(
        "bank_dialogue_deposits_change_withdraws_and_transfers_in_ledger_order",
        Case::Ledger,
    )
}

#[test]
fn bank_refuses_invalid_amount_insufficient_funds_unknown_recipient_and_full_backpack() -> TestResult
{
    run_case(
        "bank_refuses_invalid_amount_insufficient_funds_unknown_recipient_and_full_backpack",
        Case::Refusals,
    )
}

#[test]
fn bank_confirmation_cannot_write_after_connection_generation_changes() -> TestResult {
    run_case(
        "bank_confirmation_cannot_write_after_connection_generation_changes",
        Case::ReplacedDuringConfirmation,
    )
}

#[test]
fn bank_withdrawal_with_lost_reply_replays_once_under_replacement_generation() -> TestResult {
    run_case(
        "bank_withdrawal_with_lost_reply_replays_once_under_replacement_generation",
        Case::LostWithdrawalReply,
    )
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "E01 bank dialogue thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "f_e01_bank_dialogue", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let deps = Dependencies::with_content_and_capacity(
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
            3,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        if matches!(case, Case::Shop) {
            shop(&h, &owner, &deps).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let [npc] = super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &deps.admitted,
            ["oteryn:npc.adrian"],
            Some([(1, 0)]),
        )
        .await?;
        let entries = match case {
            Case::Ledger => vec![(CRYSTAL, 2)],
            // TibiaWiki: https://tibia.fandom.com/wiki/Backpack (20 slots).
            Case::Refusals => vec![(GOLD, 100); 19],
            _ => Vec::new(),
        };
        super::item_look_fixtures::seed_main_backpack(&h, &entries).await?;
        match case {
            Case::Refusals => {
                super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), 200, 175)
                    .await?;
            }
            Case::ReplacedDuringConfirmation | Case::LostWithdrawalReply => {
                super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), 20, 175).await?;
            }
            Case::Shop | Case::Ledger => {}
        }
        if matches!(case, Case::Ledger | Case::Refusals) {
            sqlx::query(
            "INSERT INTO game_character_account_guards(account_id) VALUES(encode($1,'hex')::uuid)",
        )
        .bind(id(82).as_slice())
        .execute(&h.pool)
        .await?;
            sqlx::query(
            "INSERT INTO game_character_roots
                (character_id, account_id, world_id, lifecycle, character_revision, profile_revision,
                 ruleset_revision, content_revision, starter_template_revision, name)
             SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, world_id, lifecycle,
                    1, profile_revision, ruleset_revision, content_revision, starter_template_revision, 'Bank Peer'
             FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid",
        )
        .bind(id(81).as_slice())
        .bind(id(82).as_slice())
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("live session")?
                .item_fence(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[CAPABILITY_NPC_SERVICE_V1],
        )
        .ok_or("NPC capabilities")?;

        if matches!(
            case,
            Case::ReplacedDuringConfirmation | Case::LostWithdrawalReply
        ) {
            bank_recovery(&h, &owner, &deps, npc, admitted, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        let initial_time = owner.owner_now().get() + 1;
        let advance_time = |command| {
            owner
                .states
                .test_owner_time
                .store(initial_time + command * 1_000_000_u64, Ordering::Relaxed);
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            await_snapshot(&mut client).await?;
            let generation = admitted.continuity.connection_generation;
            if matches!(case, Case::Refusals) {
                advance_time(1);
                bank_exchange(&mut client, generation, npc, 1, "hi").await?;
                let before = super::antidup::totals(&h.pool).await?;
                let ledger = super::guild_bank_fixtures::bank_seed::financial_snapshot(&h).await?;
                for (command, input, expected) in [
                    (2, "withdraw 0", "There is not enough gold on your account."),
                    (
                        3,
                        "transfer 201 gold to Bank Peer",
                        "There is not enough gold on your account.",
                    ),
                    (
                        4,
                        "transfer 1 gold to Missing Character",
                        "This player does not exist.",
                    ),
                    (5, "withdraw 300", "Do you want to withdraw 300 gold?"),
                    (6, "yes", "There is not enough gold on your account."),
                    // One free slot fits three platinum coins, but not one platinum and one gold.
                    (7, "withdraw 101", "Do you want to withdraw 101 gold?"),
                    (8, "yes", "There is not enough room in your backpack."),
                ] {
                    advance_time(command);
                    assert_eq!(
                        bank_exchange(&mut client, generation, npc, command, input).await?,
                        [expected],
                        "{input}",
                    );
                    assert_eq!(balance(&h, 40).await?, 200);
                    assert_eq!(balance(&h, 82).await?, 0);
                    assert_eq!(super::antidup::totals(&h.pool).await?, before);
                    assert_eq!(
                        super::guild_bank_fixtures::bank_seed::financial_snapshot(&h).await?,
                        ledger,
                    );
                }
                client.shutdown().await?;
                return Ok(());
            }
            // TibiaWiki: https://tibia.fandom.com/wiki/Currency
            // 1 crystal = 100 platinum, and 1 platinum = 100 gold.
            for (command, input, expected, balance_after) in [
                (1, "hi", None, 0),
                (
                    2,
                    "deposit 10101",
                    Some("Do you want to deposit 10101 gold?"),
                    0,
                ),
                (3, "yes", Some("You have deposited 10101 gold."), 10101),
                (
                    4,
                    "withdraw 101",
                    Some("Do you want to withdraw 101 gold?"),
                    10101,
                ),
                (5, "yes", Some("You have withdrawn 101 gold."), 10000),
                (
                    6,
                    "transfer 437 gold to Bank Peer",
                    Some("Do you want to transfer 437 gold to Bank Peer?"),
                    10000,
                ),
                (
                    7,
                    "yes",
                    Some("Very well. You have transferred 437 gold to Bank Peer."),
                    9563,
                ),
            ] {
                advance_time(command);
                let reply = bank_exchange(&mut client, generation, npc, command, input).await?;
                if let Some(expected) = expected {
                    assert_eq!(reply, [expected], "{input}");
                }
                assert_eq!(balance(&h, 40).await?, balance_after, "{input}");
                assert_eq!(balance(&h, 82).await?, if command == 7 { 437 } else { 0 });
                let expected_coins: &[(String, i64)] = match command {
                    1 | 2 => &[(CRYSTAL.into(), 2)],
                    3 | 4 => &[(GOLD.into(), 99), (PLATINUM.into(), 98)],
                    _ => &[(GOLD.into(), 100), (PLATINUM.into(), 99)],
                };
                assert_eq!(coins(&h).await?, expected_coins, "{input}");
            }
            let sender_chain: Vec<(i64, i64)> = sqlx::query_as(
                "WITH RECURSIVE ledger AS (
                   SELECT e.entry_id, e.previous_entry_id, e.balance_before, e.balance_after, 1 AS depth
                   FROM game_account_bank_balances b JOIN game_account_bank_entries e
                     ON e.entry_id = b.last_entry_id
                   WHERE b.account_id=encode($1,'hex')::uuid
                   UNION ALL
                   SELECT e.entry_id, e.previous_entry_id, e.balance_before, e.balance_after, depth+1
                   FROM game_account_bank_entries e JOIN ledger l ON l.previous_entry_id=e.entry_id
                   WHERE l.depth < 4
                 ) SELECT balance_before, balance_after FROM ledger ORDER BY depth DESC",
            )
            .bind(id(40).as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(sender_chain, [(0, 10101), (10101, 10000), (10000, 9563)]);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(
            Duration::from_secs(15),
            super::fixture::join_two(serving, driving),
        )
        .await?;
        result?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn shop(
    h: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    use super::npc_paid_travel_fixtures::talk;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::gameplay_transport::npc_trade_command::NpcTradeStep;
    use oteryn_protocol_oteryn::npc_service::{NpcTradeIntent, NpcTradeSide};

    const MEAT: &str = "oteryn:item.tibia.i3577";
    let admitted = &deps.admitted;
    let session = admitted.game_session_id;
    let [frodo, distant] = super::classic_quests_fixtures::install_with_offsets(
        owner,
        admitted,
        ["oteryn:npc.frodo", "oteryn:npc.adrian"],
        Some([(1, 0), (5, 0)]),
    )
    .await?;
    super::item_look_fixtures::seed_main_backpack(h, &[(PLATINUM, 1)]).await?;
    talk(owner, deps, frodo, 1, "hi").await?;
    let window = talk(owner, deps, frodo, 2, "trade")
        .await?
        .window
        .ok_or("Frodo's trade window")?;
    let (_, revision) = window.open.ok_or("open trade window")?;
    let meat_ref = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", MEAT, "definition-r1"))
        .ok_or("pinned meat definition")?;
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.item_definition_ref == meat_ref.get() && offer.side == NpcTradeSide::Buy
        })
        .ok_or("source meat offer")?;
    // Crystal 201189f8 data-global/npc/frodo.lua:113-122 sells meat for 5 gp each.
    assert_eq!((offer.count, offer.unit_price), (1, 5));
    let intent = NpcTradeIntent {
        npc_actor: frodo,
        catalogue_revision: revision,
        offer_index: u32::try_from(index)?,
        side: NpcTradeSide::Buy,
        quantity: 3,
        expected_unit_price: 5,
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("shop fence")?
        .item_fence();
    let trade = |command_id, intent, packed| {
        owner.npc_trade_with_delivery(
            deps.actor,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            },
            intent,
            packed,
        )
    };
    let trade_count =
        || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_npc_trades").fetch_one(&h.pool);
    let initial = super::antidup::totals(&h.pool).await?;
    for (command, input, packed, expected) in [
        (
            3,
            NpcTradeIntent {
                catalogue_revision: revision ^ 1,
                ..intent
            },
            false,
            NpcIntentDisposition::Stale,
        ),
        (
            4,
            NpcTradeIntent {
                quantity: 0,
                ..intent
            },
            false,
            NpcIntentDisposition::Rejected,
        ),
        (
            5,
            NpcTradeIntent {
                quantity: 100,
                ..intent
            },
            true,
            NpcIntentDisposition::InsufficientFunds,
        ),
    ] {
        let NpcTradeStep::Refused(refusal) = trade(command, input, packed).await else {
            return Err(format!("shop command {command} did not refuse").into());
        };
        assert_eq!(refusal.disposition, expected, "command {command}");
        assert_eq!(trade_count().await?, 0);
        assert_eq!(super::antidup::totals(&h.pool).await?, initial);
    }

    assert!(matches!(
        trade(6, intent, false).await,
        NpcTradeStep::Traded
    ));
    let receipt: (i64, i64) =
        sqlx::query_as("SELECT quantity::bigint, total_gold_units::bigint FROM game_npc_trades")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipt, (3, 15));
    assert_eq!(coins(h).await?, [(GOLD.into(), 85)]);
    let purchased: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(i.quantity), 0)::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(MEAT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(purchased, 3);
    let settled = super::antidup::totals(&h.pool).await?;
    talk(owner, deps, frodo, 7, "bye").await?;
    let NpcTradeStep::Refused(closed) = trade(8, intent, false).await else {
        return Err("closed shop accepted a purchase".into());
    };
    assert_eq!(closed.disposition, NpcIntentDisposition::NoConversation);
    assert_eq!(super::antidup::totals(&h.pool).await?, settled);

    // Retain focus to model the turn before the movement-side conversation close.
    let target = deps
        .runtime
        .lock()
        .await
        .visible_entities()
        .npcs
        .into_iter()
        .find(|entry| entry.actor.placement_identity() == distant.identity)
        .ok_or("distant NPC actor")?
        .actor;
    owner
        .states
        .chat
        .converse(session, |engaged| *engaged = Some(target));
    let NpcTradeStep::Refused(far) = trade(
        9,
        NpcTradeIntent {
            npc_actor: distant,
            ..intent
        },
        false,
    )
    .await
    else {
        return Err("distant shop accepted a purchase".into());
    };
    assert_eq!(far.disposition, NpcIntentDisposition::NotInRange);
    assert_eq!(trade_count().await?, 1);
    assert_eq!(super::antidup::totals(&h.pool).await?, settled);
    Ok(())
}

async fn bank_recovery(
    h: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    npc: EntityRef,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    use super::npc_paid_travel_fixtures::{dispatch_talk, line, talk};
    use crate::gameplay_transport::npc_command::{BANK_CONFIRMATION_ENQUEUE, recover_bank_talk};
    use tokio::sync::Notify;

    let original = admitted.item_fence.ok_or("bank fence")?;
    let before = super::antidup::totals(&h.pool).await?;
    let next_generation = original.connection_generation.get() + 1;
    let replace = || super::set_receipt_replay_generation(&h.pool, original, next_generation);
    let entry_count = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_account_bank_entries")
            .fetch_one(&h.pool)
    };
    if matches!(case, Case::ReplacedDuringConfirmation) {
        talk(owner, deps, npc, 1, "hi").await?;
        let prompt = talk(owner, deps, npc, 2, "withdraw 5").await?;
        assert_eq!(line(&prompt), "Do you want to withdraw 5 gold?");
        let entered = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let confirmation = BANK_CONFIRMATION_ENQUEUE.scope(
            (Arc::clone(&entered), Arc::clone(&resume)),
            dispatch_talk(owner, deps, npc, 3, "yes"),
        );
        let replacement = async {
            entered.notified().await;
            replace().await?;
            resume.notify_one();
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (refused, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::try_join!(confirmation, replacement)
        })
        .await??;
        assert_eq!(refused.disposition, NpcIntentDisposition::Rejected);
        assert!(!refused.unknown);
        let retained: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_bank_confirmations")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(retained, 0);
        assert_eq!(entry_count().await?, 1);
        assert_eq!(super::antidup::totals(&h.pool).await?, before);
    } else {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async move {
            await_snapshot(&mut client).await?;
            let generation = admitted.continuity.connection_generation;
            bank_exchange(&mut client, generation, npc, 1, "hi").await?;
            assert_eq!(
                bank_exchange(&mut client, generation, npc, 2, "withdraw 5").await?,
                ["Do you want to withdraw 5 gold?"],
            );
            send_bank(&mut client, generation, npc, 3, "yes").await?;
            // Observe the durable settlement through PostgreSQL and disconnect with the
            // confirmation frames unread on the client transport.
            while entry_count().await? != 2 {
                tokio::task::yield_now().await;
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (ended, result) = tokio::time::timeout(
            Duration::from_secs(15),
            super::fixture::join_two(serving, driving),
        )
        .await?;
        result?;
        assert!(matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)));
        assert_eq!(entry_count().await?, 2);
        assert_eq!(balance(h, 40).await?, 15);
        assert_eq!(coins(h).await?, [(GOLD.into(), 5)]);
        let committed = super::antidup::totals(&h.pool).await?;
        replace().await?;
        let mut current = original;
        current.connection_generation =
            ConnectionGeneration::new(next_generation).map_err(debug)?;
        let command = UseCommand {
            game_session_id: original.game_session_id,
            command_id: 3,
            item_fence: Some(current),
        };
        let intent = NpcTalkIntent {
            npc_actor: npc,
            text: "yes".into(),
        };
        for _ in 0..2 {
            let replay = recover_bank_talk(owner, deps.actor, command, &intent)
                .await
                .ok_or("retained withdrawal")?;
            assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
            assert_eq!(line(&replay), "You have withdrawn 5 gold.");
            assert_eq!(entry_count().await?, 2);
            assert_eq!(super::antidup::totals(&h.pool).await?, committed);
        }
    }
    Ok(())
}

async fn balance(h: &Harness, account: u8) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE((SELECT balance FROM game_account_bank_balances
           WHERE account_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid),0)",
    )
    .bind(id(account).as_slice())
    .bind(id(42).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn coins(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, sum(i.quantity)::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid
           AND i.definition_production_key IN ($2,$3,$4)
         GROUP BY 1 ORDER BY 1",
    )
    .bind(id(41).as_slice())
    .bind(GOLD)
    .bind(PLATINUM)
    .bind(CRYSTAL)
    .fetch_all(&h.pool)
    .await?)
}

async fn bank_exchange(
    client: &mut (impl AsyncRead + AsyncWrite + Unpin),
    generation: u64,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult<Vec<String>> {
    send_bank(client, generation, npc, command_id, text).await?;
    let mut accepted = false;
    let mut reply = None;
    while !accepted || reply.is_none() {
        let frame = read_frame(client).await?;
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
    let reply = reply.ok_or("bank dialogue")?;
    assert_eq!(reply.open.map(|(actor, _)| actor), Some(npc), "{text}");
    Ok(reply.lines)
}

async fn await_snapshot(client: &mut (impl AsyncRead + Unpin)) -> TestResult {
    while decode_wire_envelope(&read_frame(client).await?)
        .map_err(debug)?
        .message_type()
        != MessageType::SnapshotCommit
    {}
    Ok(())
}

async fn send_bank(
    client: &mut (impl AsyncWrite + Unpin),
    generation: u64,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult {
    let payload = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

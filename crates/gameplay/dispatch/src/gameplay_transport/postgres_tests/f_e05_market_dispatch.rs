use super::e2e_mkt_rows::{START_GOLD, WARE, assert_sale, offer_state, seed_gold, seed_stock};
use super::full_world_support::{LOCKER_CELL, world_scenario};
use super::source_boss_handoff_fixtures::with_step_peer;
use super::{
    TestResult,
    fixture::{Harness, debug, id},
};
use crate::durability::guild_chat_fixture::sid;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FreshAdmissionAuthority, SessionContinuity,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::{CommandStatus, market as wire};
use oteryn_session::Session;
use tokio::io::DuplexStream;

const EMPTY: wire::MarketRequest = wire::MarketRequest {
    action: 0,
    definition: 0,
    offer: [0; 16],
    amount: 0,
    price: 0,
    anonymous: false,
    page: 0,
};

fn run_case(name: &'static str, body: fn() -> TestResult) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || body().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "market case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn market(
    client: &mut Session<DuplexStream>,
    request: wire::MarketRequest,
) -> TestResult<wire::MarketReply> {
    let payload = wire::encode_request(request).map_err(debug)?;
    market_payload(client, &payload).await
}

async fn market_payload(
    client: &mut Session<DuplexStream>,
    payload: &[u8],
) -> TestResult<wire::MarketReply> {
    wire::decode_reply(&market_frame(client, payload).await?).map_err(debug)
}

async fn market_frame(client: &mut Session<DuplexStream>, payload: &[u8]) -> TestResult<Vec<u8>> {
    let result = client
        .gated_command(
            wire::CAPABILITY_MARKET_V1,
            wire::COMMAND_TYPE_MARKET,
            payload,
        )
        .await?;
    assert_eq!(result.status, CommandStatus::Accepted);
    Ok(result.payload)
}

async fn premium_for(
    h: &Harness,
    additional: Option<[u8; 16]>,
) -> TestResult<SpellPremiumCoordinator> {
    let (consumer, clock, activation, mut proof) = purchase_fixture::current(id(40));
    if let Some(account) = additional {
        proof.account_id = account;
        consumer.prove_for_test(proof);
    }
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    Ok(SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    ))
}

async fn move_to_locker(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use super::full_world_support::{position, step_west};
    let actor = admitted.runtime_actor.ok_or("Market actor")?;
    while position(owner, actor).await?.x > LOCKER_CELL.x {
        step_west(owner, actor, admitted.game_session_id).await?;
    }
    assert_eq!(position(owner, actor).await?, LOCKER_CELL);
    Ok(())
}

fn select_market(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 63])
            .ok_or("market capabilities")?;
    Ok(())
}

#[test]
fn native_seller_and_buyer_reconcile_offer_history_inbox_and_bank() -> TestResult {
    run_case(
        "native_seller_and_buyer_reconcile_offer_history_inbox_and_bank",
        sale,
    )
}

fn sale() -> TestResult {
    world_scenario!(
        "fe05_native_sale",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let premium = premium_for(&h, None).await?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            select_market(&owner, &mut admitted)?;
            move_to_locker(&mut owner, admitted).await?;
            let buyer = buyer(&h, &deps, &owner, admitted, 90, "Market Buyer").await?;
            seed_stock(&h, 1).await?;
            seed_gold(&h, id(40), id(41), 210).await?;
            seed_gold(&h, sid(90, 2), sid(90, 1), 220).await?;
            let definition = native
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", WARE, "definition-r1")
                .ok_or("market ware")?
                .get();

            with_step_peer(&owner, admitted, async |mut seller| {
                let placed = market(
                    &mut seller,
                    wire::MarketRequest {
                        action: 6,
                        definition,
                        amount: 1,
                        price: 100,
                        ..EMPTY
                    },
                )
                .await?;
                assert_eq!((placed.action, placed.code), (6, 1));
                assert_eq!(offer_state(&h, placed.offer).await?, (1, 1, 1));
                let placed_gold = super::e2e_mkt_rows::gold(&h).await?;
                assert_eq!(placed_gold, (START_GOLD - 20, START_GOLD, 0, 20));

                with_step_peer(&owner, buyer, async |mut buyer| {
                    let book = market(
                        &mut buyer,
                        wire::MarketRequest {
                            action: 2,
                            definition,
                            ..EMPTY
                        },
                    )
                    .await?;
                    let [row] = book.rows.as_slice() else {
                        return Err("expected one posted offer".into());
                    };
                    assert_eq!((row.offer, row.amount, row.price), (placed.offer, 1, 100));
                    let accepted = market(
                        &mut buyer,
                        wire::MarketRequest {
                            action: 8,
                            offer: row.offer,
                            amount: 1,
                            ..EMPTY
                        },
                    )
                    .await?;
                    assert_eq!(
                        (accepted.action, accepted.code, accepted.offer),
                        (8, 1, placed.offer)
                    );
                    assert_history(&mut buyer, placed.offer, definition).await
                })
                .await?;
                assert_history(&mut seller, placed.offer, definition).await?;
                assert_sale(&h, placed.offer, placed_gold).await
            })
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await
        }
    )
}

async fn buyer(
    h: &Harness,
    deps: &super::Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    number: u32,
    name: &str,
) -> TestResult<AdmittedSession> {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    let fence = admitted.item_fence.ok_or("seller fence")?;
    let buyer_fence =
        super::private_channel_peers::active_peer(h, owner, fence, number, id(42), name).await?;
    let buyer_current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(buyer_fence.game_session_id)
        .await?;
    let buyer_actor = {
        let mut runtime = owner.runtime.lock().await;
        let seat = runtime
            .reserve_fresh_session(buyer_fence.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(seat).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, LOCKER_CELL)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                buyer_fence.game_session_id,
                buyer_current.current_character_lease(),
            )
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, buyer_actor, buyer_fence.game_session_id)
        .await;
    owner
        .states
        .command_ingress
        .admit(buyer_fence.game_session_id);
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(buyer_fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
    let mut buyer = AdmittedSession {
        game_session_id: buyer_fence.game_session_id,
        runtime_actor: Some(buyer_actor),
        item_fence: Some(buyer_fence),
        controller: Some(ControllerBinding {
            account_id: sid(number, 2),
            transport: buyer_current.current_transport().ok_or("buyer transport")?,
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    owner.admit_progression_session(&mut buyer).await;
    owner.admit_loop_training(&mut buyer).await;
    let gameplay = owner
        .current_quest_fence(buyer.game_session_id)
        .await
        .map_err(|()| "buyer gameplay fence")?
        .ok_or("buyer gameplay fence unavailable")?;
    assert!(owner.track_restored(
        buyer.game_session_id,
        buyer_actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        gameplay,
    ));
    Ok(buyer)
}

async fn assert_history(
    client: &mut Session<DuplexStream>,
    offer: [u8; 16],
    definition: u32,
) -> TestResult {
    let history = market(client, wire::MarketRequest { action: 4, ..EMPTY }).await?;
    assert_eq!((history.action, history.code), (4, 1));
    let [row] = history.rows.as_slice() else {
        return Err("expected one history row".into());
    };
    assert_eq!(
        (row.offer, row.definition, row.state, row.amount, row.price),
        (offer, definition, 2, 1, 100)
    );
    Ok(())
}

#[test]
fn refusals_return_exact_wire_codes_without_debit_or_inbox_reservation() -> TestResult {
    run_case(
        "refusals_return_exact_wire_codes_without_debit_or_inbox_reservation",
        refusals,
    )
}

fn refusals() -> TestResult {
    world_scenario!(
        "fe05_refusals",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            select_market(&owner, &mut admitted)?;
            move_to_locker(&mut owner, admitted).await?;
            let definition = native
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", WARE, "definition-r1")
                .ok_or("market ware")?
                .get();
            let buy = wire::MarketRequest {
                action: 5,
                definition,
                amount: 1,
                price: 100,
                ..EMPTY
            };
            let premium = premium_for(&h, None).await?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            seed_stock(&h, 1).await?;
            seed_gold(&h, id(40), id(41), 210).await?;
            let buyer = buyer(&h, &deps, &owner, admitted, 90, "Market Buyer").await?;
            with_step_peer(&owner, admitted, async |mut seller| {
                let placed = market(&mut seller, wire::MarketRequest {
                    action: 6, definition, amount: 1, price: 100, ..EMPTY
                }).await?;
                assert_eq!((placed.action, placed.code), (6, 1));
                let accept = wire::MarketRequest {action: 8, offer: placed.offer, amount: 1, ..EMPTY};
                assert_refusal(&h, &mut seller, "same account", &wire::encode_request(accept).map_err(debug)?, (8, 7, placed.offer)).await?;

                with_step_peer(&owner, buyer, async |mut buyer| {
                    let accept_payload = wire::encode_request(accept).map_err(debug)?;
                    let mut stale_price = accept_payload.clone();
                    let price = stale_price.windows(2).position(|bytes| bytes == [0x28, 0])
                        .ok_or("zero accept price")?;
                    stale_price[price + 1] = 99;
                    for (label, action, code, offer, payload) in [
                        ("unknown action", 0, 9, [0; 16], vec![8, 127]),
                        ("premium required", 0, 12, [0; 16], wire::encode_request(buy).map_err(debug)?),
                        ("accept with client price", 0, 9, [0; 16], stale_price),
                        ("stale quantity", 8, 6, placed.offer, wire::encode_request(wire::MarketRequest {amount: 2, ..accept}).map_err(debug)?),
                        ("insufficient funds", 8, 2, placed.offer, accept_payload.clone()),
                    ] {
                        assert_refusal(&h, &mut buyer, label, &payload, (action, code, offer)).await?;
                    }

                    seed_gold(&h, sid(90, 2), sid(90, 1), 220).await?;
                    // Inject only the committed-capacity boundary. A refusal must not
                    // move custody or increment reservations or the Inbox ordinal.
                    sqlx::query("INSERT INTO game_character_inbox_counters(character_id,committed,next_ordinal) VALUES(encode($1,'hex')::uuid,100000,100001) ON CONFLICT(character_id) DO UPDATE SET committed=100000,next_ordinal=100001")
                        .bind(sid(90, 1).as_slice()).execute(&h.pool).await?;
                    assert_refusal(&h, &mut buyer, "Inbox full", &accept_payload, (8, 4, placed.offer)).await?;
                    assert_eq!(offer_state(&h, placed.offer).await?, (1, 1, 1));
                    assert_eq!(super::e2e_mkt_rows::custody(&h, 200).await?, (0, 1, 0, 0));
                    Ok(())
                }).await
            }).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await
        }
    )
}

async fn assert_refusal(
    h: &Harness,
    client: &mut Session<DuplexStream>,
    label: &str,
    payload: &[u8],
    expected: (u8, u8, [u8; 16]),
) -> TestResult {
    let (action, code, offer) = expected;
    let before = wallet(h).await?;
    let reply = market_payload(client, payload).await?;
    assert_eq!(
        reply,
        wire::MarketReply {
            action,
            code,
            offer,
            rows: vec![]
        },
        "{label}"
    );
    assert_eq!(wallet(h).await?, before, "{label}");
    Ok(())
}

async fn wallet(h: &Harness) -> TestResult<String> {
    // A refusal may write a receipt. All value-bearing records must be unchanged.
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_array(
            (SELECT jsonb_agg(to_jsonb(e) ORDER BY entry_id) FROM game_account_bank_entries e),
            (SELECT jsonb_agg(to_jsonb(b) ORDER BY account_id) FROM game_account_bank_balances b),
            (SELECT jsonb_agg(to_jsonb(s) ORDER BY transaction_id) FROM game_market_settlements s),
            (SELECT jsonb_agg(to_jsonb(c) ORDER BY character_id) FROM game_character_inbox_counters c)
        )::text",
    ).fetch_one(&h.pool).await?)
}

#[test]
fn placement_debits_current_fee_floor_rounding_and_cap() -> TestResult {
    run_case(
        "placement_debits_current_fee_floor_rounding_and_cap",
        fee_boundaries,
    )
}

fn fee_boundaries() -> TestResult {
    world_scenario!("fe05_fees", |h,
                                  request,
                                  seal,
                                  authority,
                                  world_id,
                                  native,
                                  world,
                                  cells,
                                  room,
                                  pin,
                                  deps,
                                  actor,
                                  session,
                                  owner,
                                  fence,
                                  admitted| {
        let premium = premium_for(&h, None).await?;
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        select_market(&owner, &mut admitted)?;
        move_to_locker(&mut owner, admitted).await?;
        let definition = native
            .item_index()
            .ok_or("item index")?
            .definition_ref("Item", WARE, "definition-r1")
            .ok_or("market ware")?
            .get();
        seed_stock(&h, 6).await?;
        seed_gold(&h, id(40), id(41), 210).await?;
        // Resize the existing historical fixture deposit before the first command.
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query("UPDATE game_account_bank_operations SET amount=8000000 WHERE operation_occurrence_id=encode($1,'hex')::uuid")
            .bind(id(210).as_slice()).execute(&mut *seed).await?;
        sqlx::query("UPDATE game_account_bank_entries SET amount=8000000,balance_after=8000000 WHERE entry_id=encode($1,'hex')::uuid")
            .bind(id(216).as_slice()).execute(&mut *seed).await?;
        sqlx::query("UPDATE game_account_bank_balances SET balance=8000000 WHERE account_id=encode($1,'hex')::uuid")
            .bind(id(40).as_slice()).execute(&mut *seed).await?;
        seed.commit().await?;
        // Current Tibia terms supersede Crystal src/game/game.cpp:10502–10504.
        // https://www.tibia.com/news/?subtopic=newsarchive&id=8996
        let cases = [
            (1, 20),
            (839, 20),
            (840, 21),
            (1499, 37),
            (99_999_999, 2_499_999),
            (100_000_040, 2_500_000),
        ];
        with_step_peer(&owner, admitted, async |mut client| {
            let mut balance = bank_balance(&h).await?;
            for (price, fee) in cases {
                let reply = market(&mut client, wire::MarketRequest {
                    action: 6, definition, amount: 1, price, ..EMPTY
                }).await?;
                assert_eq!((reply.action, reply.code), (6, 1), "price {price}");
                let recorded: i64 = sqlx::query_scalar(
                    "SELECT fee FROM game_market_settlements WHERE offer_id=encode($1,'hex')::uuid AND kind=1",
                ).bind(reply.offer.as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(recorded, fee, "price {price}");
                balance -= fee;
                assert_eq!(bank_balance(&h).await?, balance, "price {price}");
            }
            Ok(())
        }).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        drop(request);
        h.cleanup().await
    })
}

async fn bank_balance(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn crossing_buy_fills_best_price_then_oldest_offer_at_maker_price() -> TestResult {
    run_case(
        "crossing_buy_fills_best_price_then_oldest_offer_at_maker_price",
        matching,
    )
}

fn matching() -> TestResult {
    world_scenario!(
        "fe05_matching",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let buyer_account = sid(90, 2);
            let premium = premium_for(&h, Some(buyer_account)).await?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            select_market(&owner, &mut admitted)?;
            move_to_locker(&mut owner, admitted).await?;
            let buyer = buyer(&h, &deps, &owner, admitted, 90, "Market Buyer").await?;
            owner.admit_premium(buyer_account, buyer.game_session_id);
            seed_stock(&h, 3).await?;
            seed_gold(&h, id(40), id(41), 210).await?;
            seed_gold(&h, buyer_account, sid(90, 1), 220).await?;
            let definition = native
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", WARE, "definition-r1")
                .ok_or("market ware")?
                .get();

            // Crystal 201189f8 src/game/game.cpp:10569–10573 posts and browses.
            // Oteryn's automatic matcher crosses the book at the maker's price.
            with_step_peer(&owner, admitted, async |mut seller| {
                let mut offers = Vec::new();
                for price in [80, 70, 70] {
                    let placed = market(
                        &mut seller,
                        wire::MarketRequest {
                            action: 6,
                            definition,
                            amount: 1,
                            price,
                            ..EMPTY
                        },
                    )
                    .await?;
                    assert_eq!((placed.action, placed.code), (6, 1));
                    offers.push(placed.offer);
                }
                with_step_peer(&owner, buyer, async |mut buyer| {
                    let buy = wire::MarketRequest {
                        action: 5,
                        definition,
                        amount: 1,
                        price: 85,
                        ..EMPTY
                    };
                    let capture = std::env::var_os("OTERYN_E05_WIRE_CAPTURE_DIR")
                        .map(std::path::PathBuf::from);
                    let placed = if let Some(directory) = &capture {
                        capture_market_reply(&mut buyer, directory, "matched", buy).await?
                    } else {
                        market(&mut buyer, buy).await?
                    };
                    assert_eq!((placed.action, placed.code), (5, 1));
                    assert_eq!(offer_state(&h, offers[0]).await?, (1, 1, 1));
                    assert_eq!(offer_state(&h, offers[1]).await?, (2, 0, 0));
                    assert_eq!(offer_state(&h, offers[2]).await?, (1, 1, 1));
                    assert_eq!(offer_state(&h, placed.offer).await?, (2, 0, 0));
                    assert_eq!(
                        super::e2e_mkt_rows::gold(&h).await?,
                        (START_GOLD - 60 + 70, START_GOLD - 20 - 70, 0, 80)
                    );
                    assert_eq!(super::e2e_mkt_rows::custody(&h, 201).await?, (0, 0, 0, 1));
                    if let Some(directory) = &capture {
                        capture_history_pages(&mut buyer, directory, definition, placed.offer)
                            .await?;
                    }
                    Ok(())
                })
                .await
            })
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await
        }
    )
}

async fn capture_history_pages(
    client: &mut Session<DuplexStream>,
    directory: &std::path::Path,
    definition: u32,
    matched_offer: [u8; 16],
) -> TestResult {
    // A real second page requires at least 33 terminal rows. The crossing buy
    // supplies the oldest row, and these cancellations fill page zero.
    let buy = wire::MarketRequest {
        action: 5,
        definition,
        amount: 1,
        price: 1,
        ..EMPTY
    };
    let mut cancelled_offer = [0; 16];
    for ordinal in 0..32 {
        let placed = market(client, buy).await?;
        assert_eq!((placed.action, placed.code), (5, 1));
        let cancel = wire::MarketRequest {
            action: 7,
            offer: placed.offer,
            ..EMPTY
        };
        if ordinal == 31 {
            cancelled_offer = placed.offer;
            let own = capture_market_reply(
                client,
                directory,
                "own-before",
                wire::MarketRequest { action: 3, ..EMPTY },
            )
            .await?;
            assert_eq!(
                own.rows.iter().map(|row| row.offer).collect::<Vec<_>>(),
                [cancelled_offer]
            );
            let outcome = capture_market_reply(client, directory, "cancel", cancel).await?;
            assert_eq!((outcome.action, outcome.code), (7, 1));
        } else {
            assert_eq!(market(client, cancel).await?.code, 1);
        }
    }
    let own = capture_market_reply(
        client,
        directory,
        "own-after",
        wire::MarketRequest { action: 3, ..EMPTY },
    )
    .await?;
    assert_eq!((own.action, own.code, own.rows.len()), (3, 1, 0));
    let history = wire::MarketRequest { action: 4, ..EMPTY };
    let page_zero = capture_market_reply(client, directory, "history-zero", history).await?;
    let page_one = capture_market_reply(
        client,
        directory,
        "history-one",
        wire::MarketRequest { page: 1, ..history },
    )
    .await?;
    assert_eq!(
        (page_zero.action, page_zero.code, page_zero.rows.len()),
        (4, 1, 32)
    );
    assert_eq!(page_zero.rows[0].offer, cancelled_offer);
    assert_eq!(
        (page_one.action, page_one.code, page_one.rows.len()),
        (4, 1, 1)
    );
    assert_eq!(page_one.rows[0].offer, matched_offer);
    Ok(())
}

async fn capture_market_reply(
    client: &mut Session<DuplexStream>,
    directory: &std::path::Path,
    name: &str,
    request: wire::MarketRequest,
) -> TestResult<wire::MarketReply> {
    let request = wire::encode_request(request).map_err(debug)?;
    let frame = market_frame(client, &request).await?;
    std::fs::write(directory.join(format!("{name}.bin")), &frame)?;
    wire::decode_reply(&frame).map_err(debug)
}

async fn recovery_buyer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<AdmittedSession> {
    use super::{e2e_mkt_wire::Transport, house_transfer_fixtures::RecoverySource};
    use crate::durability::guild_chat_fixture::historical_character;
    use crate::foundation::{CharacterId, GameSessionId};
    use crate::gameplay_transport::{connection::admit_frame, tcp_tls::read_frame};
    use oteryn_protocol_oteryn::{
        ClientBootstrapValue, MessageType, decode_wire_envelope, encode_client_bootstrap,
    };

    const NONCE: u8 = 71;
    let account = sid(90, 2);
    let character = sid(90, 1);
    historical_character(
        &h.pool,
        90,
        crate::domain::CharacterId::from_bytes(character).map_err(debug)?,
        account,
        id(42),
        "First Market Buyer",
    )
    .await?;
    let token = RecoverySource::fresh_token_for(NONCE, account, character)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&character).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "e05-market-recovery",
        supported_capabilities: &[
            4,
            6,
            12,
            18,
            37,
            62,
            63,
            148,
            oteryn_protocol_oteryn::depot_search::CAPABILITY_DEPOT_SEARCH_V1,
            oteryn_protocol_oteryn::atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
        ],
    })
    .map_err(debug)?;
    let session = GameSessionId::decode(&id(NONCE)).map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = admit_frame(
        &mut server,
        &frame,
        owner,
        &Transport {
            session: Some(session),
            nonce: NONCE,
        },
    )
    .await
    .map_err(|end| format!("recovery buyer admission: {end:?}"))?;
    assert!(
        matches!(
            admitted.first_entry,
            crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
                | crate::gameplay_transport::connection::FirstEntryOutcome::Reconciled
        ),
        "recovering buyer first entry: {:?}",
        admitted.first_entry
    );
    assert_eq!(
        decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type(),
        MessageType::ServerAccepted,
    );
    assert_eq!(
        admitted
            .item_fence
            .ok_or("recovery buyer item fence")?
            .character_id
            .as_bytes(),
        &character,
    );
    Ok(admitted)
}

#[test]
fn partial_fills_across_signed_takeover_charge_once_per_receipt() -> TestResult {
    run_case(
        "partial_fills_across_signed_takeover_charge_once_per_receipt",
        partial_fills,
    )
}

fn partial_fills() -> TestResult {
    use super::e2e_mkt_wire::LostMarket;
    use super::house_transfer_fixtures::RecoverySource;

    world_scenario!(
        "fe05_partial_fills",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let recovery = RecoverySource::start(&h).await?;
            owner.evidence = &recovery.evidence;
            let premium = premium_for(&h, None).await?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            select_market(&owner, &mut admitted)?;
            move_to_locker(&mut owner, admitted).await?;
            // Native first entry initializes Prey using the world's reset calendar.
            let calendar_initialized: bool = sqlx::query_scalar(
                "SELECT game_world_reset_initialize(c.world_id,c.server_artifact_digest,$3,
                    c.server_artifact_digest,c.client_artifact_digest,c.frame_binding_digest,
                    'TIBIA_SERVER_SAVE_BERLIN_06',1)
                 FROM game_content_activations c
                 WHERE c.world_id=encode($1,'hex')::uuid
                   AND c.channel_id=encode($2,'hex')::uuid
                   AND c.activation_sequence=1",
            )
            .bind(id(42).as_slice())
            .bind(id(43).as_slice())
            .bind(room.movement_cells().scope().map_revision.as_str())
            .fetch_one(&h.pool)
            .await?;
            assert!(calendar_initialized);
            let first = recovery_buyer(&h, &owner).await?;
            {
                // Position the freshly admitted buyer at the fixture locker through
                // the runtime position owner. Market is the command under test.
                let mut runtime = owner.runtime.lock().await;
                let first_actor = first.runtime_actor.ok_or("recovering buyer actor")?;
                let mut position = runtime.read_actor_position(first_actor).map_err(debug)?;
                let mut movement = runtime.borrow_movement_position();
                for x in (LOCKER_CELL.x..position.position().x).rev() {
                    position = movement
                        .commit_cardinal(
                            position,
                            crate::foundation::MovementLocalPosition { x, ..LOCKER_CELL },
                        )
                        .map_err(debug)?;
                }
                assert_eq!(position.position(), LOCKER_CELL);
            }
            super::maintain_ready(owner.root).await?;
            let second = buyer(&h, &deps, &owner, admitted, 91, "Second Market Buyer").await?;
            seed_stock(&h, 3).await?;
            seed_gold(&h, id(40), id(41), 210).await?;
            seed_gold(&h, sid(90, 2), sid(90, 1), 220).await?;
            seed_gold(&h, sid(91, 2), sid(91, 1), 230).await?;
            let definition = native
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", WARE, "definition-r1")
                .ok_or("market ware")?
                .get();

            let offer = with_step_peer(&owner, admitted, async |mut seller| {
                let placed = market(
                    &mut seller,
                    wire::MarketRequest {
                        action: 6,
                        definition,
                        amount: 3,
                        price: 100,
                        ..EMPTY
                    },
                )
                .await?;
                assert_eq!((placed.action, placed.code), (6, 1));
                Ok(placed.offer)
            })
            .await?;
            let accept = wire::MarketRequest {
                action: 8,
                offer,
                amount: 1,
                ..EMPTY
            };
            let lost = LostMarket::execute(&owner, &h.pool, first, accept, 73).await?;
            lost.assert_receipt_code(&h.pool, 1, offer).await?;
            assert_eq!(offer_state(&h, offer).await?, (1, 2, 2));

            tokio::try_join!(lost.replay_code(&owner, 1, offer, 74), async {
                // Observe takeover through PostgreSQL without taking the gameplay
                // holder used by the recovery verifier. The replay reply can race
                // the second fill only after the replacement owns the generation.
                tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    loop {
                        let generation: i64 = sqlx::query_scalar(
                            "SELECT current_generation::bigint
                                 FROM game_durability_reconnect_sessions
                                 WHERE game_session_id=encode($1,'hex')::uuid",
                        )
                        .bind(first.game_session_id.as_bytes().as_slice())
                        .fetch_one(&h.pool)
                        .await?;
                        if generation == 2 {
                            return Ok::<(), sqlx::Error>(());
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await??;
                with_step_peer(&owner, second, async |mut client| {
                    let filled = market(
                        &mut client,
                        wire::MarketRequest {
                            amount: 2,
                            ..accept
                        },
                    )
                    .await?;
                    assert_eq!((filled.action, filled.code, filled.offer), (8, 1, offer));
                    Ok(())
                })
                .await
            },)?;
            let before_stale = super::e2e_mkt_rows::durable_effects(&h).await?;
            let stale = owner
                .market_command(
                    first,
                    first.continuity.next_command_id + 1,
                    &wire::encode_request(accept).map_err(debug)?,
                )
                .await
                .ok_or("stale generation reply")?;
            let stale = wire::decode_reply(&stale).map_err(debug)?;
            assert_eq!((stale.action, stale.code), (0, 9));
            assert_eq!(
                super::e2e_mkt_rows::durable_effects(&h).await?,
                before_stale
            );

            assert_eq!(offer_state(&h, offer).await?, (2, 0, 0));
            let fills: Vec<(i32, i64, i64)> = sqlx::query_as(
                "SELECT h.amount, e.amount::bigint, count(o.occurrence)
             FROM game_market_history h
             JOIN game_account_bank_entries e ON e.market_transaction_id=h.transaction_id
                 AND e.acting_character_id=h.character_id AND e.market_kind='MARKET_PURCHASE'
             LEFT JOIN game_market_operations o ON o.transaction_id=h.transaction_id AND o.kind=2
             WHERE h.offer_id=encode($1,'hex')::uuid
             GROUP BY h.transaction_id,h.amount,e.amount ORDER BY h.amount",
            )
            .bind(offer.as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(fills, [(1, 100, 1), (2, 200, 1)]);
            let inbox: Vec<i64> = sqlx::query_scalar(
            "SELECT sum(i.quantity)::bigint
             FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id,world_id)
             WHERE i.definition_production_key=$1 GROUP BY l.character_id ORDER BY sum(i.quantity)",
        ).bind(WARE).fetch_all(&h.pool).await?;
            assert_eq!(inbox, [1, 2]);
            let charges: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_bank_entries WHERE market_kind='MARKET_PURCHASE'",
        ).fetch_one(&h.pool).await?;
            assert_eq!(charges, 2);
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await
        }
    )
}

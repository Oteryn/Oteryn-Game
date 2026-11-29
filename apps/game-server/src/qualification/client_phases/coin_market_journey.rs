//! G25's real coin commands against the running Game and Platform owners.
use super::*;
use crate::durability::bank_audit::BANK_DEPOSIT_MAX;
use crate::native_admission_source::coins::{Balance, CoinClient, History, Reply, Request};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{coin_market as market, coin_transfer as gift};
use serde_json::Value;
use sqlx::Connection;

const AMOUNT: u64 = 25;
const NON_TRANSFERABLE: &str = "50";
const PRICE: u64 = 100;
const GOLD: i64 = 124_000_000;
const FLOOR_PRICE: u64 = 20;
const CAP_PRICE: u64 = 4_000_000;
// The floor case is 500 gp gross and the cap case is 100,000,000 gp gross.
const BUY_CASES: [(u64, u64); 4] = [
    (PRICE, 62),
    (FLOOR_PRICE, 20),
    (42, 26),
    (CAP_PRICE, 2_500_000),
];

struct BuyOffer {
    operation: [u8; 16],
    id: String,
    price: u64,
    fee: u64,
    placement_start: String,
    placement_end: String,
    detail: Value,
    frame: Vec<u8>,
}

struct BuyerJourney {
    depot: TilePos,
    offers: Vec<BuyOffer>,
    listing: Value,
    opening_book_frame: Vec<u8>,
    wallet_frame: Vec<u8>,
    gift_frame: Vec<u8>,
    gift_refused_frame: Vec<u8>,
    gift_operation: [u8; 16],
}

pub(super) async fn run(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult<&'static str> {
    if clients.accounts[0] == clients.accounts[1] {
        return Err("G25 public observer must be a different account from the buyer".into());
    }
    // Preserve the buyer journey's original deadline and bound the new observer independently.
    let buyer = verdict::indexed_timeout(Duration::from_secs(120), run_buyer(clients, world))
        .await
        .map_err(|_| "step=coin-market-buyer observed=deadline")??;
    let (listing_frame, offer_terms) =
        verdict::indexed_timeout(Duration::from_secs(30), observe_public(clients, &buyer))
            .await
            .map_err(|_| "step=public-coin-listing observed=deadline")??;
    let captures = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    for (name, frame) in [
        ("g25-opening-book.bin", buyer.opening_book_frame),
        ("g25-wallet.bin", buyer.wallet_frame),
        ("g25-listing.bin", listing_frame),
        ("g25-gift.bin", buyer.gift_frame),
        ("g25-gift-refused.bin", buyer.gift_refused_frame),
    ] {
        std::fs::write(captures.join(name), frame)?;
    }
    std::fs::write(
        captures.join("g25-offers.json"),
        serde_json::to_vec(&offer_terms)?,
    )?;
    for (offer, reply) in buyer.offers.iter().zip([
        "g25-primary-buy.bin",
        "g25-floor-buy.bin",
        "g25-above-floor-buy.bin",
        "g25-cap-buy.bin",
    ]) {
        std::fs::write(captures.join(reply), &offer.frame)?;
    }
    Ok(
        "platform-wallet;public-observer;exact-fees-and-escrow;gift-eligibility-open;gift-quote-durable;gift-confirmed-after-relog;post-logout-wallet-gold-ledger",
    )
}

async fn observe_public(
    clients: &SeamClients<'_>,
    buyer: &BuyerJourney,
) -> TestResult<(Vec<u8>, Vec<Value>)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let owner: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
         AND account_id=$2::text::uuid AND world_id=encode($3,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;

    place_market_observer(&mut database, clients, buyer.depot).await?;
    let mut observer = connect_character(clients, 0xd7, 0).await?;
    if tile(observer.world_spatial().actor_position)? != buyer.depot {
        return Err("step=public-coin-listing observed=observer-not-at-registered-depot".into());
    }
    let (listed, listing_frame) = market_call(&mut observer, market::Request::default()).await?;
    require_ok("public-coin-listing", &listed)?;
    require_book_size(&listed)?;
    let rows = listed["offers"]
        .as_array()
        .ok_or("coin listing missing offers")?;
    let mut offer_terms = Vec::with_capacity(BUY_CASES.len());
    for offer in &buyer.offers {
        let mut matching = rows.iter().filter(|row| row["offer"] == offer.id);
        let row = matching
            .next()
            .ok_or("step=public-coin-listing observed=offer-missing")?;
        if matching.next().is_some()
            || row["side"] != "buy"
            || row["name"] != owner
            || row["amount"] != AMOUNT
            || row["remaining"] != AMOUNT
            || row["price"] != offer.price
            || row["state"] != 1
        {
            return Err("step=public-coin-listing observed=missing-exact-open-buy-offer".into());
        }
        let expiry = require_market_custody(
            &mut database,
            clients,
            &offer.id,
            row,
            (&offer.placement_start, &offer.placement_end),
            i64::try_from(AMOUNT * offer.price)?,
            i64::try_from(offer.fee)?,
        )
        .await?;
        offer_terms.push(serde_json::json!({
            "operation": offer.operation,
            "offer": offer.id,
            "expires": expiry,
        }));
    }
    let (recipient_detail, _) = gift_call(
        &mut observer,
        gift::Request {
            action: 3,
            operation: buyer.gift_operation,
            ..Default::default()
        },
    )
    .await?;
    require_transfer_detail(&recipient_detail, &uuid_text(&buyer.gift_operation))?;
    let (recipient_balance, _) = market_call(
        &mut observer,
        market::Request {
            action: 9,
            ..Default::default()
        },
    )
    .await?;
    require_ok("gift-recipient-relog", &recipient_balance)?;
    if recipient_balance["transferable"] != "25"
        || recipient_balance["non_transferable"] != "0"
        || recipient_balance["reserved"] != "0"
    {
        return Err("step=gift-recipient-relog observed=wrong-wallet-balance".into());
    }
    evidence("G25_CHECK step=gift-recipient-relog status=PASS detail=confirmed transferable=25");
    harness_support::asserted_logout(&mut observer, clients.url).await?;
    drop(observer);
    wait_character_released(clients, 0).await?;
    if listed != buyer.listing {
        return Err("step=public-coin-listing observed=buyer-and-observer-listings-differ".into());
    }
    evidence(
        "G25_CHECK step=market-public-listing status=PASS observer=second-account fees=62,20,26,2500000",
    );
    Ok((listing_frame, offer_terms))
}

async fn run_buyer(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<BuyerJourney> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let recipient: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    wait_character_released(clients, 1).await?;
    let initial_gold = seed_bank_gold(&mut database, clients).await?;
    let mut client = buyer_at_depot_approach(&mut database, clients, world).await?;
    walk_to_depot(&mut client, world).await?;
    let (book, opening_book_frame) = market_call(&mut client, market::Request::default()).await?;
    require_ok("coin-market-opening-book", &book)?;
    if book["offers"] != serde_json::json!([])
        || book.get("next_offer_cursor") != Some(&Value::Null)
    {
        return Err("step=coin-market-opening-book observed=expected-empty-book".into());
    }
    let (balance, balance_frame) = market_call(
        &mut client,
        market::Request {
            action: 9,
            ..Default::default()
        },
    )
    .await?;
    require_ok("platform-wallet-balance", &balance)?;
    if balance["reserved"] != "0" {
        return Err("step=platform-wallet-balance observed=unexpected-reserved-coins".into());
    }
    let mut offers = Vec::with_capacity(BUY_CASES.len());
    let mut expected_gold = initial_gold;
    for (price, fee) in BUY_CASES {
        let offer = place_buy(&mut client, &mut database, price, fee).await?;
        expected_gold = expected_gold
            .checked_sub(AMOUNT * price + fee)
            .ok_or("G25 fixture requires enough gold for all offers")?;
        if expected_gold != full_row_e06::bank_balance(clients, 1).await? {
            return Err("step=read-bank-gold observed=incorrect-buy-escrow-or-fee".into());
        }
        let total = AMOUNT * price;
        evidence(&format!(
            "G25_CHECK step=buy-fee status=PASS total={total} fee={fee}"
        ));
        offers.push(offer);
    }
    verdict::Harness::global().progress("coin-market-buy-committed");

    let original_session = client.join_snapshot().game_session_id;
    let depot = tile(client.world_spatial().actor_position)?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    wait_character_released(clients, 1).await?;
    evidence(
        "G25_CHECK step=gift-eligibility status=OPEN reason=pending-maturity-hold-contract",
    );
    require_coin_classes("platform-wallet-balance", &balance)?;
    evidence(&format!(
        "FIXTURE row=G25 purpose=starting-wallet-coins amount={AMOUNT}"
    ));
    evidence("G25_CHECK step=platform-wallet-balance status=PASS");
    let mut client = connect_world(clients, 0xd6).await?;
    if client.join_snapshot().game_session_id == original_session {
        return Err("step=fresh-session observed=reused-session".into());
    }
    walk_to_depot(&mut client, world).await?;
    let (owner_listing, _) = market_call(&mut client, market::Request::default()).await?;
    require_ok("coin-market-relog", &owner_listing)?;
    require_book_size(&owner_listing)?;
    for offer in &offers {
        let (detail, _) = market_call(
            &mut client,
            market::Request {
                action: 8,
                offer: offer.operation,
                ..Default::default()
            },
        )
        .await?;
        if detail != offer.detail {
            return Err("step=coin-operation-detail observed=changed-after-fresh-admission".into());
        }
    }
    if expected_gold != full_row_e06::bank_balance(clients, 1).await? {
        return Err("step=read-bank-gold observed=changed-after-fresh-admission".into());
    }
    verdict::Harness::global().progress("market-relog");

    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let (connection_generation, lease_generation): (String, String) = sqlx::query_as(
        "SELECT current_generation::text, character_lease_generation::text
         FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid
           AND account_id=$2::text::uuid AND character_id=encode($3,'hex')::uuid
           AND world_id=encode($4,'hex')::uuid AND session_state=2",
    )
    .bind(&session)
    .bind(&clients.accounts[1])
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let request = gift::Request {
        action: 1,
        recipient: recipient.clone(),
        amount: AMOUNT,
        ..Default::default()
    };
    let payload =
        gift::encode(&request).map_err(|error| format!("encode gift review: {error:?}"))?;
    verdict::Harness::global().progress("gift-review");
    let mut wallet = CoinClient::configured()?.ok_or("G25 wallet source must be configured")?;
    let review =
        observe_gift_review(&mut database, clients, &mut client, &mut wallet, &payload).await?;
    require_funded_sender(&review.after)?;
    let refused_payload = gift::encode(&gift::Request {
        amount: 50,
        ..request
    })
    .map_err(|error| format!("encode gift eligibility probe: {error:?}"))?;
    let (refused, gift_refused_frame) = client
        .session_mut()
        .gated_command_with_frame(
            gift::CAPABILITY,
            gift::COMMAND,
            &refused_payload,
            async || Ok(()),
        )
        .await?;
    if decode_reply(gift::COMMAND, &refused)?
        != serde_json::json!({"result": "insufficient_transferable"})
    {
        return Err("step=gift-eligibility observed=wrong-refusal-above-transferable".into());
    }
    if gift_state(&mut database, clients, &mut wallet).await? != review.after {
        return Err("step=gift-eligibility observed=refusal-changed-state".into());
    }
    let reviewed = review.result;
    if reviewed["result"] == "insufficient_transferable" {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "funded-platform-wallet".into(),
            },
            "step=gift-review observed=insufficient_transferable needed=qualifying-sender-funded-through-platform-wallet",
        ));
    }
    require_ok("gift-review", &reviewed)?;
    require_coin_classes("gift-review", &reviewed)?;
    let quote = reviewed["quote"].as_str().ok_or("gift quote id")?;
    let expected_amount = AMOUNT.to_string();
    if reviewed["recipient"] != recipient
        || reviewed["amount"].as_str() != Some(expected_amount.as_str())
        || reviewed["expires_in_seconds"] != 60
    {
        return Err("step=gift-review observed=wrong-quote-terms".into());
    }
    let matches: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_coin_gift_quotes
         WHERE quote_id=$1::uuid AND session_id=$2::uuid
           AND actor=encode($3,'hex')::uuid AND recipient=encode($4,'hex')::uuid
           AND recipient_name=$5 AND amount=$6 AND consumed_by IS NULL
           AND world_id=encode($7,'hex')::uuid AND account_id=$8::uuid AND recipient_account=$9::uuid
           AND connection_generation=$10::text::numeric AND lease_generation=$11::text::numeric
           AND expires_at BETWEEN $12::text::timestamptz + interval '60 seconds'
                              AND $13::text::timestamptz + interval '60 seconds'
           AND expires_at>clock_timestamp())",
    )
    .bind(quote)
    .bind(session)
    .bind(clients.characters[1].as_slice())
    .bind(clients.characters[0].as_slice())
    .bind(&recipient)
    .bind(i64::try_from(AMOUNT)?)
    .bind(clients.world.as_slice())
    .bind(&clients.accounts[1])
    .bind(&clients.accounts[0])
    .bind(connection_generation)
    .bind(lease_generation)
    .bind(review.start)
    .bind(review.end)
    .fetch_one(&mut database)
    .await?;
    if !matches {
        return Err("step=gift-quote-readback observed=missing-exact-durable-quote".into());
    }
    let gift_operation = confirm_gift_and_relog(
        &mut database,
        clients,
        client,
        &mut wallet,
        &review.after,
        &recipient,
        quote,
    )
    .await?;
    Ok(BuyerJourney {
        depot,
        offers,
        listing: owner_listing,
        opening_book_frame,
        wallet_frame: balance_frame,
        gift_frame: review.frame,
        gift_refused_frame,
        gift_operation,
    })
}

async fn place_buy(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
    price: u64,
    fee: u64,
) -> TestResult<BuyOffer> {
    let operation = crate::node::operator_files::uuid_v7()?;
    let id = uuid_text(&operation);
    let placement_start = database_time(database).await?;
    let (detail, frame) = market_call(
        client,
        market::Request {
            action: 4,
            operation,
            amount: AMOUNT,
            price,
            ..Default::default()
        },
    )
    .await?;
    let placement_end = database_time(database).await?;
    require_ok("place-buy-offer", &detail)?;
    if detail["operation"] != id
        || detail["kind"] != "buy"
        || detail["amount"] != AMOUNT
        || detail["price"] != price
        || detail["pending"] != false
    {
        return Err("step=place-buy-offer observed=missing-committed-buy-operation".into());
    }
    Ok(BuyOffer {
        operation,
        id,
        price,
        fee,
        placement_start,
        placement_end,
        detail,
        frame,
    })
}

async fn place_market_observer(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    depot: TilePos,
) -> TestResult {
    wait_character_released(clients, 0).await?;
    // Reuse the persisted map binding of the depot tile reached by the seller.
    // Both actors are offline, so this fixture cannot relocate a live session.
    let rows = sqlx::query(
        "INSERT INTO game_character_last_positions AS old (
            character_id, world_id, tile_x, tile_y, tile_floor, coordinate_frame_digest,
            map_revision_digest, server_artifact_digest, character_lease_generation, write_sequence
         )
         SELECT encode($1,'hex')::uuid, world_id, tile_x, tile_y, tile_floor, coordinate_frame_digest,
            map_revision_digest, server_artifact_digest, 1, 1
         FROM game_character_last_positions
         WHERE character_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid
           AND tile_x=$4 AND tile_y=$5 AND tile_floor=$6
         ON CONFLICT (character_id) DO UPDATE SET
           tile_x=EXCLUDED.tile_x, tile_y=EXCLUDED.tile_y, tile_floor=EXCLUDED.tile_floor,
           coordinate_frame_digest=EXCLUDED.coordinate_frame_digest,
           map_revision_digest=EXCLUDED.map_revision_digest,
           server_artifact_digest=EXCLUDED.server_artifact_digest,
           write_sequence=old.write_sequence+1
         WHERE old.world_id=EXCLUDED.world_id",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(depot.x))
    .bind(i32::from(depot.y))
    .bind(-i16::from(depot.floor))
    .execute(database)
    .await?;
    if rows.rows_affected() != 1 {
        return Err("G25 observer fixture needs the seller's exact saved depot tile".into());
    }
    evidence(&format!(
        "FIXTURE row=G25 purpose=public-observer-depot tile={depot:?}"
    ));
    Ok(())
}

#[derive(PartialEq, Eq)]
struct GiftFunds {
    wallets: Vec<(Balance, History)>,
    gold: Value,
    ledger: Value,
}

#[derive(PartialEq, Eq)]
struct GiftState {
    funds: GiftFunds,
    quotes: Vec<Value>,
}

struct GiftReview {
    result: Value,
    frame: Vec<u8>,
    start: String,
    end: String,
    after: GiftState,
}

async fn observe_gift_review(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    wallet: &mut CoinClient,
    payload: &[u8],
) -> TestResult<GiftReview> {
    let mut gate = database.begin().await?;
    // The production coin owner uses this lock before executing any coin work.
    // Keep it until the command has been sent and the first snapshot is read.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:coin-book:' || $1,0))")
        .bind(uuid_text(&clients.world))
        .execute(&mut *gate)
        .await?;
    let mut before = None;
    let first = &mut before;
    let wallet_owner = &mut *wallet;
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(gift::CAPABILITY, gift::COMMAND, payload, async move || {
            let snapshot = async {
                let state = gift_state(&mut gate, clients, wallet_owner).await?;
                require_funded_sender(&state)?;
                let started = database_time(&mut gate).await?;
                gate.commit().await?;
                Ok::<_, Box<dyn std::error::Error>>((state, started))
            }
            .await;
            *first = Some(snapshot.map_err(|error| std::io::Error::other(error.to_string()))?);
            Ok(())
        })
        .await?;
    let review_end = database_time(database).await?;
    let after = gift_state(database, clients, wallet).await?;
    let (before, review_start) = before.ok_or("gift review did not run the post-send probe")?;
    if before.funds != after.funds || !before.quotes.is_empty() {
        return Err(
            "step=gift-review-readback observed=existing-quote-or-changed-wallet-gold-ledger"
                .into(),
        );
    }
    let result = decode_reply(gift::COMMAND, &reply)?;
    if result["result"] == "ok" {
        let [quote] = after.quotes.as_slice() else {
            return Err("step=gift-review-readback observed=expected-one-quote".into());
        };
        if quote["quote_id"] != result["quote"] {
            return Err("step=gift-review-readback observed=wrong-quote".into());
        }
    } else if before.quotes != after.quotes {
        return Err("step=gift-review-readback observed=refusal-created-quote".into());
    }
    evidence(&format!(
        "G25_CHECK step=gift-review-state status=PASS before=post-send-pre-execution after=post-reply quotes_before=0 quotes_after={}",
        after.quotes.len()
    ));
    Ok(GiftReview {
        result,
        frame,
        start: review_start,
        end: review_end,
        after,
    })
}

fn require_funded_sender(state: &GiftState) -> TestResult {
    let (sender, history) = &state.funds.wallets[1];
    if sender.transferable != "25"
        || sender.non_transferable != NON_TRANSFERABLE
        || sender.reserved != "0"
    {
        return Err(format!(
            "step=gift-review observed=wrong-pre-execution-platform-classes transferable={} non_transferable={} reserved={}",
            sender.transferable, sender.non_transferable, sender.reserved,
        ).into());
    }
    for (class, expected) in [("transferable", 25), ("non_transferable", 50)] {
        let total = history
            .entries
            .iter()
            .filter(|entry| entry.coin_class == class)
            .try_fold(0_i64, |sum, entry| -> TestResult<i64> {
                sum.checked_add(entry.available_delta.parse()?)
                    .ok_or_else(|| "Platform coin history overflow".into())
            })?;
        if total != expected {
            return Err(format!("step=gift-review observed=wrong-platform-ledger class={class} amount={total} expected={expected}").into());
        }
    }
    Ok(())
}

async fn gift_state(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    wallet: &mut CoinClient,
) -> TestResult<GiftState> {
    let mut wallets = Vec::with_capacity(2);
    for account in [&clients.accounts[0], &clients.accounts[1]] {
        let Reply::Balance(balance) = wallet.execute(&Request::Balance(account.clone())).await?
        else {
            return Err("G25 expected an exact Platform wallet balance".into());
        };
        let Reply::History(history) = wallet
            .execute(&Request::History {
                account: account.clone(),
                cursor: String::new(),
            })
            .await?
        else {
            return Err("G25 expected the Platform wallet ledger".into());
        };
        // The owner emits a cursor for every nonempty page, including the final page.
        if history.entries.len() == 25 {
            return Err("G25 fresh fixture requires the complete wallet ledger in one page".into());
        }
        wallets.push((balance, history));
    }
    let (gold, ledger, quotes): (Value, Value, sqlx::types::Json<Vec<Value>>) = sqlx::query_as(
        "SELECT
           (SELECT coalesce(jsonb_agg(b ORDER BY account_id),'[]')
              FROM game_account_bank_balances b
             WHERE world_id=encode($3,'hex')::uuid AND account_id IN ($1::text::uuid,$2::text::uuid)),
           (SELECT coalesce(jsonb_agg(o ORDER BY operation_id),'[]')
              FROM game_coin_operations o
             WHERE world_id=encode($3,'hex')::uuid
               AND (account_id IN ($1::text::uuid,$2::text::uuid)
                 OR seller IN ($1::text::uuid,$2::text::uuid)
                 OR buyer IN ($1::text::uuid,$2::text::uuid))),
           (SELECT coalesce(jsonb_agg(q ORDER BY quote_id),'[]')
              FROM (SELECT * FROM game_coin_gift_quotes
                    WHERE world_id=encode($3,'hex')::uuid
                      AND (account_id IN ($1::text::uuid,$2::text::uuid)
                        OR recipient_account IN ($1::text::uuid,$2::text::uuid))
                    ORDER BY quote_id LIMIT 2) q)",
    )
    .bind(&clients.accounts[0])
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .fetch_one(database)
    .await?;
    Ok(GiftState {
        funds: GiftFunds {
            wallets,
            gold,
            ledger,
        },
        quotes: quotes.0,
    })
}

async fn require_market_custody(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    offer: &str,
    row: &Value,
    placement: (&str, &str),
    escrow: i64,
    fee: i64,
) -> TestResult<i64> {
    let (expiry, stored_escrow, stored_fee): (i64, i64, i64) = sqlx::query_as(
        "SELECT extract(epoch FROM o.expires_at)::bigint, o.held_gold, p.fee
         FROM game_coin_market_offers o JOIN game_coin_operations p ON p.buy_offer=o.offer_id
         WHERE o.offer_id=$1::uuid AND p.operation_id=o.offer_id
           AND o.account_id=$2::text::uuid AND o.character_id=encode($3,'hex')::uuid
           AND o.world_id=encode($4,'hex')::uuid AND o.state=1
           AND p.account_id=o.account_id AND p.actor=o.character_id AND p.world_id=o.world_id
           AND o.created_at BETWEEN $5::text::timestamptz AND $6::text::timestamptz
           AND o.expires_at BETWEEN $5::text::timestamptz + interval '30 days'
                                AND $6::text::timestamptz + interval '30 days'
           AND o.expires_at>clock_timestamp()",
    )
    .bind(offer)
    .bind(&clients.accounts[1])
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(placement.0)
    .bind(placement.1)
    .fetch_one(&mut *database)
    .await?;
    if row["expires"] != expiry || stored_escrow != escrow || stored_fee != fee {
        return Err("step=market-custody observed=wrong-expiry-escrow-or-fee".into());
    }
    let gold_events: Vec<(bool, i64, i64, i64)> = sqlx::query_as(
        "SELECT account_id=$2::text::uuid AND world_id=encode($3,'hex')::uuid,
                bank_delta, escrow_delta, burn
         FROM game_coin_gold_events WHERE operation_id=$1::uuid ORDER BY burn LIMIT 3",
    )
    .bind(offer)
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .fetch_all(database)
    .await?;
    if gold_events != [(true, -escrow, escrow, 0), (true, -fee, 0, fee)] {
        return Err("step=market-fee-allocation observed=wrong-escrow-or-burn-events".into());
    }
    Ok(expiry)
}

async fn database_time(database: &mut sqlx::PgConnection) -> TestResult<String> {
    Ok(sqlx::query_scalar("SELECT clock_timestamp()::text")
        .fetch_one(database)
        .await?)
}

fn require_coin_classes(step: &str, reply: &Value) -> TestResult {
    if reply["transferable"] != "25" || reply["non_transferable"] != NON_TRANSFERABLE {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "mixed-platform-wallet".into(),
            },
            format!(
                "step={step} observed=wrong-coin-classes expected_transferable=25 expected_non_transferable={NON_TRANSFERABLE} transferable={} non_transferable={}",
                reply["transferable"], reply["non_transferable"],
            ),
        ));
    }
    Ok(())
}

fn require_book_size(listing: &Value) -> TestResult {
    if listing["offers"].as_array().map(Vec::len) != Some(BUY_CASES.len())
        || listing.get("next_offer_cursor") != Some(&Value::Null)
    {
        return Err("step=coin-market-listing observed=expected-exactly-four-offers".into());
    }
    Ok(())
}

async fn buyer_at_depot_approach(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult<DevClientSession> {
    const APPROACH_STEPS: usize = 32;
    let mut client = connect_world(clients, 0xd5).await?;
    let origin = tile(client.world_spatial().actor_position)?;
    let path = route(world, origin, |at| near_locker(world, at))
        .ok_or("step=depot observed=no-reachable-authored-locker")?;
    if path.len() <= APPROACH_STEPS {
        return Ok(client);
    }
    // The long route uses most of the buyer deadline on sequential movement.
    // Stage at an authored tile and execute the final approach over the live wire.
    let start = path[..path.len() - APPROACH_STEPS]
        .iter()
        .try_fold(origin, |at, &direction| {
            destination(world, at, direction).ok_or("step=depot observed=invalid-authored-approach")
        })?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    wait_character_released(clients, 1).await?;
    let rows = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid
           AND tile_x=$6 AND tile_y=$7 AND tile_floor=$8",
    )
    .bind(i32::from(start.x))
    .bind(i32::from(start.y))
    .bind(-i16::from(start.floor))
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(origin.x))
    .bind(i32::from(origin.y))
    .bind(-i16::from(origin.floor))
    .execute(database)
    .await?;
    if rows.rows_affected() != 1 {
        return Err("step=depot observed=buyer-approach-fixture-missing-saved-origin".into());
    }
    let client = connect_world(clients, 0xd8).await?;
    if tile(client.world_spatial().actor_position)? != start || near_locker(world, start) {
        return Err("step=depot observed=buyer-approach-fixture-not-admitted".into());
    }
    evidence(&format!(
        "FIXTURE row=G25 purpose=buyer-depot-origin tile={origin:?}"
    ));
    evidence(&format!(
        "FIXTURE row=G25 purpose=buyer-depot-approach tile={start:?}"
    ));
    evidence(&format!(
        "G25_CHECK step=depot-approach original_steps={} planned_steps={APPROACH_STEPS}",
        path.len(),
    ));
    Ok(client)
}

async fn walk_to_depot(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("step=depot observed=no-reachable-authored-locker")?;
    let started = std::time::Instant::now();
    evidence(&format!(
        "G25_CHECK step=depot-walk action=start planned_steps={}",
        path.len()
    ));
    walk_route(
        client,
        &path,
        |at, direction| destination(world, at, direction),
        Some(Duration::from_secs(5)),
        None,
        WalkRefusals::G25Depot(world),
    )
    .await?;
    evidence(&format!(
        "G25_CHECK step=depot-walk status=PASS elapsed_ms={} planned_steps={}",
        started.elapsed().as_millis(),
        path.len()
    ));
    Ok(())
}

async fn market_call(
    client: &mut DevClientSession,
    request: market::Request,
) -> TestResult<(Value, Vec<u8>)> {
    let payload =
        market::encode(&request).map_err(|error| format!("encode coin market: {error:?}"))?;
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(market::CAPABILITY, market::COMMAND, &payload, async || {
            Ok(())
        })
        .await?;
    Ok((decode_reply(market::COMMAND, &reply)?, frame))
}

async fn gift_call(
    client: &mut DevClientSession,
    request: gift::Request,
) -> TestResult<(Value, Vec<u8>)> {
    let payload = gift::encode(&request).map_err(|error| format!("encode gift: {error:?}"))?;
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(gift::CAPABILITY, gift::COMMAND, &payload, async || Ok(()))
        .await?;
    Ok((decode_reply(gift::COMMAND, &reply)?, frame))
}

fn require_transfer_detail(detail: &Value, operation: &str) -> TestResult {
    require_ok("gift-transfer-detail", detail)?;
    let receipt = &detail["receipt"]["receipt"];
    let amount = AMOUNT.to_string();
    if detail["operation"] != operation
        || detail["kind"] != "transfer"
        || detail["amount"] != AMOUNT
        || detail["pending"] != false
        || receipt["operation_id"] != operation
        || receipt["kind"] != "transfer"
        || receipt["amount"].as_str() != Some(amount.as_str())
    {
        return Err("step=gift-transfer-detail observed=unconfirmed-or-wrong-receipt".into());
    }
    Ok(())
}

async fn confirm_gift_and_relog(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    mut client: DevClientSession,
    wallet: &mut CoinClient,
    reviewed: &GiftState,
    recipient: &str,
    quote: &str,
) -> TestResult<[u8; 16]> {
    let quote_id = crate::node::uuid_bytes(quote).ok_or("invalid gift quote UUID")?;
    let operation = crate::node::operator_files::uuid_v7()?;
    let operation_id = uuid_text(&operation);
    let (detail, _) = gift_call(
        &mut client,
        gift::Request {
            action: 2,
            recipient: recipient.into(),
            amount: AMOUNT,
            quote: quote_id,
            operation,
        },
    )
    .await?;
    require_transfer_detail(&detail, &operation_id)?;
    let after = gift_state(database, clients, wallet).await?;
    require_transfer_state(clients, reviewed, &after, &operation_id)?;

    let original_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    wait_character_released(clients, 1).await?;
    if gift_state(database, clients, wallet).await? != after {
        return Err("step=gift-post-logout observed=changed-wallet-gold-ledger-or-quotes".into());
    }
    let mut sender = connect_world(clients, 0xd9).await?;
    if sender.join_snapshot().game_session_id == original_session {
        return Err("step=gift-sender-relog observed=reused-session".into());
    }
    let (relogged, _) = gift_call(
        &mut sender,
        gift::Request {
            action: 3,
            operation,
            ..Default::default()
        },
    )
    .await?;
    let (balance, _) = market_call(
        &mut sender,
        market::Request {
            action: 9,
            ..Default::default()
        },
    )
    .await?;
    require_ok("gift-sender-relog", &balance)?;
    if relogged != detail
        || balance["transferable"] != "0"
        || balance["non_transferable"] != NON_TRANSFERABLE
        || balance["reserved"] != "0"
        || gift_state(database, clients, wallet).await? != after
    {
        return Err(
            "step=gift-sender-relog observed=changed-transfer-detail-or-wallet-gold-ledger-quotes"
                .into(),
        );
    }
    harness_support::asserted_logout(&mut sender, clients.url).await?;
    drop(sender);
    wait_character_released(clients, 1).await?;
    evidence(
        "G25_CHECK step=gift-post-logout status=PASS wallet=unchanged gold=unchanged ledger=unchanged quotes=1",
    );
    evidence(
        "G25_CHECK step=gift-sender-relog status=PASS detail=confirmed transferable=0 non_transferable=50",
    );
    Ok(operation)
}

fn require_transfer_state(
    clients: &SeamClients<'_>,
    before: &GiftState,
    after: &GiftState,
    operation: &str,
) -> TestResult {
    let [quote_before] = before.quotes.as_slice() else {
        return Err("step=gift-confirm observed=expected-one-reviewed-quote".into());
    };
    let mut quote_consumed = quote_before.clone();
    quote_consumed["consumed_by"] = operation.into();
    let mut ledger = after
        .funds
        .ledger
        .as_array()
        .ok_or("missing Game coin ledger")?
        .clone();
    let index = ledger
        .iter()
        .position(|entry| entry["operation_id"] == operation)
        .ok_or("step=gift-confirm observed=missing-game-transfer-operation")?;
    let transfer = ledger.remove(index);
    if after.quotes != [quote_consumed]
        || after.funds.gold != before.funds.gold
        || Value::Array(ledger) != before.funds.ledger
        || transfer["kind"] != "transfer"
        || transfer["amount"] != AMOUNT
        || transfer["phase"] != 1
        || transfer["seller"] != clients.accounts[1]
        || transfer["buyer"] != clients.accounts[0]
    {
        return Err("step=gift-confirm observed=wrong-game-quote-operation-or-gold".into());
    }
    for (account, counterparty, starting, ending, delta, locked) in [
        (0, 1, "0", "25", "25", "0"),
        (1, 0, "25", "0", "-25", NON_TRANSFERABLE),
    ] {
        let (initial, old) = &before.funds.wallets[account];
        let (actual, history) = &after.funds.wallets[account];
        let mut expected = initial.clone();
        expected.transferable = ending.into();
        let mut entries = history
            .entries
            .iter()
            .filter(|entry| entry.operation_id == operation);
        let entry = entries
            .next()
            .ok_or("step=gift-confirm observed=missing-platform-transfer")?;
        if initial.transferable != starting
            || initial.non_transferable != locked
            || initial.reserved != "0"
            || actual != &expected
            || entries.next().is_some()
            || entry.kind != "transfer"
            || entry.coin_class != "transferable"
            || entry.available_delta != delta
            || entry.reserved_delta != "0"
            || entry.counterparty_account_id.as_deref()
                != Some(clients.accounts[counterparty].as_str())
            || history
                .entries
                .iter()
                .filter(|entry| entry.operation_id != operation)
                .ne(&old.entries)
        {
            return Err(format!(
                "step=gift-confirm observed=wrong-platform-wallet-or-ledger party={account}"
            )
            .into());
        }
    }
    Ok(())
}

fn decode_reply(
    command: u32,
    reply: &oteryn_dev_client::native_session::GatedCommandResult,
) -> TestResult<Value> {
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=command-{command} observed={:?}", reply.status).into());
    }
    let json = market::decode_reply(&reply.payload)
        .map_err(|error| format!("decode command {command}: {error:?}"))?;
    Ok(serde_json::from_str(&json)?)
}

fn require_ok(step: &str, reply: &Value) -> TestResult {
    if reply["result"] != "ok" {
        return Err(format!("step={step} observed={}", reply["result"]).into());
    }
    Ok(())
}

async fn seed_bank_gold(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult<u64> {
    let balance = i64::try_from(full_row_e06::bank_balance(clients, 1).await?)?;
    if balance != 0 {
        return Err(
            format!("step=gold-fixture observed=nonzero-starting-gold amount={balance}").into(),
        );
    }
    let amount = GOLD - balance;
    let mut tx = database.begin().await?;
    // Only the starting Game bank gold is a fixture. The buy order and all later entries
    // come from the real market owner.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let deposit_limit = i64::try_from(BANK_DEPOSIT_MAX)?;
    let mut running_balance = balance;
    while running_balance < GOLD {
        let deposit = (GOLD - running_balance).min(deposit_limit);
        seed_bank_deposit(&mut tx, clients, running_balance, deposit).await?;
        running_balance += deposit;
    }
    tx.commit().await?;
    evidence(&format!(
        "FIXTURE row=G25 purpose=starting-bank-gold amount={amount}"
    ));
    Ok(u64::try_from(GOLD)?)
}

async fn seed_bank_deposit(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    balance: i64,
    amount: i64,
) -> TestResult {
    let result = sqlx::query(
        "WITH deposit AS (
           INSERT INTO game_account_bank_operations(
             operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,
             account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,
             envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,
             backpack_item_instance_id)
           VALUES (uuidv7(),uuidv7(),uuidv7(),1,sha256('g25-gold'),encode($1,'hex')::uuid,$2::uuid,
                   encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,$5,0,1,sha256('g25-gold'),0,
                   uuidv7(),uuidv7(),uuidv7())
           RETURNING transaction_id,acting_character_id,account_id,world_id,amount
         ), entry AS (
           INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,
                                                balance_before,balance_after,acting_character_id,previous_entry_id)
           SELECT uuidv7(),transaction_id,d.account_id,d.world_id,1,amount,$6,$6+amount,
                  acting_character_id,b.last_entry_id
           FROM deposit d LEFT JOIN game_account_bank_balances b USING (account_id,world_id)
           WHERE coalesce(b.balance,0)=$6
           RETURNING entry_id,account_id,world_id,balance_after
         )
         INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
         SELECT account_id,world_id,balance_after,entry_id FROM entry
         ON CONFLICT (account_id,world_id) DO UPDATE
         SET balance=EXCLUDED.balance,last_entry_id=EXCLUDED.last_entry_id
         WHERE game_account_bank_balances.balance=$6",
    )
    .bind(clients.characters[1].as_slice())
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(amount)
    .bind(balance)
    .execute(database)
    .await?;
    if result.rows_affected() != 1 {
        return Err("step=gold-fixture observed=bank-balance-changed".into());
    }
    Ok(())
}

//! Observe the scheduled transition from a fresh offer through relog.
use super::*;
use crate::node::market_scheduler::POLL_INTERVAL;
use oteryn_gameplay_economy::market::{LIFETIME_US, placement_fee};
use oteryn_protocol_oteryn::atelier::resources;
use sqlx::PgConnection;

const OPEN: i16 = 1;
const EXPIRED: i16 = 4;
const BUY: u8 = 1;
// iomarket.cpp (Crystal 201189f8): expiry credits the remaining buy amount
// times the piece price. The server burns the placement fee at placement.
const AMOUNT: u32 = 1;
const PRICE: u64 = 7;
const DISPATCH_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct OfferState {
    state: i16,
    escrow_gold: i64,
    held_credit_gold: i64,
    created_at_us: i64,
    expires_at_us: i64,
    ended_at_us: Option<i64>,
}

async fn offer_state(db: &mut PgConnection, offer: &[u8; 16]) -> TestResult<OfferState> {
    Ok(sqlx::query_as(
        "SELECT state, escrow_gold::bigint, held_credit_gold::bigint,
                created_at_us, expires_at_us, ended_at_us
           FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
    )
    .bind(offer.as_slice())
    .fetch_one(db)
    .await?)
}

async fn expire_offline(
    db: &mut PgConnection,
    offer: &[u8; 16],
    open: &OfferState,
    escrow: i64,
) -> TestResult {
    // Shift only the market clock in the disposable database. The full native
    // lifetime remains in the offer row. No client command can sweep the book
    // during the observation window.
    let budget = POLL_INTERVAL + DISPATCH_GRACE;
    let advanced_at: i64 = sqlx::query_scalar(
        "UPDATE qualification_market_clock.offset SET offset_us=offset_us+$1 WHERE singleton
         RETURNING floor(extract(epoch FROM pg_catalog.clock_timestamp())*1000000)::bigint + offset_us",
    )
    .bind(LIFETIME_US)
    .fetch_one(&mut *db)
    .await?;
    if advanced_at < open.expires_at_us {
        return Err("E06 step 7: disposable market clock did not reach the due time".into());
    }
    let latest = advanced_at + i64::try_from(budget.as_micros())?;
    let deadline = tokio::time::Instant::now() + budget;
    verdict::Harness::global().bounded_wait(deadline, "scheduled-market-expiry");
    let ended = tokio::time::timeout_at(deadline, async {
        let mut poll = tokio::time::interval(Duration::from_millis(250));
        loop {
            poll.tick().await;
            let state = offer_state(db, offer).await?;
            if &state != open {
                break Ok::<_, Box<dyn std::error::Error>>(state);
            }
        }
    })
    .await
    .map_err(|error| {
        verdict::context(
            "E06 step 7: scheduler did not expire the offer within one pass".into(),
            error,
        )
    })??;
    if ended.state != EXPIRED
        || ended.escrow_gold != 0
        || ended.held_credit_gold != 0
        || (ended.created_at_us, ended.expires_at_us) != (open.created_at_us, open.expires_at_us)
        || !ended
            .ended_at_us
            .is_some_and(|at| (open.expires_at_us..=latest).contains(&at))
    {
        return Err(format!(
            "E06 step 7: expected expired offer and cleared escrow, observed {ended:?}"
        )
        .into());
    }
    let refunds: Vec<(i16, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT s.kind, s.escrow_delta, s.occurred_at_us, b.amount
           FROM game_market_settlements s
           LEFT JOIN game_account_bank_entries b ON b.market_transaction_id=s.transaction_id
            AND b.market_kind='MARKET_ESCROW_RETURN' AND b.account_id=s.account_id AND b.world_id=s.world_id
          WHERE s.offer_id=encode($1,'hex')::uuid AND s.kind<>1 LIMIT 2",
    )
    .bind(offer.as_slice())
    .fetch_all(db)
    .await?;
    let ended_at = ended
        .ended_at_us
        .ok_or("E06 step 7: missing settlement time")?;
    if refunds != [(EXPIRED, -escrow, ended_at, Some(escrow))] {
        return Err(
            format!("E06 step 7: expected one full expiry refund, observed {refunds:?}").into(),
        );
    }
    evidence(&format!(
        "E06_CHECK step=7 status=PASS due_us={} ended_us={ended_at} advanced_us={advanced_at} refund={escrow}",
        open.expires_at_us
    ));
    Ok(())
}

pub(super) async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    definition: u32,
) -> TestResult {
    let mut client = connect_character(clients, 0xe8, 1).await?;
    let original_session = client.join_snapshot().game_session_id;
    character_prep::grant_premium(&client).await?;
    at_market(&mut client, world).await?;
    let before = bank_balance(clients, 1).await?;
    let fee = placement_fee(AMOUNT, PRICE).map_err(|error| format!("market fee: {error:?}"))?;
    let escrow = u64::from(AMOUNT) * PRICE;
    let reserved = before
        .checked_sub(escrow + fee)
        .ok_or("E06 expiry buy lacks gold")?;
    let refunded = before.checked_sub(fee).ok_or("E06 expiry buy lacks fee")?;
    let buy = MarketRequest {
        amount: AMOUNT,
        price: PRICE,
        ..request(5, definition, [0; 16], 0)
    };
    let mut db = PgConnection::connect(clients.url).await?;
    let placement_started_at: i64 = sqlx::query_scalar("SELECT public.game_market_now_us()")
        .fetch_one(&mut db)
        .await?;
    let created = command(&mut client, buy).await?;
    if created.action != 5 || created.code != 1 || created.offer == [0; 16] {
        return Err(format!("E06 step 7: scheduled offer creation observed {created:?}").into());
    }
    let offer = created.offer;
    let own = command(&mut client, request(3, 0, [0; 16], 0)).await?;
    if own.action != 3
        || own.code != 1
        || !own.rows.iter().any(|row| {
            row.offer == offer
                && row.definition == definition
                && row.side == BUY
                && row.state == 1
                && row.amount == AMOUNT
                && row.price == PRICE
        })
        || bank_balance(clients, 1).await? != reserved
        || wire_bank_gold(&mut client).await? != reserved
    {
        return Err(format!("E06 step 7: offer or reserve missing before expiry {own:?}").into());
    }
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("E06 step 7: logout before scheduled expiry refused".into());
    }
    drop(client);
    let terminal: bool = sqlx::query_scalar(
        "SELECT session_state=3 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(original_session.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    if !terminal {
        return Err("E06 step 7: logout did not durably retire the buyer before expiry".into());
    }

    let open = offer_state(&mut db, &offer).await?;
    let now: i64 = sqlx::query_scalar("SELECT public.game_market_now_us()")
        .fetch_one(&mut db)
        .await?;
    let escrow = i64::try_from(escrow)?;
    if open.state != OPEN
        || open.escrow_gold != escrow
        || open.held_credit_gold != 0
        || open.ended_at_us.is_some()
        || open.created_at_us < placement_started_at
        || open.created_at_us.checked_add(LIFETIME_US) != Some(open.expires_at_us)
        || !(open.created_at_us..open.expires_at_us).contains(&now)
        || bank_balance(clients, 1).await? != reserved
    {
        return Err(format!(
            "E06 step 7: expected open offer with native lifetime, observed {open:?}"
        )
        .into());
    }
    evidence("E06_CHECK step=7.before status=PASS open-offer-and-reserved-bank-gold");
    expire_offline(&mut db, &offer, &open, escrow).await?;
    if bank_balance(clients, 1).await? != refunded {
        return Err("E06 step 7: settled bank did not receive the escrow".into());
    }

    let mut fresh = connect_character(clients, 0xe9, 1).await?;
    if fresh.join_snapshot().game_session_id == original_session {
        return Err("E06 step 8: refund readback reused the original session".into());
    }
    at_market(&mut fresh, world).await?;
    let own = command(&mut fresh, request(3, 0, [0; 16], 0)).await?;
    let history = command(&mut fresh, request(4, 0, [0; 16], 0)).await?;
    if own.action != 3
        || own.code != 1
        || history.action != 4
        || history.code != 1
        || own.rows.iter().any(|row| row.offer == offer)
        || !history.rows.iter().any(|row| {
            row.offer == offer
                && row.definition == definition
                && row.side == BUY
                && row.state == 2
                && row.amount == AMOUNT
                && row.price == PRICE
        })
        || bank_balance(clients, 1).await? != refunded
    {
        return Err(format!("E06 step 8: expired offer or refund missing after relog own={own:?} history={history:?}").into());
    }

    let visible_balance = wire_bank_gold(&mut fresh).await?;
    if visible_balance != refunded {
        return Err(format!(
            "E06 step 8: expected refund balance={refunded}, observed {visible_balance}"
        )
        .into());
    }
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("E06 step 8: final logout refused".into());
    }
    evidence("E06_CHECK step=8 status=PASS durable-expiry-history-and-bank-balance-after-relog");
    Ok(())
}

async fn wire_bank_gold(client: &mut DevClientSession) -> TestResult<u64> {
    let reply = client
        .session_mut()
        .gated_command(
            resources::CAPABILITY_ATELIER_RESOURCES_V1,
            resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            &resources::encode_query(),
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("E06 bank resource query observed {:?}", reply.status).into());
    }
    Ok(resources::decode_reply(&reply.payload)
        .map_err(|error| format!("E06 bank resource decode: {error:?}"))?
        .bank_gold)
}

// Gold is an allowed starting fixture. Seed the opening Bank deposit chain
// before the first placement. Every debit and return after it is native.
pub(super) async fn seed_gold(clients: &SeamClients<'_>) -> TestResult {
    let short = 10_000_u64.saturating_sub(bank_balance(clients, 1).await?);
    if short == 0 {
        return Ok(());
    }
    deposit_gold(clients, 1, "E06", i64::try_from(short)?).await
}

/// Append one opening deposit to the bank chain of character `index`.
pub(super) async fn deposit_gold(
    clients: &SeamClients<'_>,
    index: usize,
    row: &str,
    amount: i64,
) -> TestResult {
    let mut db = PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    let disposable: bool = sqlx::query_scalar(
        "SELECT session_user='oteryn_node_boot_admin'
                AND (current_database()='oteryn_node_boot_pvp'
                     OR (current_database()='oteryn_node_boot'
                         AND to_regclass('qualification_market_clock.offset') IS NOT NULL))",
    )
    .fetch_one(&mut *tx)
    .await?;
    if !disposable {
        return Err(
            format!("{row} needs the disposable World database for opening bank gold").into(),
        );
    }
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH prior AS (
           SELECT balance, last_entry_id FROM game_account_bank_balances
            WHERE account_id=$2::uuid AND world_id=encode($3,'hex')::uuid FOR UPDATE
         ), deposit AS (
           INSERT INTO game_account_bank_operations
             (operation_occurrence_id, transaction_id, event_id, kind, request_binding,
              acting_character_id, account_id, world_id, channel_id, runtime_scope_ownership_generation,
              amount, outcome, occurred_at, envelope_sha256, committed_at,
              planned_platinum_item_instance_id, planned_gold_item_instance_id, backpack_item_instance_id)
           VALUES(uuidv7(), uuidv7(), uuidv7(), 1, sha256(convert_to($6,'UTF8')),
                  encode($1,'hex')::uuid, $2::uuid, encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5::text::numeric,
                  $7, 0, 1, sha256(convert_to($6,'UTF8')), 0, uuidv7(), uuidv7(), uuidv7())
           RETURNING transaction_id, account_id, world_id, acting_character_id, amount
         ), entry AS (
           INSERT INTO game_account_bank_entries
             (entry_id, transaction_id, account_id, world_id, kind, amount, balance_before, balance_after, previous_entry_id, acting_character_id)
           SELECT uuidv7(), transaction_id, account_id, world_id, 1, amount,
                  coalesce((SELECT balance FROM prior),0),
                  coalesce((SELECT balance FROM prior),0)+amount,
                  (SELECT last_entry_id FROM prior), acting_character_id
             FROM deposit RETURNING entry_id, account_id, world_id, balance_after
         )
         INSERT INTO game_account_bank_balances(account_id, world_id, balance, last_entry_id)
          SELECT account_id, world_id, balance_after, entry_id FROM entry
         ON CONFLICT (account_id, world_id)
          DO UPDATE SET balance=EXCLUDED.balance, last_entry_id=EXCLUDED.last_entry_id",
    )
    .bind(clients.characters[index].as_slice())
    .bind(&clients.accounts[index])
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(clients.scope_generation.to_string())
    .bind(format!("{row} opening bank gold"))
    .bind(amount)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

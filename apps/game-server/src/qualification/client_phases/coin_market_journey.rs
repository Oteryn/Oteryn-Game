//! G25's real coin commands against the running Game and Platform owners.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{coin_market as market, coin_transfer as gift};
use serde_json::Value;
use sqlx::Connection;

const AMOUNT: u64 = 25;
const PRICE: u64 = 100;
const GOLD: i64 = 10_000;

pub(super) async fn run(clients: &SeamClients<'_>) -> TestResult<&'static str> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let recipient: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;

    wait_character_released(clients, 1).await?;
    let initial_gold = seed_bank_gold(&mut database, clients).await?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;

    let mut client = connect_world(clients, 0xd5).await?;
    walk_to_depot(&mut client, world).await?;
    let balance = market_call(
        &mut client,
        market::Request {
            action: 9,
            ..Default::default()
        },
    )
    .await?;
    require_ok("platform-wallet-balance", &balance)?;
    for field in ["transferable", "non_transferable", "reserved"] {
        balance[field]
            .as_str()
            .ok_or("missing Platform wallet amount")?
            .parse::<u64>()?;
    }
    evidence("G25_CHECK step=platform-wallet-balance status=PASS");

    let operation = crate::node::operator_files::uuid_v7()?;
    let offer = uuid_text(&operation);
    let created = market_call(
        &mut client,
        market::Request {
            action: 4,
            operation,
            amount: AMOUNT,
            price: PRICE,
            ..Default::default()
        },
    )
    .await?;
    require_ok("place-buy-offer", &created)?;
    if created["operation"] != offer
        || created["kind"] != "buy"
        || created["amount"] != AMOUNT
        || created["price"] != PRICE
        || created["pending"] != false
    {
        return Err("step=place-buy-offer observed=missing-committed-buy-operation".into());
    }
    verdict::Harness::global().progress("coin-market-buy-committed");

    let original_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xd6).await?;
    if client.join_snapshot().game_session_id == original_session {
        return Err("step=fresh-session observed=reused-session".into());
    }
    walk_to_depot(&mut client, world).await?;
    let listed = market_call(&mut client, market::Request::default()).await?;
    require_ok("public-coin-listing", &listed)?;
    let rows = listed["offers"]
        .as_array()
        .ok_or("coin listing missing offers")?;
    let mut matching = rows.iter().filter(|row| row["offer"] == offer);
    let row = matching
        .next()
        .ok_or("step=public-coin-listing observed=offer-missing")?;
    if matching.next().is_some()
        || row["side"] != "buy"
        || row["amount"] != AMOUNT
        || row["remaining"] != AMOUNT
        || row["price"] != PRICE
        || row["state"] != 1
    {
        return Err("step=public-coin-listing observed=missing-exact-open-buy-offer".into());
    }
    let detail = market_call(
        &mut client,
        market::Request {
            action: 8,
            offer: operation,
            ..Default::default()
        },
    )
    .await?;
    if detail != created {
        return Err("step=coin-operation-detail observed=changed-after-fresh-admission".into());
    }
    let total = AMOUNT * PRICE;
    let fee = (total / 50).clamp(20, 1_000_000);
    if initial_gold.checked_sub(total + fee) != Some(full_row_e06::bank_balance(clients, 1).await?)
    {
        return Err("step=read-bank-gold observed=incorrect-buy-escrow-or-fee".into());
    }
    evidence(
        "G25_CHECK step=market-relog status=PASS evidence=exact-open-buy-offer-and-gold-debit",
    );
    verdict::Harness::global().progress("market-relog");

    let request = gift::Request {
        action: 1,
        recipient: recipient.clone(),
        amount: AMOUNT,
        ..Default::default()
    };
    let payload =
        gift::encode(&request).map_err(|error| format!("encode gift review: {error:?}"))?;
    verdict::Harness::global().progress("gift-review");
    let reviewed = call(&mut client, gift::CAPABILITY, gift::COMMAND, &payload).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    logout(&mut client).await?;
    drop(client);
    wait_character_released(clients, 1).await?;
    if reviewed["result"] == "insufficient_transferable" {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "funded-platform-wallet".into(),
            },
            "step=gift-review observed=insufficient_transferable needed=qualifying-sender-funded-through-platform-wallet",
        ));
    }
    require_ok("gift-review", &reviewed)?;
    let quote = reviewed["quote"].as_str().ok_or("gift quote id")?;
    let expected_amount = AMOUNT.to_string();
    if reviewed["recipient"] != recipient
        || reviewed["amount"].as_str() != Some(expected_amount.as_str())
    {
        return Err("step=gift-review observed=wrong-quote-terms".into());
    }
    let matches: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_coin_gift_quotes
         WHERE quote_id=$1::uuid AND session_id=$2::uuid
           AND actor=encode($3,'hex')::uuid AND recipient=encode($4,'hex')::uuid
           AND recipient_name=$5 AND amount=$6 AND consumed_by IS NULL
           AND world_id=encode($7,'hex')::uuid AND account_id=$8::uuid AND recipient_account=$9::uuid)",
    )
    .bind(quote)
    .bind(session)
    .bind(clients.characters[1].as_slice())
    .bind(clients.characters[0].as_slice())
    .bind(recipient)
    .bind(i64::try_from(AMOUNT)?)
    .bind(clients.world.as_slice())
    .bind(&clients.accounts[1])
    .bind(&clients.accounts[0])
    .fetch_one(&mut database)
    .await?;
    if !matches {
        return Err("step=gift-quote-readback observed=missing-exact-durable-quote".into());
    }
    Ok("platform-wallet;fresh-session-open-buy-offer;gift-quote-durable")
}

async fn walk_to_depot(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("step=depot observed=no-reachable-authored-locker")?;
    walk(client, world, &path).await
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={reply:?}").into());
    }
    Ok(())
}

async fn market_call(client: &mut DevClientSession, request: market::Request) -> TestResult<Value> {
    let payload =
        market::encode(&request).map_err(|error| format!("encode coin market: {error:?}"))?;
    call(client, market::CAPABILITY, market::COMMAND, &payload).await
}

async fn call(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Value> {
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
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
    let balance = full_row_e06::bank_balance(clients, 1).await?;
    if balance > 0 {
        return Ok(balance);
    }
    let mut tx = database.begin().await?;
    // Only the starting Game bank gold is a fixture. The buy order and all later entries
    // come from the real market owner.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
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
           SELECT uuidv7(),transaction_id,d.account_id,d.world_id,1,amount,0,amount,
                  acting_character_id,b.last_entry_id
           FROM deposit d LEFT JOIN game_account_bank_balances b USING (account_id,world_id)
           RETURNING entry_id,account_id,world_id,balance_after
         )
         INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
         SELECT account_id,world_id,balance_after,entry_id FROM entry
         ON CONFLICT (account_id,world_id) DO UPDATE
         SET balance=EXCLUDED.balance,last_entry_id=EXCLUDED.last_entry_id
         WHERE game_account_bank_balances.balance=0",
    )
    .bind(clients.characters[1].as_slice())
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(GOLD)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err("step=gold-fixture observed=bank-balance-changed".into());
    }
    tx.commit().await?;
    Ok(u64::try_from(GOLD)?)
}

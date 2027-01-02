//! E06 — Market expiry/refunds, scheduling, and all marketable content.
//!
//! Player scenario derived from the E06 audit/matrix row and the market settlement owner:
//! 1. Walk the provisioned character to an authored depot locker, send MARKET wares pages, and
//!    require accepted replies whose rows are bounded and contain distinct definition references.
//! 2. Send a MARKET book query for every definition advertised by those pages and require the
//!    accepted, matching book reply; this exercises all marketable content served by this world.
//! 3. Send a book query for an unadvertised definition and require refusal code 14, proving the
//!    non-marketable-content path rather than treating an empty book as acceptance.
//! 4. Send a one-unit buy-offer command for an advertised definition and require its exact offer
//!    id in My Offers; a refusal reports the observed code and the missing player prerequisite.
//! 5. Send cancel for that offer, require it to disappear from My Offers and appear in History;
//!    this is the player-observable buy-escrow refund path owned by market settlement.
//! 6. Log out, obtain a fresh admission, walk back to the locker, and re-check My Offers and
//!    History so the ended offer and refund outcome are shown to be durable.
//! 7. Leave a second offer uncancelled, let the scheduler expire it while offline, and
//!    verify the refund through fresh-admission history and the bank resource reply.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::market::{self as wire, MarketReply, MarketRequest};
use std::collections::BTreeSet;

#[path = "market_scheduled_expiry.rs"]
mod scheduled_expiry;

/// A Market read, repeated while the server answers with its retryable code 15.
async fn read_query(
    client: &mut DevClientSession,
    request: MarketRequest,
) -> TestResult<MarketReply> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let reply = command(client, request).await?;
        if reply.code != 15 || tokio::time::Instant::now() >= deadline {
            return Ok(reply);
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

pub(super) async fn command(
    client: &mut DevClientSession,
    request: MarketRequest,
) -> TestResult<MarketReply> {
    let payload =
        wire::encode_request(request).map_err(|error| format!("market input: {error:?}"))?;
    // Action 0 with code 15 means the book was busy and nothing changed: ask again.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let response = client
            .session_mut()
            .settled_reply(
                wire::CAPABILITY_MARKET_V1,
                wire::COMMAND_TYPE_MARKET,
                &payload,
            )
            .await?;
        if response.status != CommandStatus::Accepted {
            return Err(format!("market command transport status={:?}", response.status).into());
        }
        let reply = wire::decode_reply(&response.payload)
            .map_err(|error| format!("market reply decode: {error:?}"))?;
        if (reply.action, reply.code) != (0, 15) || tokio::time::Instant::now() >= deadline {
            return Ok(reply);
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

fn request(action: u8, definition: u32, offer: [u8; 16], page: u32) -> MarketRequest {
    MarketRequest {
        action,
        definition,
        offer,
        amount: u32::from(action == 5),
        price: u64::from(action == 5),
        anonymous: false,
        page,
    }
}

async fn at_market(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("E06 step 1: no reachable authored depot locker")?;
    walk(client, world, &path).await
}

/// Seed the disposable opening bank gold for a row that runs without E06 (idempotent).
pub(super) async fn seed_opening_gold(clients: &SeamClients<'_>) -> TestResult {
    scheduled_expiry::seed_gold(clients).await
}

/// Add declared bank gold to character `index` for a row that spends it.
pub(super) async fn deposit_bank_gold(
    clients: &SeamClients<'_>,
    index: usize,
    row: &str,
    amount: i64,
) -> TestResult {
    // One bank operation deposits at most this much.
    const LARGEST_DEPOSIT: i64 = 20_000_000;
    let mut left = amount;
    while left > 0 {
        let part = left.min(LARGEST_DEPOSIT);
        scheduled_expiry::deposit_gold(clients, index, row, part).await?;
        left -= part;
    }
    Ok(())
}

pub(super) async fn bank_balance(clients: &SeamClients<'_>, index: usize) -> TestResult<u64> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let amount: i64 = sqlx::query_scalar(
        "SELECT coalesce((SELECT balance FROM game_account_bank_balances
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid),0)",
    )
    .bind(&clients.accounts[index])
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    Ok(u64::try_from(amount)?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // The shared core character stands wherever an earlier row left it.
    reset_core_fixture_position(
        clients,
        ActorPosition {
            x: i32::from(TOWN.x),
            y: i32::from(TOWN.y),
            floor: -i16::from(TOWN.floor),
        },
    )
    .await?;
    let mut client = connect_character(clients, 0xe6, 1).await?;
    character_prep::grant_premium(&client).await?;
    scheduled_expiry::seed_gold(clients).await?;
    at_market(&mut client, world).await?;

    let mut definitions = Vec::new();
    let mut seen = BTreeSet::new();
    for page in 0..=100_000 {
        let reply = read_query(&mut client, request(1, 0, [0; 16], page)).await?;
        if reply.code != 1 || reply.action != 1 || reply.rows.len() > 32 {
            return Err(format!("E06 step 1: wares page={page} observed={reply:?}").into());
        }
        let count = reply.rows.len();
        for row in reply.rows {
            if row.definition == 0 || !seen.insert(row.definition) {
                return Err(format!("E06 step 1: duplicate/zero ware observed={row:?}").into());
            }
            definitions.push(row.definition);
        }
        verdict::Harness::global().progress("market-wares-page");
        if count < 32 {
            break;
        }
    }
    if definitions.is_empty() {
        return Err("E06 step 1: accepted wares query advertised no marketable content".into());
    }
    evidence(&format!(
        "E06_CHECK step=1 status=PASS definitions={}",
        definitions.len()
    ));

    for &definition in &definitions {
        let reply = read_query(&mut client, request(2, definition, [0; 16], 0)).await?;
        if reply.code != 1
            || reply.action != 2
            || reply.rows.iter().any(|r| r.definition != definition)
        {
            return Err(format!("E06 step 2: definition={definition} observed={reply:?}").into());
        }
        verdict::Harness::global().progress("market-book");
    }
    evidence("E06_CHECK step=2 status=PASS all-advertised-books-accepted");

    let invalid = (1..=u32::MAX)
        .rev()
        .find(|definition| !seen.contains(definition))
        .ok_or("E06 step 3: no unadvertised definition reference")?;
    let refusal = read_query(&mut client, request(2, invalid, [0; 16], 0)).await?;
    if refusal.code != 14 {
        return Err(format!("E06 step 3: expected code=14 observed={refusal:?}").into());
    }
    evidence("E06_CHECK step=3 status=PASS observed-code=14");

    let initial_balance = bank_balance(clients, 1).await?;
    let fee = oteryn_gameplay_economy::market::placement_fee(1, 1)
        .map_err(|error| format!("market fee: {error:?}"))?;
    let created = command(&mut client, request(5, definitions[0], [0; 16], 0)).await?;
    if created.code != 1 {
        return Err(format!("E06 step 4: create observed-code={}; need premium-current and at least fee+escrow bank gold", created.code).into());
    }
    let reserved_balance = bank_balance(clients, 1).await?;
    if initial_balance.checked_sub(fee + 1) != Some(reserved_balance) {
        return Err(format!("E06 step 4: bank balance {initial_balance}->{reserved_balance}, expected fee={fee} and escrow=1").into());
    }
    let offer = created.offer;
    let own = read_query(&mut client, request(3, 0, [0; 16], 0)).await?;
    if own.code != 1
        || !own
            .rows
            .iter()
            .any(|row| row.offer == offer && row.amount == 1 && row.price == 1)
    {
        return Err(format!("E06 step 4: created offer missing observed={own:?}").into());
    }
    evidence("E06_CHECK step=4 status=PASS offer-visible");

    let cancelled = command(&mut client, request(7, 0, offer, 0)).await?;
    if cancelled.code != 1 {
        return Err(format!("E06 step 5: cancel observed={cancelled:?}").into());
    }
    let own = read_query(&mut client, request(3, 0, [0; 16], 0)).await?;
    let history = read_query(&mut client, request(4, 0, [0; 16], 0)).await?;
    if own.code != 1
        || history.code != 1
        || own.rows.iter().any(|row| row.offer == offer)
        || !history
            .rows
            .iter()
            .any(|row| row.offer == offer && row.state == 2)
    {
        return Err(format!(
            "E06 step 5: refund/history delta missing own={own:?} history={history:?}"
        )
        .into());
    }
    let refunded_balance = bank_balance(clients, 1).await?;
    if reserved_balance.checked_add(1) != Some(refunded_balance) {
        return Err(format!("E06 step 5: cancel refund bank balance {reserved_balance}->{refunded_balance}, expected one gold escrow returned").into());
    }
    evidence("E06_CHECK step=5 status=PASS cancelled-refund-history");

    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("E06 step 6: logout refused".into());
    }
    let mut client = connect_character(clients, 0xe7, 1).await?;
    at_market(&mut client, world).await?;
    let own = read_query(&mut client, request(3, 0, [0; 16], 0)).await?;
    let history = read_query(&mut client, request(4, 0, [0; 16], 0)).await?;
    if own.code != 1
        || history.code != 1
        || own.rows.iter().any(|row| row.offer == offer)
        || !history
            .rows
            .iter()
            .any(|row| row.offer == offer && row.state == 2)
    {
        return Err(format!(
            "E06 step 6: fresh-admission state mismatch own={own:?} history={history:?}"
        )
        .into());
    }
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("E06 step 6: final logout refused".into());
    }
    if bank_balance(clients, 1).await? != refunded_balance {
        return Err("E06 step 6: refunded balance changed after fresh admission".into());
    }
    evidence("E06_CHECK step=6 status=PASS durable-ended-offer-and-refunded-balance");
    Box::pin(scheduled_expiry::journey(clients, world, definitions[0])).await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    match result {
        Ok(Ok(())) => {
            evidence(&format!(
                "e2e_all scenario=E06.full status=PASS seconds={:.3} evidence=scheduled-expiry-and-refund-after-relog",
                started.elapsed().as_secs_f64()
            ));
        }
        Ok(Err(error)) => {
            evidence(&format!("E06_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=E06.full status=FAIL seconds={:.3} evidence={}",
                started.elapsed().as_secs_f64(),
                error.to_string().replace(' ', "_")
            ));
        }
        Err(_) => {
            evidence("E06_GAP step=journey-deadline need=responsive-market-owner");
            evidence(&format!(
                "e2e_all scenario=E06.full status=FAIL seconds={:.3} evidence=step-deadline-timeout",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_shapes_match_market_actions() {
        assert!(wire::encode_request(request(1, 0, [0; 16], 4)).is_ok());
        assert!(wire::encode_request(request(2, 7, [0; 16], 0)).is_ok());
        assert!(wire::encode_request(request(5, 7, [0; 16], 0)).is_ok());
        let mut offer = [0; 16];
        offer[6] = 0x70;
        offer[8] = 0x80;
        assert!(wire::encode_request(request(7, 0, offer, 0)).is_ok());
    }
}

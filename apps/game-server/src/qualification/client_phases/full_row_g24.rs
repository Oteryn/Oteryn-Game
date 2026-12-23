//! G24 market details and statistics (capability 63, command 6126).
//! 1. Make one real trade: the node-boot character places a buy offer for a dagger (declared
//!    Premium and bank gold) and the second node-boot character, holding a declared dagger in its
//!    depot, accepts it.
//! 2. Read the market catalogue page 0: every ware must satisfy the (empty) filter, and a name
//!    search built from the first ware must keep that ware.
//! 3. Query the statistics and the order book of the dagger: the echoed definition must match and
//!    the completed trades must have advanced by the trade of step 1.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::market::CAPABILITY_MARKET_V1;
use oteryn_protocol_oteryn::market_details as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "market-catalogue-statistics-and-book-validated".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G24.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(payload)
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

fn search_term(name: &str) -> String {
    name.chars().take(4).collect::<String>().to_lowercase()
}

async fn ask(client: &mut DevClientSession, query: &wire::Query) -> TestResult<wire::Reply> {
    let payload = wire::encode_query(query)
        .map_err(|error| format!("step=query observed=encode-{error:?}"))?;
    let reply = accepted(
        client,
        CAPABILITY_MARKET_V1,
        wire::COMMAND_TYPE_MARKET_DETAILS,
        &payload,
    )
    .await?;
    let reply = wire::decode_reply(&reply)
        .map_err(|error| format!("step=query observed=decode-{error:?}"))?;
    Ok(reply)
}

async fn trades(client: &mut DevClientSession, definition: u32) -> TestResult<wire::Reply> {
    ask(client, &wire::Query::Statistics { definition }).await
}

async fn body(client: &mut DevClientSession, definition: u32, before: u64) -> TestResult {
    let filter = wire::Filter::default();
    let wire::Reply::Catalogue { items, .. } = ask(
        client,
        &wire::Query::Catalogue {
            filter: filter.clone(),
            page: 0,
        },
    )
    .await?
    else {
        return Err("step=catalogue observed=not-a-catalogue".into());
    };
    let Some(first) = items.first() else {
        return Err("step=catalogue observed=empty needed=market-catalogue".into());
    };
    if items.len() > wire::PAGE_SIZE || !items.iter().all(|ware| filter.matches(ware)) {
        return Err(format!("step=catalogue observed=items:{}", items.len()).into());
    }
    let search = wire::Filter {
        search: search_term(&first.name),
        ..wire::Filter::default()
    };
    let wire::Reply::Catalogue { items: found, .. } = ask(
        client,
        &wire::Query::Catalogue {
            filter: search.clone(),
            page: 0,
        },
    )
    .await?
    else {
        return Err("step=search observed=not-a-catalogue".into());
    };
    if !found.iter().any(|ware| ware.definition == first.definition)
        || !found.iter().all(|ware| search.matches(ware))
    {
        return Err(format!("step=search observed=items:{}", found.len()).into());
    }
    let wire::Reply::Statistics(statistics) = trades(client, definition).await? else {
        return Err("step=statistics observed=not-statistics".into());
    };
    if statistics.definition != definition {
        return Err(format!(
            "step=statistics observed=definition-{}",
            statistics.definition
        )
        .into());
    }
    let wire::Reply::Book {
        definition: echoed,
        rows,
        ..
    } = ask(
        client,
        &wire::Query::Book {
            definition,
            page: 0,
        },
    )
    .await?
    else {
        return Err("step=book observed=not-a-book".into());
    };
    if echoed != definition {
        return Err(format!("step=book observed=definition-{echoed}").into());
    }
    let completed = statistics.trades;
    if completed <= before {
        return Err(format!(
            "step=statistics observed=trades:{completed}-before:{before}-book-rows:{} needed=completed-market-trade-history",
            rows.len()
        )
        .into());
    }
    Ok(())
}

/// The traded ware: the dagger P18 fuses (`full_row_p18.rs`).
const WARE: u32 = 3267;
const PRICE: u64 = 7;

async fn to_locker(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| near_locker(world, at))
        .ok_or("step=locker observed=no-reachable-authored-depot-locker")?;
    walk(client, world, &path).await
}

/// Put one carried dagger into the depot and return its market definition.
async fn stock_depot(client: &mut DevClientSession) -> TestResult<std::num::NonZeroU32> {
    use oteryn_protocol_oteryn::depot;
    let definitions = provisioning::item_index()?;
    let key = format!("oteryn:item.tibia.i{WARE}");
    let item = client
        .inventory()
        .and_then(|inventory| {
            inventory.entries.iter().copied().find(|entry| {
                definitions
                    .definition_at(entry.item_definition_ref)
                    .is_some_and(|(held, _)| held == key)
            })
        })
        .ok_or("step=stock observed=no-carried-dagger")?;
    let definition = item.item_definition_ref;
    let held = full_row_e08::carried_count(client, definition);
    let browse = full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Browse,
        },
    )
    .await?;
    if browse.outcome != depot::DepotOutcome::Opened || browse.town.is_none() {
        return Err(format!("step=stock observed=browse:{:?}", browse.outcome).into());
    }
    let moved = full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: browse.town,
            box_number: 1,
            page: 0,
            action: depot::DepotAction::Deposit(item.handle),
        },
    )
    .await?;
    if moved.outcome != depot::DepotOutcome::Moved {
        return Err(format!("step=stock observed=deposit:{:?}", moved.outcome).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while full_row_e08::carried_count(client, definition) >= held {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=stock observed=deposited-dagger-still-carried".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    Ok(definition)
}

fn offer(
    action: u8,
    definition: u32,
    id: [u8; 16],
) -> oteryn_protocol_oteryn::market::MarketRequest {
    oteryn_protocol_oteryn::market::MarketRequest {
        action,
        definition,
        offer: id,
        amount: 1,
        price: if action == 5 { PRICE } else { 0 },
        anonymous: false,
        page: 0,
    }
}

async fn completed_trades(client: &mut DevClientSession, definition: u32) -> TestResult<u64> {
    let wire::Reply::Statistics(statistics) = trades(client, definition).await? else {
        return Err("step=statistics observed=not-statistics".into());
    };
    Ok(statistics.trades)
}

/// The buyer places a buy offer and the seller accepts it out of its depot stock.
async fn trade(
    buyer: &mut DevClientSession,
    seller: &mut DevClientSession,
    definition: u32,
) -> TestResult {
    let created = full_row_e06::command(buyer, offer(5, definition, [0; 16])).await?;
    if created.code != 1 || created.offer == [0; 16] {
        return Err(format!("step=buy-offer observed=code:{}", created.code).into());
    }
    let accepted = full_row_e06::command(seller, offer(8, 0, created.offer)).await?;
    if accepted.code != 1 {
        return Err(format!("step=accept observed=code:{}", accepted.code).into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "G24",
        "one-dagger-premium-and-opening-bank-gold",
        "the trade itself is made through the market commands",
    );
    let world = full_e2ef7::qualification_world(clients)?;
    let mut grant = connect_character(clients, 0x89, 0).await?;
    character_prep::grant_items(&grant, &[(WARE, 1)]).await?;
    harness_support::asserted_logout(&mut grant, clients.url).await?;
    drop(grant);
    full_row_e06::deposit_bank_gold(clients, 1, "G24", 10_000).await?;

    let mut seller = connect_character(clients, 0x8b, 0).await?;
    let mut client = connect_world(clients, 0x8a).await?;
    character_prep::grant_premium(&client).await?;
    // Both walk at once: a session left idle while the other walks misses server liveness.
    tokio::try_join!(to_locker(&mut seller, world), to_locker(&mut client, world))?;
    let definition = stock_depot(&mut seller).await?.get();
    let before = completed_trades(&mut client, definition).await?;
    let traded = verdict::observe(trade(&mut client, &mut seller, definition)).await;
    let outcome = match traded {
        Ok(()) => verdict::observe(body(&mut client, definition, before)).await,
        Err(error) => Err(error),
    };
    let seller_closed = verdict::observe(finish(&mut seller)).await;
    let closed = verdict::observe(finish(&mut client)).await;
    outcome?;
    seller_closed?;
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn search_term_is_a_short_lowercase_prefix() {
        assert_eq!(search_term("Magic Plate Armor"), "magi");
        assert_eq!(search_term("Ax"), "ax");
    }
}

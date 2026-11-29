//! G24 market details and statistics (capability 63, command 6126).
//! 1. Admit the node-boot character and walk to a depot; read catalogue page 0: every ware must satisfy
//!    the (empty) filter, and a name search built from the first ware must keep that ware.
//! 2. Query the statistics and the order book of that ware: the echoed definition must match.
//! 3. Pick the lowest inventory-ready ware ID, settle a trade, then verify both histories,
//!    item delivery, exact gold deltas and completed-price statistics after fresh admissions.

use super::*;
use oteryn_dev_client::{DevClientSession, client_runtime::raw_feature::GatedCommandResult};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::market::CAPABILITY_MARKET_V1;
use oteryn_protocol_oteryn::market_details as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(480), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "market-catalogue-trade-item-gold-history-and-statistics-validated".to_owned(),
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

async fn command(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
) -> TestResult<GatedCommandResult> {
    gate(client, CAPABILITY_MARKET_V1)?;
    let reply = client
        .session_mut()
        .gated_command(CAPABILITY_MARKET_V1, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "G24 command_type={command} command_id={} server_sequence={} status={:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
        .into());
    }
    Ok(reply)
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    let outcome = client.session_mut().logout().await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err(format!("step=logout observed={outcome:?}").into());
    }
    Ok(())
}

fn search_term(name: &str) -> String {
    name.chars().take(4).collect::<String>().to_lowercase()
}

async fn ask(client: &mut DevClientSession, query: &wire::Query) -> TestResult<wire::Reply> {
    let payload = wire::encode_query(query)
        .map_err(|error| format!("step=query observed=encode-{error:?}"))?;
    let response = command(client, wire::COMMAND_TYPE_MARKET_DETAILS, &payload).await?;
    let reply = wire::decode_reply(&response.payload)
        .map_err(|error| format!("step=query observed=decode-{error:?}"))?;
    if let wire::Reply::Refused { code } = reply {
        return Err(format!(
            "step=market-details query={query:?} code={code} command_id={} server_sequence={}",
            response.command_id, response.server_sequence
        )
        .into());
    }
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok(reply)
}

const PRICE: u64 = 1;
// TibiaWiki's The Market documents a 2% placement fee with a 20 gp minimum.
// https://tibia.fandom.com/wiki/The_Market_(Object)
const EXPECTED_PLACEMENT_FEE: u64 = 20;

fn market_request(
    action: u8,
    definition: u32,
    offer: [u8; 16],
    amount: u32,
    price: u64,
) -> oteryn_protocol_oteryn::market::MarketRequest {
    oteryn_protocol_oteryn::market::MarketRequest {
        action,
        definition,
        offer,
        amount,
        price,
        anonymous: false,
        page: 0,
    }
}

async fn market(
    client: &mut DevClientSession,
    request: oteryn_protocol_oteryn::market::MarketRequest,
) -> TestResult<oteryn_protocol_oteryn::market::MarketReply> {
    let action = request.action;
    use oteryn_protocol_oteryn::market;
    let payload = market::encode_request(request)
        .map_err(|error| format!("step=market action={action} encode={error:?}"))?;
    let response = command(client, market::COMMAND_TYPE_MARKET, &payload).await?;
    let reply = market::decode_reply(&response.payload)
        .map_err(|error| format!("step=market action={action} decode={error:?}"))?;
    if reply.code != 1 || reply.action != action {
        return Err(format!(
            "step=market action={action} command_id={} server_sequence={} observed={reply:?}",
            response.command_id, response.server_sequence
        )
        .into());
    }
    Ok(reply)
}

async fn history(
    client: &mut DevClientSession,
    offer: [u8; 16],
    definition: u32,
    side: u8,
    capture_role: Option<&str>,
) -> TestResult {
    use oteryn_protocol_oteryn::market;
    use sha2::Digest;

    let request = market::encode_request(market_request(4, 0, [0; 16], 0, 0))
        .map_err(|error| format!("step=history encode={error:?}"))?;
    let response = command(client, market::COMMAND_TYPE_MARKET, &request).await?;
    let history = market::decode_reply(&response.payload)
        .map_err(|error| format!("step=history decode={error:?}"))?;
    if history.action != 4
        || history.code != 1
        || !matches!(history.rows.as_slice(), [row]
            if row.offer == offer && row.definition == definition && row.amount == 1
                && row.price == PRICE && row.side == side && row.state == 2 && !row.anonymous)
    {
        return Err(format!(
            "step=history side={side} command_id={} server_sequence={} observed={history:?}",
            response.command_id, response.server_sequence
        )
        .into());
    }
    if let Some(role) = capture_role {
        let directory =
            std::env::var_os("G24_CAPTURE_DIR").ok_or("G24 capture directory missing")?;
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let bytes = serde_json::to_vec(&serde_json::json!({
            "role": role,
            "session": session,
            "command_id": response.command_id,
            "server_sequence": response.server_sequence,
            "status": response.status as u32,
            "request": request,
            "payload": response.payload,
            "offer": offer,
            "definition": definition,
        }))?;
        let path = std::path::Path::new(&directory).join(format!("{role}.json"));
        let mut file = std::fs::File::create_new(path)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        let digest: String = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!("G24_CAPTURE role={role} sha256={digest}"));
    }
    Ok(())
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: impl Fn(TilePos) -> bool,
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let path = route(world, start, target).ok_or("step=route observed=no-authored-route")?;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, from, direction).ok_or("step=route observed=invalid-route")?;
        let outcome = client.step(direction).await?;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!(
                "step=route from={from:?} expected={expected:?} observed={outcome:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    Ok(())
}

async fn at_depot(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    walk_once(client, world, |at| near_locker(world, at)).await
}

fn inventory_ware(
    native: &crate::content::native_gameplay::NativeGameplayState,
    definition: u32,
) -> Option<u32> {
    use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
    let (key, revision) = native
        .item_index()?
        .definition_at(std::num::NonZeroU32::new(definition)?)?;
    let id = character_prep::item_id(key).ok()?;
    let facts = generation_item_facts(
        native,
        &crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: revision.into(),
        },
    )
    .ok()?;
    (facts.stack != crate::durability::item_transfer::ItemStackClass::Unknown).then_some(id)
}

async fn catalogue_ware(
    client: &mut DevClientSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
    first_page: &[wire::Ware],
) -> TestResult<(u32, u32)> {
    let index = native
        .item_index()
        .ok_or("step=catalogue observed=missing-item-index")?;
    let definitions: Vec<_> = native
        .market_references()
        .into_iter()
        .filter(|reference| {
            index
                .definition_at(*reference)
                .is_some_and(|(key, revision)| native.marketable_definition(key, revision))
        })
        .collect();
    let (id, definition, position) = definitions
        .iter()
        .enumerate()
        .filter_map(|(position, reference)| {
            inventory_ware(native, reference.get()).map(|id| (id, reference.get(), position))
        })
        .min()
        .ok_or("step=catalogue observed=no-inventory-ware")?;
    let page = u32::try_from(position / wire::PAGE_SIZE)?;
    let fetched;
    let items = if page == 0 {
        first_page
    } else {
        let wire::Reply::Catalogue {
            items,
            page: echoed,
            ..
        } = ask(
            client,
            &wire::Query::Catalogue {
                filter: wire::Filter::default(),
                page,
            },
        )
        .await?
        else {
            return Err("step=catalogue observed=selected-page-not-a-catalogue".into());
        };
        if echoed != page {
            return Err(format!("step=catalogue observed=page-{echoed} expected={page}").into());
        }
        fetched = items;
        &fetched
    };
    if !items.iter().map(|ware| ware.definition).eq(definitions
        .chunks(wire::PAGE_SIZE)
        .nth(usize::try_from(page)?)
        .ok_or("step=catalogue observed=missing-expected-page")?
        .iter()
        .map(|reference| reference.get()))
    {
        return Err(
            format!("step=catalogue page={page} observed=active-generation-mismatch").into(),
        );
    }
    Ok((id, definition))
}

fn exact_custody(
    reply: &oteryn_protocol_oteryn::depot_search::Reply,
    id: u32,
    depot: u32,
    inbox: u32,
) -> bool {
    use oteryn_protocol_oteryn::depot_search::Outcome;

    match (reply.outcome, reply.results.as_slice()) {
        (Outcome::NotFound, []) => depot == 0 && inbox == 0,
        (Outcome::Found, [row]) => {
            row.client_id == id && row.depot == depot && row.inbox == inbox && row.stash == 0
        }
        _ => false,
    }
}

async fn settle(
    buyer: &mut DevClientSession,
    buyer_scope: &SeamClients<'_>,
    seller_scope: &SeamClients<'_>,
    world: &BundleWorld,
    id: u32,
    definition: u32,
) -> TestResult<DevClientSession> {
    use super::full_row_e06::bank_balance;
    use super::full_row_e08::depot_intent;
    use super::full_row_e09::depot_search;
    use oteryn_protocol_oteryn::depot::{DepotAction, DepotIntent, DepotOutcome};

    let seller_before = bank_balance(seller_scope, 0).await?;
    let buyer_before = bank_balance(buyer_scope, 0).await?;
    let custody_before = depot_search(buyer, id).await?;
    let escrow_balance = buyer_before
        .checked_sub(PRICE + EXPECTED_PLACEMENT_FEE)
        .ok_or("step=buyer-prestate observed=insufficient-gold")?;
    let seller_paid = seller_before
        .checked_add(PRICE)
        .ok_or("step=seller-prestate observed=gold-overflow")?;
    let book_request = market_request(2, definition, [0; 16], 0, 0);
    let history_request = market_request(4, 0, [0; 16], 0, 0);
    if !exact_custody(&custody_before, id, 0, 0)
        || !market(buyer, book_request).await?.rows.is_empty()
        || !market(buyer, history_request).await?.rows.is_empty()
    {
        return Err("step=buyer-prestate observed=existing-item-offer-or-history".into());
    }
    character_prep::grant_premium(buyer).await?;
    evidence("FIXTURE row=G24.full role=buyer premium=current");
    let offer = market(buyer, market_request(5, definition, [0; 16], 1, PRICE))
        .await?
        .offer;
    let book = market(buyer, book_request).await?;
    if offer == [0; 16]
        || book.rows.len() != 1
        || !book.rows.iter().any(|row| {
            row.offer == offer
                && row.definition == definition
                && row.amount == 1
                && row.price == PRICE
                && row.side == 1
                && row.state == 1
        })
        || bank_balance(buyer_scope, 0).await? != escrow_balance
    {
        return Err(format!("step=place observed=wrong-open-offer-or-escrow book={book:?}").into());
    }
    finish(buyer).await?;

    let mut seller = connect_character(seller_scope, 0x8b, 0).await?;
    character_prep::grant_item(&seller, id, 1).await?;
    evidence(&format!(
        "FIXTURE row=G24.full role=seller item={id} quantity=1"
    ));
    finish(&mut seller).await?;
    drop(seller);
    let mut seller = connect_character(seller_scope, 0x8b, 0).await?;
    at_depot(&mut seller, world).await?;
    let item = seller
        .inventory()
        .and_then(|inventory| {
            inventory.entries.iter().find(|entry| {
                entry.item_definition_ref.get() == definition && entry.count.get() == 1
            })
        })
        .ok_or("step=seed observed=missing-exact-ware")?;
    let handle = item.handle;
    let browse = depot_intent(
        &mut seller,
        DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: DepotAction::Browse,
        },
    )
    .await?;
    if browse.outcome != DepotOutcome::Opened
        || browse.town.is_none()
        || browse.total != 0
        || !browse.entries.is_empty()
        || !market(&mut seller, history_request).await?.rows.is_empty()
    {
        return Err(format!("step=depot observed={browse:?}").into());
    }
    let deposit = depot_intent(
        &mut seller,
        DepotIntent {
            town: browse.town,
            box_number: 1,
            page: 0,
            action: DepotAction::Deposit(handle),
        },
    )
    .await?;
    if deposit.outcome != DepotOutcome::Moved {
        return Err(format!("step=deposit observed={deposit:?}").into());
    }
    if !exact_custody(&depot_search(&mut seller, id).await?, id, 1, 0)
        || seller
            .inventory()
            .is_none_or(|inventory| inventory.entries.iter().any(|entry| entry.handle == handle))
    {
        return Err("step=deposit observed=wrong-backpack-or-depot-count".into());
    }
    market(&mut seller, market_request(8, 0, offer, 1, 0)).await?;
    history(&mut seller, offer, definition, 2, None).await?;
    if bank_balance(seller_scope, 0).await? != seller_paid
        || !exact_custody(&depot_search(&mut seller, id).await?, id, 0, 0)
        || !market(&mut seller, book_request).await?.rows.is_empty()
    {
        return Err("step=settle observed=wrong-gold-depot-or-book".into());
    }
    let seller_session = seller.join_snapshot().game_session_id;
    finish(&mut seller).await?;
    drop(seller);

    let mut fresh_seller = connect_character(seller_scope, 0x8b, 0).await?;
    if fresh_seller.join_snapshot().game_session_id == seller_session {
        return Err("step=relog observed=seller-session-reused".into());
    }
    at_depot(&mut fresh_seller, world).await?;
    history(&mut fresh_seller, offer, definition, 2, Some("seller")).await?;
    if bank_balance(seller_scope, 0).await? != seller_paid
        || !exact_custody(&depot_search(&mut fresh_seller, id).await?, id, 0, 0)
    {
        return Err("step=relog observed=seller-gold-delta-mismatch".into());
    }
    finish(&mut fresh_seller).await?;
    drop(fresh_seller);

    let mut fresh_buyer = connect_character(buyer_scope, 0x8a, 0).await?;
    if fresh_buyer.join_snapshot().game_session_id == buyer.join_snapshot().game_session_id {
        return Err("step=relog observed=buyer-session-reused".into());
    }
    at_depot(&mut fresh_buyer, world).await?;
    history(&mut fresh_buyer, offer, definition, 1, Some("buyer")).await?;
    if !exact_custody(&depot_search(&mut fresh_buyer, id).await?, id, 0, 1)
        || bank_balance(buyer_scope, 0).await? != escrow_balance
    {
        return Err("step=relog observed=buyer-item-or-gold-delta-mismatch".into());
    }
    Ok(fresh_buyer)
}

async fn body(
    mut client: DevClientSession,
    buyer_scope: &SeamClients<'_>,
    seller_scope: &SeamClients<'_>,
    world: &BundleWorld,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let filter = wire::Filter::default();
    let wire::Reply::Catalogue { items, page: 0, .. } = ask(
        &mut client,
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
    let wire::Reply::Catalogue {
        items: found,
        page: 0,
        ..
    } = ask(
        &mut client,
        &wire::Query::Catalogue {
            filter: search.clone(),
            page: 0,
        },
    )
    .await?
    else {
        return Err("step=search observed=not-a-catalogue".into());
    };
    let definitions: std::collections::BTreeSet<_> =
        found.iter().map(|ware| ware.definition).collect();
    if found.len() > wire::PAGE_SIZE
        || definitions.len() != found.len()
        || !definitions.contains(&first.definition)
        || !found.iter().all(|ware| search.matches(ware))
    {
        return Err(format!("step=search observed=items:{}", found.len()).into());
    }
    let (id, definition) = catalogue_ware(&mut client, native, &items).await?;
    evidence(&format!(
        "G24 ware={id} definition={definition} selection=lowest-inventory-ware"
    ));
    let mut client = settle(
        &mut client,
        buyer_scope,
        seller_scope,
        world,
        id,
        definition,
    )
    .await?;
    let wire::Reply::Statistics(statistics) =
        ask(&mut client, &wire::Query::Statistics { definition }).await?
    else {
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
        page: 0,
        rows,
        ..
    } = ask(
        &mut client,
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
    let trades = statistics.buy.trades + statistics.sell.trades;
    if trades != 1
        || statistics.trades != 1
        || statistics.units != 1
        || statistics.minimum != Some(PRICE)
        || statistics.maximum != Some(PRICE)
        || statistics.average != Some(PRICE)
        || !rows.is_empty()
    {
        return Err(format!(
            "step=statistics observed={statistics:?} book-rows={} needed=exact-settlement",
            rows.len()
        )
        .into());
    }
    finish(&mut client).await
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world_id = WorldId::decode(&clients.world)?;
    let world = load_world(bytes, &pin, world_id, ChannelId::decode(&clients.channel)?)?;
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(Path::new(
        &required("NODE_BOOT_SPELL_MANIFEST")?,
    ))?;
    let room = crate::content::qualify_selected_native_gameplay_room(world_id, &input)?;
    let issuance = crate::content::NativeEntryActivationIssuance {
        world_id,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let mut controller = crate::content::ContentActivationController::new();
    crate::content::activate_native_entry_room_with_gameplay(
        &mut controller,
        &crate::content::NodeBootQuiescence::before_channel_runtime(),
        world_id,
        &issuance,
        &input,
    )?;
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("step=content observed=missing-active-generation")?;

    let buyer = character_prep::dedicated_character(clients, "NODE_BOOT_G24_ACCOUNT").await?;
    let seller =
        character_prep::dedicated_character(clients, "NODE_BOOT_G24_SELLER_ACCOUNT").await?;
    let buyer_scope = buyer.clients(clients);
    let seller_scope = seller.clients(clients);
    character_prep::declare_seeded(
        "G24.full",
        "buyer gold and Premium, seller one selected ware",
        "market settlement is the mechanic under test",
    );
    let mut client = connect_character(&buyer_scope, 0x8a, 0).await?;
    character_prep::grant_item(&client, 3035, 1).await?;
    evidence("FIXTURE row=G24.full role=buyer item=3035 quantity=1 purpose=bank-funding");
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "g24-bank".into(),
    )
    .await?;
    evidence("FIXTURE row=G24.full role=buyer profile=g24-bank");
    finish(&mut client).await?;
    drop(client);
    let mut client = connect_character(&buyer_scope, 0x8a, 0).await?;
    at_depot(&mut client, world).await?;
    body(client, &buyer_scope, &seller_scope, world, native).await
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

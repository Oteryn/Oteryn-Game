//! Record the E05 Market lifecycle and the buyer's fresh-session readback.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{depot, depot_search, logout, market as wire};
use wire::{MarketReply, MarketRequest, MarketRow};

mod contract {
    include!("e05_market_evidence.rs");
}
use contract::{AMOUNT, PRICE, ROPE, offer_id};

struct Capture<'a>(&'a Path);

impl Capture<'_> {
    fn save(&self, step: &str, bytes: &[u8]) -> TestResult {
        std::fs::write(self.0.join(format!("e05-{step}.bin")), bytes)?;
        Ok(())
    }

    async fn market(
        &self,
        client: &mut DevClientSession,
        step: &str,
        request: MarketRequest,
    ) -> TestResult<MarketReply> {
        let bytes = exchange(
            client,
            wire::CAPABILITY_MARKET_V1,
            wire::COMMAND_TYPE_MARKET,
            &wire::encode_request(request).map_err(|error| format!("market input: {error:?}"))?,
        )
        .await?;
        let reply = wire::decode_reply(&bytes).map_err(|error| format!("{step}: {error:?}"))?;
        if (reply.action, reply.code) != (request.action, 1) {
            return Err(format!("{step}: {reply:?}").into());
        }
        self.save(step, &bytes)?;
        Ok(reply)
    }

    async fn inbox(&self, client: &mut DevClientSession, step: &str, expected: u32) -> TestResult {
        let payload =
            depot_search::encode_request(depot_search::Request::Search { client_id: ROPE })
                .map_err(|error| format!("Inbox request: {error:?}"))?;
        let bytes = exchange(
            client,
            depot_search::CAPABILITY_DEPOT_SEARCH_V1,
            depot_search::COMMAND_TYPE_DEPOT_SEARCH,
            &payload,
        )
        .await?;
        let reply =
            depot_search::decode_reply(&bytes).map_err(|error| format!("{step}: {error:?}"))?;
        let valid = reply.retrieved == 0
            && match (expected, reply.outcome, reply.results.as_slice()) {
                (0, depot_search::Outcome::NotFound, []) => true,
                (AMOUNT, depot_search::Outcome::Found, [item]) => {
                    (item.client_id, item.depot, item.stash, item.inbox) == (ROPE, 0, 0, AMOUNT)
                }
                _ => false,
            };
        if !valid {
            return Err(format!("{step}: wrong Inbox custody {reply:?}").into());
        }
        self.save(step, &bytes)
    }
}

async fn exchange(
    client: &mut DevClientSession,
    capability: u32,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(capability, kind, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "command {kind} status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(reply.payload)
}

fn request(action: u8) -> MarketRequest {
    MarketRequest {
        action,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    }
}

fn row(offer: [u8; 16], definition: u32, state: u8) -> MarketRow {
    MarketRow {
        offer,
        definition,
        side: 1,
        amount: AMOUNT,
        price: PRICE,
        state,
        anonymous: false,
    }
}

fn require(check: bool, reason: &'static str) -> TestResult {
    if !check {
        return Err(reason.into());
    }
    Ok(())
}

async fn at_locker(
    client: &mut DevClientSession,
    world: &BundleWorld,
    occupied: Option<TilePos>,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(
        world,
        from,
        |at| Some(at) != occupied && near_locker(world, at),
        |at| Some(at) != occupied,
    )
    .ok_or("no reachable unoccupied depot approach")?;
    let mut wait = 0;
    let mut at = from;
    for direction in path {
        // The previous accepted step frame gives the server's pacing interval.
        if wait != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(wait)))
                .await?;
        }
        require(
            tile(client.world_spatial().actor_position)? == at,
            "unexpected movement while pacing",
        )?;
        let expected = destination(world, at, direction).ok_or("planned landing")?;
        let outcome = client.step(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!("E05 movement {at:?} -> {expected:?}: {outcome:?}").into());
        }
        at = expected;
        wait = outcome.step_wait_ms;
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    Ok(())
}

async fn deposit_rope(
    seller: &mut DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult {
    let browse = depot::DepotIntent {
        town: None,
        box_number: 1,
        page: 0,
        action: depot::DepotAction::Browse,
    };
    let opened = super::full_row_e08::depot_intent(seller, browse).await?;
    require(
        opened.outcome == depot::DepotOutcome::Opened,
        "seller depot did not open",
    )?;
    let rope = seller
        .inventory()
        .and_then(|items| {
            items
                .entries
                .iter()
                .find(|item| item.item_definition_ref == definition && item.count.get() == AMOUNT)
        })
        .ok_or("seller is missing the production starter rope")?;
    let deposit = depot::DepotIntent {
        town: Some(opened.town.ok_or("seller depot town")?),
        action: depot::DepotAction::Deposit(rope.handle),
        ..browse
    };
    let moved = super::full_row_e08::depot_intent(seller, deposit).await?;
    require(
        moved.outcome == depot::DepotOutcome::Moved,
        "seller rope did not enter depot",
    )
}

async fn accepted_logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.status != CommandStatus::Accepted
        || reply.result != Some(logout::LogoutResult::Accepted)
    {
        return Err(format!("E05 logout refused: {reply:?}").into());
    }
    Ok(())
}

fn server_catalogue(world_id: WorldId) -> TestResult<(Vec<u32>, std::num::NonZeroU32)> {
    let (activation, _) = crate::content::native_gameplay::test_support::try_activate_input(
        world_id,
        native_input()?,
    )?;
    let native = activation
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("active Market content")?;
    let wares: Vec<_> = native
        .market_references()
        .into_iter()
        .take(32)
        .map(std::num::NonZeroU32::get)
        .collect();
    let definition =
        provisioning::item_reference(native.item_index().ok_or("Market Item index")?, ROPE)?;
    require(!wares.is_empty(), "server Market catalogue is empty")?;
    let index = native.item_index().ok_or("Market Item index")?;
    let (key, revision) = index
        .definition_at(definition)
        .ok_or("server starter rope definition")?;
    require(
        native.marketable_definition(key, revision),
        "server starter rope is not marketable",
    )?;
    Ok((wares, definition))
}

#[test]
fn e05_server_catalogue_selects_a_marketable_starter_rope() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let world = WorldId::decode(&v7(0x36, 0x05)).map_err(|error| error.to_string())?;
            let (wares, _) = server_catalogue(world).map_err(|error| error.to_string())?;
            assert_eq!(wares.len(), 32);
            assert!(wares.windows(2).all(|pair| pair[0] < pair[1]));
            Ok(())
        })?
        .join()
        .map_err(|_| "E05 catalogue worker panicked")??;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<&'static str> {
    // Untouched Characters: what earlier rows walked, looted or built cannot change this row.
    let (accounts, characters) = super::character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_E05_SELLER_ACCOUNT"),
            (1, "NODE_BOOT_E05_BUYER_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    use super::full_row_e06::{bank_balance, seed_opening_gold};

    let capture_dir = required("E2E_ALL_CAPTURE_DIR")?;
    let capture = Capture(Path::new(&capture_dir));
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world_id = WorldId::decode(&clients.world)?;
    let world = load_world(bytes, &pin, world_id, ChannelId::decode(&clients.channel)?)?;
    let (wares, definition) = server_catalogue(world_id)?;
    let first = *wares.first().ok_or("server Market catalogue is empty")?;
    let fee = oteryn_gameplay_economy::market::placement_fee(AMOUNT, PRICE)
        .map_err(|e| format!("placement fee: {e:?}"))?;
    let mut buyer = connect_character(clients, 0x36, 1).await?;
    at_locker(&mut buyer, world, None).await?;
    let buyer_tile = tile(buyer.world_spatial().actor_position)?;
    let session = buyer.join_snapshot().game_session_id;
    let reply = capture.market(&mut buyer, "wares", request(1)).await?;
    require(
        reply
            .rows
            .iter()
            .map(|item| item.definition)
            .eq(wares.iter().copied()),
        "wares differ from the server catalogue",
    )?;
    let book = capture
        .market(
            &mut buyer,
            "empty-book",
            MarketRequest {
                definition: first,
                ..request(2)
            },
        )
        .await?;
    require(
        book.rows.is_empty(),
        "first advertised book already has offers",
    )?;

    // A rows-only selection skips E06, so fund the buyer here too.
    seed_opening_gold(clients).await?;
    let buyer_before = bank_balance(clients, 1).await?;
    let buyer_after = buyer_before
        .checked_sub(2 * fee + PRICE)
        .ok_or("E05 needs bank gold for two placement fees and the buy escrow")?;
    let seller_after = bank_balance(clients, 0)
        .await?
        .checked_add(PRICE)
        .ok_or("seller bank overflow")?;

    let create = MarketRequest {
        definition: definition.get(),
        amount: AMOUNT,
        price: PRICE,
        ..request(5)
    };
    let cancel_command = buyer.next_command_id();
    let cancelled = offer_id(session.as_bytes(), cancel_command);
    require(
        capture.market(&mut buyer, "create", create).await?.offer == cancelled,
        "cancel candidate placement identity",
    )?;
    require(
        capture.market(&mut buyer, "own", request(3)).await?.rows
            == [row(cancelled, definition.get(), 1)],
        "exact open offer absent from My Offers",
    )?;
    let cancel = MarketRequest {
        offer: cancelled,
        ..request(7)
    };
    require(
        capture.market(&mut buyer, "cancel", cancel).await?.offer == cancelled,
        "cancellation receipt identity",
    )?;
    require(
        capture
            .market(&mut buyer, "own-after", request(3))
            .await?
            .rows
            .is_empty(),
        "cancelled offer still in My Offers",
    )?;
    let ended = row(cancelled, definition.get(), 2);
    require(
        capture
            .market(&mut buyer, "history", request(4))
            .await?
            .rows
            .first()
            == Some(&ended),
        "cancelled offer missing from History",
    )?;
    require(
        bank_balance(clients, 1).await? == buyer_before - fee,
        "cancellation escrow refund",
    )?;

    capture.inbox(&mut buyer, "inbox-before", 0).await?;
    let mut seller =
        provisioning::with_peer_liveness(&mut buyer, connect_character(clients, 0x37, 0)).await?;
    provisioning::with_peer_liveness(&mut buyer, at_locker(&mut seller, world, Some(buyer_tile)))
        .await?;
    deposit_rope(&mut seller, definition).await?;
    let settle_command = buyer.next_command_id();
    let settled = offer_id(session.as_bytes(), settle_command);
    require(
        capture
            .market(&mut buyer, "create-settle", create)
            .await?
            .offer
            == settled,
        "settlement placement identity",
    )?;
    let book = MarketRequest {
        definition: definition.get(),
        ..request(2)
    };
    require(
        capture.market(&mut seller, "book-live", book).await?.rows
            == [row(settled, definition.get(), 1)],
        "seller did not see the exact buy offer",
    )?;
    use oteryn_protocol_oteryn::market_details as details;
    let stock_query = details::encode_query(&details::Query::Catalogue {
        filter: details::Filter { depot_only: true, ..Default::default() },
        page: 0,
    }).map_err(|error| format!("seller stock query: {error:?}"))?;
    let stock = exchange(&mut seller, wire::CAPABILITY_MARKET_V1, details::COMMAND_TYPE_MARKET_DETAILS, &stock_query).await?;
    capture.save("seller-stock", &stock)?;
    let accept = MarketRequest {
        offer: settled,
        amount: AMOUNT,
        ..request(8)
    };
    require(
        capture.market(&mut seller, "accept", accept).await?.offer == settled,
        "seller acceptance identity",
    )?;
    require(
        capture
            .market(&mut seller, "book-after", book)
            .await?
            .rows
            .is_empty(),
        "filled offer still in the book",
    )?;
    require(
        capture
            .market(&mut buyer, "own-after-settle", request(3))
            .await?
            .rows
            .is_empty(),
        "filled offer still in My Offers",
    )?;

    let settled_row = row(settled, definition.get(), 2);
    let expected_history = [settled_row.clone(), ended];
    require(
        capture
            .market(&mut buyer, "history-settled", request(4))
            .await?
            .rows
            .starts_with(&expected_history),
        "buyer settlement history",
    )?;
    require(
        capture
            .market(&mut seller, "seller-history", request(4))
            .await?
            .rows
            .first()
            == Some(&settled_row),
        "seller settlement history",
    )?;
    capture.inbox(&mut buyer, "inbox-settled", AMOUNT).await?;
    accepted_logout(&mut seller).await?;
    accepted_logout(&mut buyer).await?;
    drop(buyer);

    let mut buyer = connect_character(clients, 0x38, 1).await?;
    let successor = buyer.join_snapshot().game_session_id;
    require(successor != session, "buyer did not get a fresh session")?;
    require(
        tile(buyer.world_spatial().actor_position)? == buyer_tile,
        "buyer did not restore the locker position",
    )?;
    require(
        capture
            .market(&mut buyer, "history-relog", request(4))
            .await?
            .rows
            .starts_with(&expected_history),
        "buyer relog history",
    )?;
    capture.inbox(&mut buyer, "inbox-relog", AMOUNT).await?;
    require(
        bank_balance(clients, 1).await? == buyer_after
            && bank_balance(clients, 0).await? == seller_after,
        "gold settlement changed across relog",
    )?;
    accepted_logout(&mut buyer).await?;

    // The oracle is written last and contains server content and command inputs only.
    std::fs::write(
        capture.0.join("e05-oracle.json"),
        serde_json::to_vec(&serde_json::json!({
            "wares": wares, "definition": definition.get(), "buyer_session": session.as_bytes(),
            "successor_session": successor.as_bytes(), "cancel_command": cancel_command, "settle_command": settle_command,
        }))?,
    )?;
    Ok("wares-cancellation-settlement-fresh-history-inbox")
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=E05.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E05.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=E05.client status=FAIL evidence=timeout"),
    }
}

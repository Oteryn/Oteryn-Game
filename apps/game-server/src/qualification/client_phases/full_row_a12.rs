//! A12: trade a real ware at a depot, then buy and claim Store items.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{depot, depot_search, market, market_details, store};
use serde_json::Value;
use std::num::NonZeroU32;

const ROW: &str = "A12.full";
// Infernoid spiritual soul core, a stackable ware from the pinned market catalogue.
// This ware is separate from the starter rope traded by E05.
const WARE: u32 = 53155;
const PRICE: u64 = 400;
const LISTED: u32 = 3;
const BOUGHT: u32 = 1;
// MARKET0 placement fee: floor(2.5% of gross), at least 20 gold.
const FEE: u64 = 30;

#[derive(Default)]
struct Steps {
    failed: Vec<&'static str>,
}

impl Steps {
    async fn check<T>(
        &mut self,
        name: &'static str,
        budget: u64,
        action: impl std::future::Future<Output = TestResult<T>>,
    ) -> Option<T> {
        let error =
            match verdict::indexed_timeout(Duration::from_secs(budget), verdict::observe(action))
                .await
            {
                Ok(Ok(value)) => {
                    evidence(&format!("A12_CHECK step={name} status=PASS"));
                    return Some(value);
                }
                Ok(Err(error)) => error.to_string(),
                Err(_) => "deadline exceeded".into(),
            };
        self.failed.push(name);
        evidence(&format!(
            "A12_CHECK step={name} status=FAIL observed={error:?}"
        ));
        None
    }

    fn blocked(&mut self, names: &[&'static str], prerequisite: &str) {
        for &name in names {
            self.failed.push(name);
            evidence(&format!(
                "A12_CHECK step={name} status=BLOCKED prerequisite={prerequisite}"
            ));
        }
    }
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    let started = std::time::Instant::now();
    // The longest path through the named step deadlines totals 512 seconds.
    // Separate deadlines let setup or action failures reach later independent checks.
    let mut steps = Steps::default();
    journey(&mut steps, clients, world, npcs).await;
    let (status, detail) = if steps.failed.is_empty() {
        ("PASS", "market-store-visible-results".into())
    } else {
        ("FAIL", steps.failed.join(","))
    };
    evidence(&format!(
        "e2e_all scenario={ROW} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

pub(super) async fn command(
    client: &mut DevClientSession,
    capability: u32,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let reply = character_prep::command_unless_busy(client, capability, kind, payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("command {kind}: {:?} {:?}", reply.status, reply.payload).into());
    }
    Ok(reply.payload)
}

pub(super) fn require(valid: bool, observed: impl std::fmt::Debug) -> TestResult {
    if !valid {
        return Err(format!("unexpected visible result: {observed:?}").into());
    }
    Ok(())
}

fn intent(action: u8) -> market::MarketRequest {
    market::MarketRequest {
        action,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    }
}

async fn market_ok(
    client: &mut DevClientSession,
    request: market::MarketRequest,
) -> TestResult<market::MarketReply> {
    let reply = full_row_e06::command(client, request).await?;
    require((reply.action, reply.code) == (request.action, 1), &reply)?;
    Ok(reply)
}

pub(super) async fn search(client: &mut DevClientSession, item: u32) -> TestResult<depot_search::Reply> {
    let request = depot_search::encode_request(depot_search::Request::Search { client_id: item })
        .map_err(|error| format!("depot search input: {error:?}"))?;
    let reply = command(
        client,
        depot_search::CAPABILITY_DEPOT_SEARCH_V1,
        depot_search::COMMAND_TYPE_DEPOT_SEARCH,
        &request,
    )
    .await?;
    depot_search::decode_reply(&reply).map_err(|error| format!("depot search: {error:?}").into())
}

pub(super) fn inbox(reply: &depot_search::Reply, item: u32) -> u32 {
    reply
        .results
        .iter()
        .filter(|r| r.client_id == item)
        .map(|r| r.inbox)
        .sum()
}

pub(super) async fn at_locker(
    client: &mut DevClientSession,
    world: &BundleWorld,
    occupied: Option<TilePos>,
) -> TestResult {
    let path = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| Some(at) != occupied && near_locker(world, at),
        |at| Some(at) != occupied,
    )
    .ok_or("no reachable unoccupied depot approach")?;
    walk(client, world, &path).await
}

async fn seller_stock(client: &mut DevClientSession, definition: NonZeroU32) -> TestResult {
    let browse = depot::DepotIntent {
        town: None,
        box_number: 1,
        page: 0,
        action: depot::DepotAction::Browse,
    };
    let opened = full_row_e08::depot_intent(client, browse).await?;
    require(opened.outcome == depot::DepotOutcome::Opened, &opened)?;
    let stack = client
        .inventory()
        .and_then(|view| {
            view.entries.iter().find(|entry| {
                entry.item_definition_ref == definition && entry.count.get() == LISTED + 1
            })
        })
        .ok_or("seeded sale stack missing from backpack")?;
    let moved = full_row_e08::depot_intent(
        client,
        depot::DepotIntent {
            town: Some(opened.town.ok_or("depot town absent")?),
            action: depot::DepotAction::Deposit(stack.handle),
            ..browse
        },
    )
    .await?;
    require(moved.outcome == depot::DepotOutcome::Moved, &moved)
}

const SELL_STEPS: &[&str] = &[
    "create-sell-offer",
    "partial-purchase",
    "stale-offer",
    "cancel-partial-sale",
    "accept-entire-sell-offer",
    "exact-price-statistics",
    "coin-buy-offer",
];

async fn market_journey(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    let pair = steps
        .check("market-characters", 15, async {
            character_prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_E05_SELLER_ACCOUNT"),
                    (1, "NODE_BOOT_E05_BUYER_ACCOUNT"),
                ],
            )
            .await
        })
        .await;
    let Some((accounts, characters)) = pair else {
        steps.blocked(SELL_STEPS, "market-characters");
        steps.blocked(&["market-insufficient-gold"], "market-characters");
        return;
    };
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let seller_accounts = [accounts[1].clone(), accounts[0].clone()];
    let seller_characters = [characters[1], characters[0]];
    let seller_scope = SeamClients {
        accounts: &seller_accounts,
        characters: &seller_characters,
        ..scope
    };
    character_prep::declare_seeded(
        ROW,
        "market-sale-stack-and-current-premium",
        "use one stackable authored ware so both fills can be measured without random loot",
    );
    let seller = steps
        .check("market-seller-setup", 65, async {
            let definition = provisioning::item_reference(&provisioning::item_index()?, WARE)?;
            let mut maker = connect_world_with_sale_stock(&seller_scope).await?;
            full_e2ef4::fund_market_bank(
                &mut maker,
                &seller_scope,
                world,
                npcs,
                2 * FEE,
                ROW,
                false,
            )
            .await?;
            at_locker(&mut maker, world, None).await?;
            seller_stock(&mut maker, definition).await?;
            Ok((maker, definition))
        })
        .await;
    let Some((mut seller, definition)) = seller else {
        steps.blocked(SELL_STEPS, "market-seller-setup");
        steps.blocked(&["market-insufficient-gold"], "market-seller-setup");
        return;
    };
    let buyer = steps
        .check(
            "market-buyer-setup",
            65,
            provisioning::with_peer_liveness(&mut seller, async {
                // The buyer account is the intended premium market actor seeded by node boot.
                let mut buyer = connect_world(&scope, 0xa2).await?;
                full_e2ef4::fund_market_bank(
                    &mut buyer,
                    &scope,
                    world,
                    npcs,
                    3 * PRICE,
                    ROW,
                    false,
                )
                .await?;
                Ok(buyer)
            }),
        )
        .await;
    let Some(mut buyer) = buyer else {
        steps.blocked(SELL_STEPS, "market-buyer-setup");
        steps.blocked(&["market-insufficient-gold"], "market-buyer-setup");
        steps
            .check("market-seller-logout", 10, logout(&mut seller, clients))
            .await;
        return;
    };
    let ready = steps
        .check("market-depot-approach", 35, async {
            let occupied = tile(seller.world_spatial().actor_position)?;
            provisioning::with_peer_liveness(
                &mut seller,
                at_locker(&mut buyer, world, Some(occupied)),
            )
            .await
        })
        .await;
    if ready.is_some() {
        trade(steps, &mut seller, &mut buyer, definition.get()).await;
        steps
            .check("coin-buy-offer", 18, coin_buy_offer(&mut buyer))
            .await;
    } else {
        steps.blocked(SELL_STEPS, "market-depot-approach");
        steps.blocked(&["market-insufficient-gold"], "market-depot-approach");
    }
    steps
        .check("market-buyer-logout", 10, logout(&mut buyer, clients))
        .await;
    steps
        .check("market-seller-logout", 10, logout(&mut seller, clients))
        .await;
}

async fn connect_world_with_sale_stock(scope: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let mut maker = connect_world(scope, 0xa1).await?;
    character_prep::grant_item(&maker, WARE, LISTED + 1).await?;
    harness_support::seed_logout(&mut maker).await?;
    drop(maker);
    connect_world(scope, 0xa1).await
}

async fn trade(
    steps: &mut Steps,
    maker: &mut DevClientSession,
    taker: &mut DevClientSession,
    definition: u32,
) {
    let sell = market::MarketRequest {
        definition,
        amount: LISTED,
        price: PRICE,
        ..intent(6)
    };
    let book = market::MarketRequest {
        definition,
        ..intent(2)
    };
    let placed = steps
        .check("submit-sell-offer", 12, async {
            let bank = npc_sweep::balances(maker).await?.bank_gold;
            let depot = search(maker, WARE)
                .await?
                .results
                .iter()
                .map(|r| r.depot)
                .sum::<u32>();
            let receipt = market_ok(maker, sell).await?;
            require(receipt.offer != [0; 16], &receipt)?;
            Ok((receipt.offer, bank, depot))
        })
        .await;
    if let Some((offer, bank, depot)) = placed {
        let take = market::MarketRequest {
            offer,
            amount: BOUGHT,
            ..intent(8)
        };
        steps
            .check("create-sell-offer", 14, async {
                let shown = market_ok(taker, book).await?;
                let stock = search(maker, WARE)
                    .await?
                    .results
                    .iter()
                    .map(|r| r.depot)
                    .sum::<u32>();
                let remaining_gold = npc_sweep::balances(maker).await?.bank_gold;
                require(
                    shown.rows.iter().any(|r| {
                        (r.offer, r.definition, r.side, r.amount, r.price, r.state)
                            == (offer, definition, 2, LISTED, PRICE, 1)
                    }) && depot.checked_sub(LISTED) == Some(stock)
                        && bank.checked_sub(FEE) == Some(remaining_gold),
                    (shown, stock, remaining_gold),
                )
            })
            .await;

        steps
            .check("partial-purchase", 14, async {
                let receipt = market_ok(taker, take).await?;
                let current = market_ok(taker, book).await?;
                let history = market_ok(taker, intent(4)).await?;
                require(
                    receipt.offer == offer
                        && current
                            .rows
                            .iter()
                            .any(|r| r.offer == offer && r.amount == LISTED - BOUGHT)
                        && history
                            .rows
                            .iter()
                            .any(|r| r.offer == offer && r.amount == BOUGHT && r.price == PRICE),
                    (receipt, current, history),
                )
            })
            .await;

        steps
            .check("cancel-partial-sale", 14, async {
                let before = inbox(&search(maker, WARE).await?, WARE);
                let receipt =
                    market_ok(maker, market::MarketRequest { offer, ..intent(7) }).await?;
                let after = inbox(&search(maker, WARE).await?, WARE);
                let own = market_ok(maker, intent(3)).await?;
                require(
                    receipt.offer == offer
                        && after == before + LISTED - BOUGHT
                        && own.rows.iter().all(|r| r.offer != offer),
                    (receipt, before, after, own),
                )
            })
            .await;

        // Exercise a stale selection from the original listing after the cancel command.
        // Even if the cancel's readback failed, the stale-request assertion still runs.
        steps
            .check("stale-offer", 14, async {
                let before = npc_sweep::balances(taker).await?.bank_gold;
                let refused = full_row_e06::command(taker, take).await?;
                let after = npc_sweep::balances(taker).await?.bank_gold;
                let fresh = market_ok(taker, book).await?;
                require(
                    refused.code == 6
                        && before == after
                        && fresh.rows.iter().all(|r| r.offer != offer),
                    (refused, before, after, fresh),
                )
            })
            .await;
    } else {
        steps.blocked(
            &[
                "create-sell-offer",
                "partial-purchase",
                "cancel-partial-sale",
                "stale-offer",
            ],
            "submit-sell-offer",
        );
    }

    steps
        .check("accept-entire-sell-offer", 18, async {
            let price = PRICE + 100;
            let before = npc_sweep::balances(maker).await?.bank_gold;
            let buyer_before = npc_sweep::balances(taker).await?.bank_gold;
            let items = inbox(&search(taker, WARE).await?, WARE);
            let open = market_ok(
                maker,
                market::MarketRequest {
                    amount: 1,
                    price,
                    ..sell
                },
            )
            .await?;
            let fill = market_ok(
                taker,
                market::MarketRequest {
                    offer: open.offer,
                    amount: 1,
                    ..intent(8)
                },
            )
            .await?;
            let fresh = market_ok(taker, book).await?;
            let after = npc_sweep::balances(maker).await?.bank_gold;
            let buyer_after = npc_sweep::balances(taker).await?.bank_gold;
            let delivered = inbox(&search(taker, WARE).await?, WARE);
            // A one-unit sale at 500 gold pays the 20-gold minimum placement fee.
            require(
                fill.offer == open.offer
                    && fresh.rows.iter().all(|r| r.offer != open.offer)
                    && after == before + price - 20
                    && buyer_before.checked_sub(price) == Some(buyer_after)
                    && delivered == items + 1,
                (fill, fresh, after, buyer_after, delivered),
            )
        })
        .await;

    steps
        .check("exact-price-statistics", 12, async {
            let payload =
                market_details::encode_query(&market_details::Query::Statistics { definition })
                    .map_err(|error| format!("statistics request: {error:?}"))?;
            let bytes = command(
                taker,
                market::CAPABILITY_MARKET_V1,
                market_details::COMMAND_TYPE_MARKET_DETAILS,
                &payload,
            )
            .await?;
            let stats = market_details::decode_reply(&bytes)
                .map_err(|error| format!("statistics: {error:?}"))?;
            let market_details::Reply::Statistics(value) = stats else {
                return Err(format!("statistics missing: {stats:?}").into());
            };
            // The two sales execute one unit each at 400 and 500, with no buys on this ware.
            require(
                value.definition == definition
                    && value.buy.trades == 0
                    && (
                        value.sell.trades,
                        value.sell.units,
                        value.sell.minimum,
                        value.sell.maximum,
                        value.sell.average,
                    ) == (2, 2, Some(400), Some(500), Some(450)),
                value,
            )
        })
        .await;

    steps
        .check("market-insufficient-gold", 14, async {
            let before = npc_sweep::balances(taker).await?.bank_gold;
            let open = market_ok(taker, intent(3)).await?;
            let price = oteryn_gameplay_economy::market::MAX_TOTAL;
            require(before < price, before)?;
            let refused = full_row_e06::command(
                taker,
                market::MarketRequest {
                    definition,
                    amount: 1,
                    price,
                    ..intent(5)
                },
            )
            .await?;
            let after = npc_sweep::balances(taker).await?.bank_gold;
            let current = market_ok(taker, intent(3)).await?;
            require(
                refused.code == 2 && before == after && open.rows == current.rows,
                (refused, before, after, current),
            )
        })
        .await;
}

pub(super) async fn coin_call(
    client: &mut DevClientSession,
    request: oteryn_protocol_oteryn::coin_market::Request,
) -> TestResult<Value> {
    use oteryn_protocol_oteryn::coin_market as wire;
    let payload = wire::encode(&request).map_err(|error| format!("coin order input: {error:?}"))?;
    let bytes = command(client, wire::CAPABILITY, wire::COMMAND, &payload).await?;
    let json =
        wire::decode_reply(&bytes).map_err(|error| format!("coin order reply: {error:?}"))?;
    Ok(serde_json::from_str(&json)?)
}

async fn coin_buy_offer(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::coin_market::Request;
    let before = npc_sweep::balances(client).await?.bank_gold;
    let operation = crate::node::operator_files::uuid_v7()?;
    let response = coin_call(
        client,
        Request {
            action: 4,
            amount: 7,
            price: 11,
            operation,
            ..Request::default()
        },
    )
    .await?;
    let id = super::uuid_text(&operation);
    // Save all placement observations before cancelling the order we opened.
    let placed = async {
        let own = coin_call(
            client,
            Request {
                action: 2,
                ..Request::default()
            },
        )
        .await?;
        let after = npc_sweep::balances(client).await?.bank_gold;
        let open = own["offers"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["offer"] == id
                    && row["side"] == "buy"
                    && row["remaining"] == 7
                    && row["price"] == 11
                    && row["state"] == 1
            })
        });
        // The 77-gold escrow is in addition to the 20-gold minimum opening fee.
        require(
            response["result"] == "ok"
                && response["pending"] == false
                && open
                && before.checked_sub(97) == Some(after),
            (&response, own, before, after),
        )
    }
    .await;
    let cancelled = async {
        let reply = coin_call(
            client,
            Request {
                action: 6,
                offer: operation,
                operation: crate::node::operator_files::uuid_v7()?,
                ..Request::default()
            },
        )
        .await?;
        let refunded = npc_sweep::balances(client).await?.bank_gold;
        require(
            reply["result"] == "ok"
                && reply["pending"] == false
                && before.checked_sub(20) == Some(refunded),
            (reply, refunded),
        )
    }
    .await;
    placed.and(cancelled)
}

async fn logout(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    Ok(())
}

pub(super) const STORE_ITEMS: &[u8] =
    include_bytes!("../../../../../rulesets/economy/store/catalogue.json");
const EXERCISE: &str = "store:exercise-sword";
const POTIONS: &str = "store:health-potion-300";

pub(super) fn store_offer(
    catalogue: &Value,
    key: &str,
) -> TestResult<(String, u64, u32, Vec<u32>)> {
    let offer = catalogue["offers"]
        .as_array()
        .ok_or("pinned Store offers absent")?
        .iter()
        .find(|offer| offer["key"] == key)
        .ok_or("pinned Store offer absent")?;
    let category = offer["category"].as_str().ok_or("Store category absent")?;
    let price = offer["price"].as_u64().ok_or("Store price absent")?;
    let item = offer["item"]["key"].as_str().ok_or("Store item absent")?;
    let id = item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("not a native Store item")?
        .parse()?;
    let pieces = std::iter::once(&offer["item"])
        .chain(offer["more_items"].as_array().into_iter().flatten())
        .map(|item| u32::try_from(item["count"].as_u64().unwrap_or(1)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((category.into(), price, id, pieces))
}

pub(super) async fn quotes(
    client: &mut DevClientSession,
    category: &str,
) -> TestResult<store::StoreCataloguePage> {
    let payload = store::encode_catalogue_request(&store::StoreCatalogueRequest {
        category: category.into(),
        page_cursor: String::new(),
    })
    .map_err(|error| format!("Store catalogue input: {error:?}"))?;
    let bytes = command(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
        &payload,
    )
    .await?;
    store::decode_catalogue_page(&bytes)
        .map_err(|error| format!("Store catalogue: {error:?}").into())
}

pub(super) async fn buy(
    client: &mut DevClientSession,
    key: &str,
    revision: String,
    price: u64,
) -> TestResult<store::StorePurchaseResult> {
    let payload = store::encode_purchase_request(&store::StorePurchaseRequest {
        purchase_request_id: crate::node::operator_files::uuid_v7()?,
        offer_key: key.into(),
        catalog_revision: revision,
        price,
        currency: "TIBIA_COIN".into(),
        requested_name: None,
    })
    .map_err(|error| format!("Store purchase input: {error:?}"))?;
    let bytes = command(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_PURCHASE,
        &payload,
    )
    .await?;
    store::decode_purchase_result(&bytes)
        .map_err(|error| format!("Store purchase reply: {error:?}").into())
}

pub(super) async fn store_inbox(
    client: &mut DevClientSession,
) -> TestResult<Vec<store::StoreInboxEntry>> {
    let bytes = command(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_INBOX_CLAIM,
        store::STORE_INBOX_QUERY,
    )
    .await?;
    store::decode_inbox_entries(&bytes).map_err(|error| format!("Store Inbox: {error:?}").into())
}

pub(super) async fn claim(
    client: &mut DevClientSession,
    entry: &store::StoreInboxEntry,
) -> TestResult {
    let key = entry.claim_key();
    let payload = store::encode_inbox_claim_request(&store::StoreInboxClaimRequest {
        fulfilment_unit_id: key.clone(),
    })
    .map_err(|error| format!("Store claim input: {error:?}"))?;
    let bytes = command(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_INBOX_CLAIM,
        &payload,
    )
    .await?;
    let receipt = store::decode_claim_receipt(&bytes)
        .map_err(|error| format!("Store claim reply: {error:?}"))?;
    require(
        receipt.result == store::StoreClaimCode::Committed && receipt.fulfilment_unit_id == key,
        receipt,
    )
}

pub(super) async fn buy_and_claim(
    client: &mut DevClientSession,
    catalogue: &Value,
    key: &str,
) -> TestResult {
    let (category, price, id, expected_stacks) = store_offer(catalogue, key)?;
    let definition = provisioning::item_reference(&provisioning::item_index()?, id)?;
    let page = quotes(client, &category).await?;
    let before = store_inbox(client).await?;
    let carried = full_row_e08::carried_count(client, definition);
    let purchase = buy(client, key, page.catalog_revision, price).await?;
    require(
        purchase.code == store::StorePurchaseCode::Accepted
            && purchase.order_id.is_some()
            && purchase.operation_id.is_some(),
        purchase,
    )?;
    let found: Vec<_> = store_inbox(client)
        .await?
        .into_iter()
        .filter(|entry| u32::from(entry.item_id) == id && !before.contains(entry))
        .collect();
    require(found.len() == expected_stacks.len(), &found)?;
    let funds = quotes(client, &category).await?;
    require(
        page.total_coins.checked_sub(price) == Some(funds.total_coins),
        funds.total_coins,
    )?;

    // The size of each fulfilment unit comes from the authored packs. Claim each
    // independently so an incorrect split cannot pass on a correct total.
    let mut sizes = Vec::new();
    let mut prior = carried;
    for entry in &found {
        claim(client, entry).await?;
        let next =
            character_prep::await_state(client, "claimed units in the backpack", |client, _| {
                let quantity = full_row_e08::carried_count(client, definition);
                (quantity > prior).then_some(quantity)
            })
            .await?;
        sizes.push(u32::try_from(next - prior)?);
        prior = next;
    }
    let mut expected = expected_stacks;
    expected.sort_unstable();
    sizes.sort_unstable();
    let after = store_inbox(client).await?;
    require(
        sizes == expected && found.iter().all(|entry| !after.contains(entry)),
        (sizes, expected, after),
    )
}

async fn blessing_copies(client: &mut DevClientSession, key: &str) -> TestResult<u8> {
    use oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog as wire;
    let bytes = command(
        client,
        oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
        wire::COMMAND_TYPE_BLESSINGS_HOLDINGS,
        &[],
    )
    .await?;
    Ok(wire::decode_holdings(&bytes)
        .ok_or("malformed blessing holdings")?
        .iter()
        .find(|row| row.key == key)
        .ok_or("blessing missing from holdings")?
        .store_copies)
}

async fn buy_blessing(client: &mut DevClientSession) -> TestResult {
    const OFFER: &str = "store:blessing:twist_of_fate";
    const KEY: &str = "oteryn:blessing.twist_of_fate";
    // Twist of Fate's pinned Platform unit sells one copy for eight coins.
    let before = blessing_copies(client, KEY).await?;
    let page = quotes(client, "consumables.blessings").await?;
    let purchase = buy(client, OFFER, page.catalog_revision, 8).await?;
    let after = blessing_copies(client, KEY).await?;
    require(
        purchase.code == store::StorePurchaseCode::Accepted && before.checked_add(1) == Some(after),
        (purchase, before, after),
    )
}

const POUCH: &str = "store:gold-pouch";

async fn assign_pouch(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::quick_loot as wire;
    let assign = wire::QuickLootRequest {
        action: wire::QuickLootAction::Assign,
        corpse: None,
        category: Some(wire::QuickLootCategory::Gold),
        recipient: Some(wire::QuickLootRecipient::GoldPouch),
        recipient_id: None,
        fallback_to_main: true,
        filter_mode: None,
        filter_definition_ref: None,
    };
    let payload = wire::encode_quick_loot_target_request(wire::QuickLootTargetVersion::V2, &assign)
        .map_err(|error| format!("assign pouch input: {error:?}"))?;
    command(
        client,
        // Capability 799 owns the command; 800 only admits its second version.
        wire::CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
        wire::COMMAND_TYPE_QUICK_LOOT_V2,
        &payload,
    )
    .await?;
    let request = wire::QuickLootRequest {
        action: wire::QuickLootAction::ReviewDestinations,
        category: None,
        recipient: None,
        fallback_to_main: false,
        ..assign
    };
    let payload = wire::encode_quick_loot_request(&request)
        .map_err(|error| format!("destination query: {error:?}"))?;
    let bytes = command(
        client,
        wire::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
        wire::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
        &payload,
    )
    .await?;
    let destinations = wire::decode_quick_loot_destinations(&bytes)
        .map_err(|error| format!("destination reply: {error:?}"))?;
    require(
        destinations.fallback_to_main
            && destinations.loot.iter().any(|row| {
                row.category == Some(wire::QuickLootCategory::Gold)
                    && row.recipient == wire::QuickLootRecipient::GoldPouch
                    && row.recipient_id.is_some()
            }),
        destinations,
    )
}

async fn store_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    // The Store refuses goods the buyer cannot carry: 300 Health Potions weigh 810 oz.
    character_prep::declare_seeded(
        ROW,
        "level 100 knight as the Store buyer",
        "a starter cannot carry three full potion stacks",
    );
    steps
        .check(
            "store-buyer-capacity",
            40,
            character_prep::prepare_build(clients, 1, 100, "knight"),
        )
        .await;
    let Some((mut buyer, catalogue)) = steps
        .check("store-admission", 18, async {
            let catalogue: Value = serde_json::from_slice(STORE_ITEMS)?;
            Ok((connect_world(clients, 0xa3).await?, catalogue))
        })
        .await
    else {
        steps.blocked(
            &[
                "claim-exercise-sword",
                "multi-stack-potions",
                "buy-blessing-copy",
            ],
            "store-admission",
        );
        return;
    };
    steps
        .check(
            "claim-exercise-sword",
            18,
            buy_and_claim(&mut buyer, &catalogue, EXERCISE),
        )
        .await;
    steps
        .check(
            "multi-stack-potions",
            24,
            buy_and_claim(&mut buyer, &catalogue, POTIONS),
        )
        .await;
    steps
        .check("buy-blessing-copy", 10, buy_blessing(&mut buyer))
        .await;
    steps
        .check("store-logout", 10, logout(&mut buyer, clients))
        .await;
}

async fn pouch_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    // Use the other disposable wallet. The exercise and stack purchases, or
    // earlier Store rows run on slot 1, can consume its 900-coin pouch budget.
    let Some((mut buyer, catalogue)) = steps
        .check("pouch-admission", 12, async {
            Ok((
                connect_character_with_capabilities(
                    clients,
                    0xa4,
                    0,
                    &world_join_capabilities(
                        &[
                            oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
                            oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V2,
                        ],
                        &[],
                    ),
                )
                .await?,
                serde_json::from_slice::<Value>(STORE_ITEMS)?,
            ))
        })
        .await
    else {
        steps.blocked(
            &[
                "buy-gold-pouch",
                "assign-gold-pouch",
                "refuse-second-gold-pouch",
                "store-insufficient-coins",
            ],
            "pouch-admission",
        );
        return;
    };
    let pouch = steps
        .check("buy-gold-pouch", 10, async {
            let (category, price, _, _) = store_offer(&catalogue, POUCH)?;
            let page = quotes(&mut buyer, &category).await?;
            let result = buy(&mut buyer, POUCH, page.catalog_revision, price).await?;
            require(result.code == store::StorePurchaseCode::Accepted, result)?;
            let after = quotes(&mut buyer, &category).await?;
            require(
                page.total_coins.checked_sub(price) == Some(after.total_coins),
                after.total_coins,
            )?;
            Ok((category, price))
        })
        .await;
    if let Some((category, price)) = pouch {
        steps
            .check("refuse-second-gold-pouch", 9, async {
                let before = quotes(&mut buyer, &category).await?;
                let result = buy(&mut buyer, POUCH, before.catalog_revision, price).await?;
                let after = quotes(&mut buyer, &category).await?;
                require(
                    result.code == store::StorePurchaseCode::OfferUnavailable
                        && result.order_id.is_none()
                        && result.operation_id.is_none()
                        && before.total_coins == after.total_coins,
                    (result, before.total_coins, after.total_coins),
                )
            })
            .await;
    } else {
        steps.blocked(&["refuse-second-gold-pouch"], "buy-gold-pouch");
    }
    // V2 resolves a pouch only when exactly one belongs to this character.
    // Read the assigned destination after the duplicate purchase attempt.
    steps
        .check("assign-gold-pouch", 8, assign_pouch(&mut buyer))
        .await;
    steps
        .check("store-insufficient-coins", 13, async {
            // A valid pinned quote is essential: a made-up price tests stale quotes.
            let (key, category, price) = catalogue["offers"]
                .as_array()
                .ok_or("Store offers absent")?
                .iter()
                .filter_map(|offer| {
                    Some((
                        offer["key"].as_str()?,
                        offer["category"].as_str()?,
                        offer["price"].as_u64()?,
                    ))
                })
                .filter(|(key, category, _)| {
                    key.contains("exercise") && *category == "consumables.exercise-weapons"
                })
                .max_by_key(|&(_, _, price)| price)
                .ok_or("no exercise weapon")?;
            let page = quotes(&mut buyer, category).await?;
            require(
                page.total_coins < price && page.offers.iter().any(|offer| offer.offer_key == key),
                (
                    "requires a disposable wallet below the highest exercise quote",
                    page.total_coins,
                    price,
                ),
            )?;
            let before = store_inbox(&mut buyer).await?;
            let refused = buy(&mut buyer, key, page.catalog_revision, price).await?;
            let after = quotes(&mut buyer, category).await?;
            let custody = store_inbox(&mut buyer).await?;
            require(
                refused.code == store::StorePurchaseCode::InsufficientBalance
                    && refused.order_id.is_none()
                    && refused.operation_id.is_none()
                    && after.total_coins == page.total_coins
                    && custody == before,
                (refused, after.total_coins, custody),
            )
        })
        .await;
    steps
        .check("pouch-logout", 10, logout(&mut buyer, clients))
        .await;
}

async fn journey(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    market_journey(steps, clients, world, npcs).await;
    store_journey(steps, clients).await;
    pouch_journey(steps, clients).await;
}

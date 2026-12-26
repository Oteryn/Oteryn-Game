//! W19a.full — random-outcome event containers, derived from the W19a audit row,
//! matrix row, and `reward_bag_use`'s generation-fenced consume/mint owner.
//!
//! Player scenario:
//! 1. Budget for two bags from the authored offer and provision spendable coins
//!    if needed. Walk to the live Messenger of Santa and quote the offer.
//! 2. BUY each red Christmas bundle separately; expect two accepted purchases
//!    and verify the exact inventory and gold change after each.
//! 3. Send USE-WITH-POSITION for one bundle; expect Accepted/NothingToUse and no
//!    inventory change (the refusal must not consume or mint anything).
//! 4. Send ordinary USE for one bundle; expect Accepted/Committed and an inventory
//!    delta that removes exactly one source and adds seven distinct pinned rewards.
//! 5. LOGOUT and freshly admit the character; expect a new session and the exact
//!    post-use inventory quantities, proving the consumed source and reward durable.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{npc_service as npc, world_object as use_wire};
use oteryn_world_bundle::npc::Placement as NpcPlacement;
use std::collections::BTreeMap;

// Crystal 201189f8 data-global/npc/messenger_of_santa.lua:62.
pub(super) const BAG_ID: u32 = 6506;
const BUNDLES_TO_BUY: u32 = 2;
const MESSENGER_WANDER_RADIUS: u32 = 2;
const MESSENGER_NAME: &str = "Messenger of Santa";

fn progress(started: std::time::Instant, step: &str, detail: std::fmt::Arguments<'_>) {
    evidence(&format!(
        "W19A_CHECK step={step} elapsed_ms={} {detail}",
        started.elapsed().as_millis()
    ));
}

pub(super) fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut result = BTreeMap::new();
    for entry in &client.inventory().ok_or("W19a inventory absent")?.entries {
        *result.entry(entry.item_definition_ref.get()).or_default() += u64::from(entry.count.get());
    }
    Ok(result)
}

fn coin_values() -> TestResult<[(u32, u64); 3]> {
    let index = provisioning::item_index()?;
    Ok([
        (provisioning::item_reference(&index, 3031)?.get(), 1),
        (provisioning::item_reference(&index, 3035)?.get(), 100),
        (provisioning::item_reference(&index, 3043)?.get(), 10_000),
    ])
}

fn gold_and_goods(
    mut items: BTreeMap<u32, u64>,
    coins: &[(u32, u64); 3],
) -> (u64, BTreeMap<u32, u64>) {
    let gold = coins
        .iter()
        .map(|(key, value)| items.remove(key).unwrap_or(0) * value)
        .sum();
    (gold, items)
}

fn planned_bundle_cost() -> TestResult<u64> {
    let catalogue = crate::qualification::authored_trade_catalogue()?;
    let item_key = format!("oteryn:item.tibia.i{BAG_ID}");
    catalogue["records"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|record| &record["declaration"])
        .find(|record| record["identity"]["key"] == "oteryn:service.trade.messenger_of_santa")
        .and_then(|record| record["offers"].as_array())
        .into_iter()
        .flatten()
        .find(|offer| offer["direction"] == "SellToPlayer" && offer["item"]["key"] == item_key)
        .and_then(|offer| offer["unit_price"].as_u64())
        .and_then(|price| price.checked_mul(u64::from(BUNDLES_TO_BUY)))
        .ok_or_else(|| "step 1: missing or invalid authored Messenger bundle price".into())
}

async fn wait_quantities(
    client: &mut DevClientSession,
    wanted: &(u64, BTreeMap<u32, u64>),
    coins: &[(u32, u64); 3],
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut sequence = 0;
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                sequence = delta.server_sequence;
            }
        }
        if &gold_and_goods(quantities(client)?, coins) == wanted && sequence != 0 {
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step 2 BUY: missing exact bag and price inventory delta; observed={:?}",
                quantities(client)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn bag_reference() -> TestResult<std::num::NonZeroU32> {
    let index = provisioning::item_index()?;
    provisioning::item_reference(&index, BAG_ID)
}

fn bag_handle(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    let reference = bag_reference()?;
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| "step 3: purchased red Christmas bundle has no server-issued handle".into())
}

async fn use_intent(
    client: &mut DevClientSession,
    intent: use_wire::UseIntent,
) -> TestResult<(CommandStatus, use_wire::UseDisposition, u64)> {
    let payload = use_wire::encode_item_use_intent(&intent)
        .map_err(|error| format!("W19a USE encode: {error:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    let (payload, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|error| format!("W19a refusal detail: {error:?}"))?;
    let disposition = use_wire::decode_use_result(payload)
        .map_err(|error| format!("W19a USE result: {error:?}"))?;
    Ok((reply.status, disposition, reply.server_sequence))
}

fn is_messenger_in_talk_range(
    entity: &oteryn_dev_client::WorldSpatialEntity,
    at: ActorPosition,
) -> bool {
    is_messenger(entity)
        && entity.position.floor == at.floor
        && entity
            .position
            .x
            .abs_diff(at.x)
            .max(entity.position.y.abs_diff(at.y))
            <= npc::TALK_RANGE_TILES
}

fn is_messenger(entity: &oteryn_dev_client::WorldSpatialEntity) -> bool {
    entity.kind == oteryn_dev_client::EntityKind::Npc
        && entity.display_name.is_some_and(|name| {
            name.as_str()
                .is_ok_and(|shown| shown.eq_ignore_ascii_case(MESSENGER_NAME))
        })
}

fn in_placement_talk_range(at: TilePos, target: TilePos) -> bool {
    at.floor == target.floor
        && u32::from(at.x.abs_diff(target.x).max(at.y.abs_diff(target.y))) <= npc::TALK_RANGE_TILES
}

fn route_to_messenger(
    world: &BundleWorld,
    from: TilePos,
    placements: &[NpcPlacement],
) -> Option<Vec<StepDirection>> {
    let anchors: Vec<_> = placements
        .iter()
        .map(|placement| TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        })
        .filter(|&anchor| world.enterable(anchor))
        .collect();
    if anchors.is_empty() {
        return None;
    }
    messenger_approach(|range| {
        find_route(
            from,
            |at| anchors.iter().any(|anchor| {
                at.floor == anchor.floor
                    && u32::from(at.x.abs_diff(anchor.x).max(at.y.abs_diff(anchor.y))) <= range
            }),
            |at, direction| {
                let next = destination(world, at, direction)?;
                // A rat hunt can end more than two floors below the street.
                map_journey::in_town(TilePos { floor: from.floor, ..next }, from).then_some(next)
            },
        ).ok()
    })
}

// The shop counter can prevent a wander-proof approach. Use the legal talk
// range as a fallback and require the live NPC to be in range before TALK.
fn messenger_approach(
    mut route_within: impl FnMut(u32) -> Option<Vec<StepDirection>>,
) -> Option<Vec<StepDirection>> {
    (npc::TALK_RANGE_TILES.saturating_sub(MESSENGER_WANDER_RADIUS)..=npc::TALK_RANGE_TILES)
        .find_map(&mut route_within)
}

async fn quote(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    started: std::time::Instant,
) -> TestResult<(npc::NpcTradeIntent, u32)> {
    use oteryn_dev_client::client_runtime::npc_shop as shop;
    let seller = npcs
        .npcs
        .iter()
        .find(|entry| entry.key == "oteryn:npc.messenger_of_santa")
        .ok_or("step 2: compiled world has no Messenger of Santa acquisition actor")?;
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_to_messenger(world, from, &seller.placements).ok_or_else(|| {
        format!("step 2: no player-walk route to Messenger of Santa from {from:?}")
    })?;
    progress(
        started,
        "merchant_walk",
        format_args!("state=start steps={}", path.len()),
    );
    walk(client, world, &path).await?;
    progress(started, "merchant_quote", format_args!("state=start"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "Messenger in talk range");
    let actor = loop {
        let at = client.world_spatial().actor_position;
        if let Some(merchant) = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entry| is_messenger_in_talk_range(entry, at))
        }) {
            break merchant.entity;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step 2: live Messenger of Santa absent within talk range".into());
        }
        let current = tile(at)?;
        let next = client.world_entities().and_then(|entities| {
            let target = entities
                .iter()
                .filter(|entry| is_messenger(entry) && entry.position.floor == at.floor)
                .filter_map(|entry| tile(entry.position).ok())
                .min_by_key(|target| {
                    current
                        .x
                        .abs_diff(target.x)
                        .max(current.y.abs_diff(target.y))
                })?;
            route_avoiding(
                world,
                current,
                |cell| in_placement_talk_range(cell, target),
                |cell| cell != target,
            )
            .and_then(|path| path.first().copied())
        });
        if let Some(direction) = next {
            tokio::time::timeout_at(deadline, walk(client, world, &[direction]))
                .await
                .map_err(|_| "step 2: live Messenger of Santa absent within talk range")??;
            continue;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    client.take_events();
    for text in ["hi", "trade"] {
        let reply = shop::talk(
            client.session_mut(),
            &npc::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != npc::NpcIntentDisposition::Ok {
            return Err(format!("step 2: TALK {text:?} observed={reply:?}").into());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "Messenger shop window");
    let (window, catalogue_revision) = loop {
        if let Some(open) = client.take_events().into_iter().find_map(|event| {
            if let SessionEvent::NpcTradeWindow(delta) = event
                && let Some((merchant, revision)) = delta.value.open
                && merchant == actor
            {
                return Some((delta.value, revision));
            }
            None
        }) {
            break open;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step 2: live Messenger trade window did not open".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let reference = bag_reference()?;
    let (offer_index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == npc::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
        })
        .ok_or("step 2: live Messenger trade window has no red Christmas bundle")?;
    evidence(&format!(
        "W19A_CHECK live_shop=open unit_price={}",
        offer.unit_price
    ));
    Ok((
        npc::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision,
            offer_index: u32::try_from(offer_index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        },
        offer.count,
    ))
}

async fn acquire(
    client: &mut DevClientSession,
    intent: &npc::NpcTradeIntent,
    count: u32,
    coins: &[(u32, u64); 3],
    started: std::time::Instant,
) -> TestResult<u64> {
    let mut wanted = gold_and_goods(quantities(client)?, coins);
    let unit_price = u64::from(intent.expected_unit_price);
    let cost = unit_price * u64::from(BUNDLES_TO_BUY);
    if wanted.0 < cost {
        return Err(format!(
            "step 2: two bundles require {cost} gold; character carries {}",
            wanted.0
        )
        .into());
    }
    let reference = bag_reference()?.get();
    let mut previous_sequence = 0;
    for purchase in 1..=BUNDLES_TO_BUY {
        client.take_events();
        progress(
            started,
            "buy",
            format_args!("state=start purchase={purchase}"),
        );
        let reply =
            oteryn_dev_client::client_runtime::npc_shop::buy(client.session_mut(), intent).await?;
        if reply != npc::NpcIntentDisposition::Ok {
            return Err(format!(
                "step 2: BUY bundle {purchase} observed={reply:?} unit_price={unit_price}"
            )
            .into());
        }
        wanted.0 -= unit_price;
        *wanted.1.entry(reference).or_default() += u64::from(count);
        let sequence = wait_quantities(client, &wanted, coins).await?;
        if sequence <= previous_sequence {
            return Err(format!(
                "step 2: BUY bundle {purchase} did not advance inventory sequence"
            )
            .into());
        }
        evidence(&format!(
            "W19A_CHECK bundle_purchase={purchase} inventory_sequence={sequence}"
        ));
        previous_sequence = sequence;
    }
    Ok(previous_sequence)
}

pub(super) fn random_outcome_matches(
    consumed: &BTreeMap<u32, u64>,
    observed: &BTreeMap<u32, u64>,
    rewards: &BTreeMap<u32, (u32, u32)>,
    picks: usize,
) -> bool {
    if consumed.keys().any(|key| !observed.contains_key(key)) {
        return false;
    }
    let mut gains = 0;
    for (key, quantity) in observed {
        let prior = consumed.get(key).copied().unwrap_or(0);
        if *quantity == prior {
            continue;
        }
        let Some((min, max)) = rewards.get(key) else {
            return false;
        };
        let Some(gain) = quantity.checked_sub(prior) else {
            return false;
        };
        if !(u64::from(*min)..=u64::from(*max)).contains(&gain) {
            return false;
        }
        gains += 1;
    }
    gains == picks
}

pub(super) async fn acquire_bundles(
    mut client: DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<(DevClientSession, u64)> {
    let started = std::time::Instant::now();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let cost = planned_bundle_cost()?;
    let coins = coin_values()?;
    let carried = gold_and_goods(quantities(&client)?, &coins).0;
    progress(
        started,
        "budget",
        format_args!("carried_gold={carried} cost={cost}"),
    );
    if carried < cost {
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        request_fixture_control(session, "--profile", "w19a-shop".to_owned())
            .await
            .map_err(|error| format!("step 1: fenced shop funding refused: {error}"))?;
        let (result, detail, _, _) = fixture_logout_retrying_busy(&mut client).await?;
        if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("step 1: shop funding LOGOUT refused: {detail}").into());
        }
        drop(client);
        client = connect_world(clients, 0xab).await?;
    }
    let carried = gold_and_goods(quantities(&client)?, &coins).0;
    if carried < cost {
        return Err(
            format!("step 1: shop funding readback has {carried} gold, needs {cost}").into(),
        );
    }
    progress(
        started,
        "funded",
        format_args!("carried_gold={carried} cost={cost}"),
    );
    let (intent, count) = quote(&mut client, world, &metadata.npcs, started).await?;
    progress(
        started,
        "merchant_quote",
        format_args!("state=complete unit_price={}", intent.expected_unit_price),
    );
    let sequence = acquire(&mut client, &intent, count, &coins, started).await?;
    progress(
        started,
        "buy",
        format_args!("state=complete inventory_sequence={sequence}"),
    );
    Ok((client, sequence))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let client = connect_world(clients, 0xa9).await?;
    let (mut client, purchase_sequence) = acquire_bundles(client, clients).await?;
    let before_refusal = quantities(&client)?;
    let position = client.world_spatial().actor_position;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let refused = loop {
        let source = bag_handle(&client)?;
        let reply = use_intent(
            &mut client,
            use_wire::UseIntent {
                target: use_wire::UseTarget::Item(source),
                use_with: None,
                use_with_map_item: None,
                use_with_position: Some(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                }),
            },
        )
        .await?;
        // A busy server rejects the USE before it decides anything; press it again. The proof
        // stays the exact NothingToUse answer.
        if reply.1 != use_wire::UseDisposition::Rejected
            || quantities(&client)? != before_refusal
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        evidence("W19a_RETRY step=3 use-with refused before a decision");
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    if refused.0 != CommandStatus::Accepted
        || refused.1 != use_wire::UseDisposition::NothingToUse
        || quantities(&client)? != before_refusal
    {
        return Err(format!(
            "step 3: USE-WITH refusal observed={refused:?} inventory={:?}",
            quantities(&client)?
        )
        .into());
    }
    let rules = oteryn_gameplay_items::reward_bag::event_containers::event_container_rules()
        .ok_or("step 4: event outcome catalogue absent")?;
    let rule = rules
        .iter()
        .find(|rule| rule.item_id == BAG_ID)
        .ok_or("step 4: red Christmas bundle rule absent")?;
    let index = provisioning::item_index()?;
    let rewards: BTreeMap<u32, (u32, u32)> = rule
        .rewards
        .iter()
        .map(|reward| {
            provisioning::item_reference(&index, reward.item_id)
                .map(|reference| (reference.get(), (reward.minimum, reward.maximum)))
        })
        .collect::<TestResult<_>>()?;
    client.take_events();
    // A Rejected reply that left the inventory as it was is a busy owner, not an outcome.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let committed = loop {
        let reply = client.use_item(bag_handle(&client)?).await?;
        if reply.status != CommandStatus::Rejected
            || reply.disposition != use_wire::UseDisposition::Rejected
            || quantities(&client)? != before_refusal
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    if committed.status != CommandStatus::Accepted
        || committed.disposition != use_wire::UseDisposition::Committed
    {
        return Err(format!("step 4: ordinary USE observed={committed:?}").into());
    }
    let mut after = before_refusal.clone();
    *after
        .get_mut(&bag_reference()?.get())
        .ok_or("step 4: source count absent")? -= 1;
    if after[&bag_reference()?.get()] == 0 {
        after.remove(&bag_reference()?.get());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let saved = loop {
        let observed = quantities(&client)?;
        if random_outcome_matches(&after, &observed, &rewards, rule.picks) {
            break observed;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step 4: missing exact consume/random-outcome delta; before={before_refusal:?} observed={observed:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let old_session = client.join_snapshot().game_session_id;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step 5: LOGOUT refused".into());
    }
    drop(client);
    let mut client = connect_world(clients, 0xaa).await?;
    if client.join_snapshot().game_session_id == old_session || quantities(&client)? != saved {
        return Err(format!(
            "step 5: fresh admission lost durable outcome; observed={:?}",
            quantities(&client)?
        )
        .into());
    }
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step 5: final LOGOUT refused".into());
    }
    evidence(&format!(
        "W19A_CHECK purchase_sequence={purchase_sequence} refusal_sequence={} committed_sequence={} durable_outcomes={}",
        refused.2, committed.result_server_sequence, rule.picks
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", String::new()),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => (
            "FAIL",
            "step=journey observed=timeout-after-180s".to_owned(),
        ),
    };
    let suffix = if detail.is_empty() {
        String::new()
    } else {
        evidence(&format!("W19A_GAP {detail}"));
        format!(" evidence={}", detail.replace(char::is_whitespace, "_"))
    };
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=W19a.full status={status} seconds={:.3}{suffix}",
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const RAT_KEY: &str = "oteryn:creature.rat";

    fn rat_approaches(
        world: &BundleWorld,
        spawns: &oteryn_world_bundle::spawn::Table,
    ) -> BTreeSet<TilePos> {
        full_e2ef3::ordinary_spawn_points(spawns)
            .filter(|&(point, key)| key == RAT_KEY && hunt_cell(world, point))
            .flat_map(|(point, _)| {
                (-1..=1).flat_map(move |dx| {
                    (-1..=1).filter_map(move |dy| {
                        let at = TilePos {
                            x: point.x.checked_add_signed(dx)?,
                            y: point.y.checked_add_signed(dy)?,
                            ..point
                        };
                        (at != point && hunt_cell(world, at)).then_some(at)
                    })
                })
            })
            .collect()
    }

    fn hunt_cell(world: &BundleWorld, at: TilePos) -> bool {
        world.enterable(at)
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
    }

    #[test]
    fn compiled_town_has_messenger_walk_route() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| check_compiled_messenger_route().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "compiled Messenger route test thread panicked")??;
        Ok(())
    }

    fn check_compiled_messenger_route() -> TestResult {
        use oteryn_world_bundle_compiler::{bundle::BuildClass, compile, source};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let regions = include_str!("../../../../../tools/qualification/node_boot/town-regions.txt")
            .trim()
            .split(';')
            .map(|region| -> TestResult<_> {
                let (x, y) = region.split_once(',').ok_or("invalid town region")?;
                Ok((x.parse()?, y.parse()?))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let project = source::project_town_qualification(&root, &regions)?;
        let (registry, palette) = source::registry(&root, &project)?;
        let compiled = compile::compile(
            &compile::Input {
                regions: &project.regions,
                palette: &palette,
                identity: serde_json::from_slice(&std::fs::read(
                    root.join("content/world/pins/oteryn.identity.json"),
                )?)?,
                world: source::world_extent(&root)?,
                build_class: BuildClass::NonProduction,
                draft_areas: oteryn_world_bundle_compiler::project::draft_areas(&project.index)?,
                families: &project.families,
            },
            &registry,
        )?;
        let metadata = oteryn_world_bundle::bundle::visit(&compiled.bytes, |_, _| Ok(()))?;
        let mut pin: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("content/world/pins/oteryn.json"))?)?;
        pin["digest"] = compiled
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            .into();
        let world = boot_world(
            compiled.bytes,
            &pin,
            WorldId::decode(&v7(1, 2))?,
            ChannelId::decode(&v7(1, 3))?,
        )?;
        let seller = metadata
            .npcs
            .npcs
            .iter()
            .find(|entry| entry.key == "oteryn:npc.messenger_of_santa")
            .ok_or("compiled town fixture has no Messenger")?;
        let rat = TilePos {
            x: 32491,
            y: 32169,
            floor: -7,
        };
        for from in [TOWN, rat] {
            let path = route_to_messenger(&world.bundle, from, &seller.placements)
                .ok_or_else(|| format!("compiled town cannot reach Messenger from {from:?}"))?;
            assert!(
                !path.is_empty(),
                "Messenger journey must walk from {from:?}"
            );
        }
        let approaches = rat_approaches(&world.bundle, &metadata.spawns);
        assert!(route(&world.bundle, TOWN, |at| approaches.contains(&at)).is_some());
        Ok(())
    }

    #[test]
    fn messenger_can_be_approached_from_the_public_street() {
        let street_distance = 3;
        assert_eq!(
            messenger_approach(|range| {
                (street_distance <= range).then(|| vec![StepDirection::North])
            }),
            Some(vec![StepDirection::North])
        );
    }


    #[test]
    fn quote_selects_a_wandering_messenger_within_talk_range() -> TestResult {
        use oteryn_dev_client::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
        use oteryn_protocol_oteryn::entity_names::EntityDisplayName;

        let at = ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        };
        let mut merchant = WorldSpatialEntity {
            motion: None,
            display_name: Some(
                EntityDisplayName::new("Messenger Of Santa")
                    .map_err(|error| format!("Messenger name: {error:?}"))?,
            ),
            kind: EntityKind::Npc,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: at.x + i32::try_from(npc::TALK_RANGE_TILES)?,
                ..at
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(is_messenger_in_talk_range(&merchant, at));
        merchant.position.x += 1;
        assert!(!is_messenger_in_talk_range(&merchant, at));
        merchant.position = at;
        merchant.display_name = Some(
            EntityDisplayName::new("Santa Claus")
                .map_err(|error| format!("Santa name: {error:?}"))?,
        );
        assert!(!is_messenger_in_talk_range(&merchant, at));
        Ok(())
    }

    #[test]
    fn journey_regression_rejects_loss_of_unrelated_inventory() {
        let consumed = BTreeMap::from([(6506, 1), (3031, 20)]);
        let rewards = BTreeMap::from([(6570, (1, 1))]);
        assert!(!random_outcome_matches(
            &consumed,
            &BTreeMap::from([(6506, 1), (6570, 1)]),
            &rewards,
            1
        ));
        assert!(random_outcome_matches(
            &consumed,
            &BTreeMap::from([(6506, 1), (3031, 20), (6570, 1)]),
            &rewards,
            1
        ));
    }

    #[test]
    fn journey_regression_accepts_all_seven_distinct_bundle_rewards() {
        let consumed = BTreeMap::from([(6506, 1)]);
        let rewards = BTreeMap::from_iter((1..=7).map(|key| (key, (1, 1))));
        let mut observed = consumed.clone();
        observed.extend((1..=7).map(|key| (key, 1)));
        assert!(random_outcome_matches(&consumed, &observed, &rewards, 7));
        assert!(!random_outcome_matches(&consumed, &observed, &rewards, 6));
    }
}
